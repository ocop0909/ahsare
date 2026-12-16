//! Live state-preserving interpreter, UI renderer, and route dispatcher for Ahsare.

use crate::ast::*;
use crate::checker::check_program;
use crate::lexer::lex;
use crate::lower::{lower_to_binary_ast, program_semantic_hash};
use crate::parser::parse;
use crate::scopes::{NameMap, Scopes};
use crate::stdlib;
use crate::tracer::{format_trace_value, TraceEvent, MAX_TRACE_EVENTS};
use crate::ui::UiNode;
use crate::value::{
    copy_of, eval_arith, eval_cmp, eval_neg, eval_not, number_op, truth, unshare, Value,
};
use crate::LangError;
use ahsare_ast::{AstModule, CapabilityMask, NodeHash};
use ahsare_matrix::{active_simd_backend, BitMat158, DenseMatF32};
use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

// The shared execution profile (see `limits.rs`). The expression-nesting limit bounds native
// stack usage: the call-depth limit alone is not enough, because every active call may itself
// sit deep inside a nested expression.
use crate::limits::{MAX_CALL_DEPTH, MAX_EVAL_DEPTH, MAX_LOOP_ITERATIONS};

#[derive(Copy, Clone)]
struct ExecCtx<'a> {
    caps: CapabilityMask,
    fn_name: Option<&'a str>,
    /// Lent parameters of the running function that its body also gives a new value
    /// (see `effects.rs`); `None` in every function without one.
    rebinds: Option<&'a HashSet<String>>,
}

impl<'a> ExecCtx<'a> {
    const fn host() -> Self {
        Self {
            caps: CapabilityMask(!0),
            fn_name: None,
            rebinds: None,
        }
    }
}

enum PlaceStep<'a> {
    Index(Value),
    Field(&'a str),
}

/// The argument values of one call. Up to [`ArgBuf::INLINE`] of them need no allocation.
struct ArgBuf {
    inline: [Value; ArgBuf::INLINE],
    len: usize,
    rest: Vec<Value>,
}

impl ArgBuf {
    const INLINE: usize = 3;

    fn for_len(len: usize) -> Self {
        Self {
            inline: [Value::Unit, Value::Unit, Value::Unit],
            len: 0,
            rest: if len > Self::INLINE {
                Vec::with_capacity(len)
            } else {
                Vec::new()
            },
        }
    }

    /// Adds a value; a call given more values than announced keeps them all.
    fn push(&mut self, value: Value) {
        if self.rest.capacity() == 0 && self.len < Self::INLINE {
            self.inline[self.len] = value;
            self.len += 1;
        } else {
            if self.rest.is_empty() {
                for slot in &mut self.inline[..self.len] {
                    self.rest.push(std::mem::replace(slot, Value::Unit));
                }
            }
            self.rest.push(value);
        }
    }

    fn as_mut_slice(&mut self) -> &mut [Value] {
        if self.rest.is_empty() {
            &mut self.inline[..self.len]
        } else {
            &mut self.rest
        }
    }
}

enum ControlFlow {
    /// Carry on with the next statement (the value of the statement just run, if any).
    Continue(Option<Value>),
    Return(Value),
    /// `break`: leave the innermost loop.
    Break,
    /// `continue`: start the innermost loop's next iteration.
    Next,
}

/// Live state-preserving Ahsare interpreter supporting hot reload, interactive UI rendering,
/// route dispatch, and `.ahsr` binary AST lowering.
/// A function of the running program as a call sees it.
#[derive(Clone)]
struct FnEntry {
    /// Shared, so that a call does not copy the declaration.
    decl: Arc<FnDecl>,
    /// What the function does to its arguments (`effects.rs`); set only when it changes a
    /// value it is given.
    effects: Option<Arc<crate::effects::FnEffects>>,
    /// The name is also a function built into the interpreter (and not a library function
    /// the program may redefine): a call tries the built-in first.
    builtin_first: bool,
}

pub struct AhsareInterpreter {
    program: Program,
    vars: BTreeMap<String, Value>,
    /// Names bound by the script's own statements outside any block. Functions read them
    /// (and update them in place) after their locals and before the declared globals.
    script: NameMap<Value>,
    tables: BTreeMap<String, Vec<Value>>,
    logs: Vec<String>,
    ui_actions: Vec<ButtonAction>,
    trace_events: Option<Vec<TraceEvent>>,
    eval_depth: usize,
    /// Lowest native stack address this evaluation may reach (see [`crate::stack`]). The
    /// browser build cannot measure its stack and never reads it.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    stack_floor: usize,
    /// The program's functions by name, with what a call needs to know about each.
    fn_table: NameMap<FnEntry>,
    /// The program's models by name.
    model_table: NameMap<Arc<ModelDecl>>,
    /// `false` until this interpreter has evaluated a `secret` expression or been handed a
    /// secret by its host. Until then no value can hold a secret, so the library skips the
    /// search for one inside each argument (which visits every element of a collection).
    secrets_seen: bool,
}

impl AhsareInterpreter {
    /// Lexes, parses, type/unit/secret checks, and initializes an [`AhsareInterpreter`].
    pub fn from_source(src: &str) -> Result<Self, LangError> {
        Self::from_source_internal(src, false).map_err(|(e, _)| e)
    }

    /// Like [`from_source`](Self::from_source), but a failing program also returns the lines it
    /// printed before the error (so a CLI can show them, as a native binary does).
    pub fn from_source_keeping_output(src: &str) -> Result<Self, (LangError, Vec<String>)> {
        Self::from_source_internal(src, false)
    }

    pub(crate) fn from_source_traced(src: &str) -> Result<Self, LangError> {
        Self::from_source_internal(src, true).map_err(|(e, _)| e)
    }

    fn from_source_internal(
        src: &str,
        enable_trace: bool,
    ) -> Result<Self, (LangError, Vec<String>)> {
        crate::error::clear_fault();
        let program = lex(src)
            .and_then(|tokens| parse(&tokens))
            .map_err(|e| (e, Vec::new()))?;
        if let Err(e) = check_program(&program) {
            crate::error::note_fault(crate::checker::last_checked_line());
            return Err((e, Vec::new()));
        }
        let mut interp = Self::empty(enable_trace);
        match interp.start(program) {
            Ok(()) => Ok(interp),
            Err(e) => Err((e, std::mem::take(&mut interp.logs))),
        }
    }

    fn empty(enable_trace: bool) -> Self {
        Self {
            program: Program {
                models: Vec::new(),
                globals: Vec::new(),
                functions: Vec::new(),
                views: Vec::new(),
                routes: Vec::new(),
                top_stmts: Vec::new(),
            },
            vars: BTreeMap::new(),
            script: NameMap::default(),
            tables: BTreeMap::new(),
            logs: Vec::new(),
            ui_actions: Vec::new(),
            trace_events: if enable_trace { Some(Vec::new()) } else { None },
            eval_depth: 0,
            stack_floor: 0,
            fn_table: NameMap::default(),
            model_table: NameMap::default(),
            secrets_seen: false,
        }
    }

    /// Installs a checked program and runs its global initializers and top-level statements.
    fn start(&mut self, program: Program) -> Result<(), LangError> {
        let interp = self;
        // Functions and models are installed before any global initializer runs, so an
        // initializer may call a function declared anywhere in the file, and that function sees
        // every global initialized before it (in source order).
        let globals = program.globals.clone();
        let views = program.views.clone();
        let models = program.models.clone();
        let top_stmts = program.top_stmts.clone();
        interp.install_program(program);

        let host_ctx = ExecCtx::host();
        for g in &globals {
            let mut empty_scopes = Scopes::new();
            let val = interp
                .eval_expr_inner(&g.init, &mut empty_scopes, None, None, 0, host_ctx)
                .inspect_err(|_| crate::error::note_fault(g.line))?;
            interp.vars.insert(g.name.clone(), val);
        }
        let mut init_vars = std::mem::take(&mut interp.vars);
        for v in &views {
            let mut view_scopes = Scopes::with_frame();
            interp.init_view_state_vars(
                &v.body,
                &mut view_scopes,
                &mut init_vars,
                false,
                &models,
                host_ctx,
            )?;
        }
        interp.vars = init_vars;

        if !top_stmts.is_empty() {
            // No frame of its own: what the script binds outside a block goes to `script`.
            let mut scopes = Scopes::new();
            let _ = interp.exec_stmts(&top_stmts, &mut scopes, 0, host_ctx)?;
        }

        Ok(())
    }

    /// Parses and checks `new_src`, updating functions, views, routes, and newly added variables
    /// while preserving existing live values of matching `var` / `sync var` names.
    pub fn hot_reload_source(&mut self, new_src: &str) -> Result<(), LangError> {
        let tokens = lex(new_src)?;
        let new_program = parse(&tokens)?;
        check_program(&new_program)?;

        // New globals are initialized against the NEW program (so they may call functions the
        // reload adds); on any failure the previous program and live values are restored intact.
        let globals = new_program.globals.clone();
        let views = new_program.views.clone();
        let models = new_program.models.clone();
        let old_program = self.install_program(new_program);
        let old_vars = std::mem::take(&mut self.vars);

        match self.init_reloaded_state(&globals, &views, &models, &old_vars) {
            Ok(()) => {
                self.ui_actions.clear();
                Ok(())
            }
            Err(e) => {
                self.install_program(old_program);
                self.vars = old_vars;
                Err(e)
            }
        }
    }

    /// Makes `program` the running program and returns the one it replaces.
    fn install_program(&mut self, program: Program) -> Program {
        let effects = crate::effects::analyze(&program);
        self.fn_table.clear();
        for func in &program.functions {
            // As with a linear search, the first declaration of a name is the one called.
            self.fn_table
                .entry(func.name.clone())
                .or_insert_with(|| FnEntry {
                    decl: Arc::new(func.clone()),
                    effects: effects.get(&func.name).filter(|e| e.lends_any()).cloned(),
                    builtin_first: is_interp_builtin(&func.name)
                        && !stdlib::is_stdlib_function(&func.name),
                });
        }
        self.model_table.clear();
        for model in &program.models {
            self.model_table
                .entry(model.name.clone())
                .or_insert_with(|| Arc::new(model.clone()));
        }
        std::mem::replace(&mut self.program, program)
    }

    /// Builds `self.vars` for a hot-reloaded program: live values are kept for globals that
    /// already existed, new globals are initialized in source order.
    fn init_reloaded_state(
        &mut self,
        globals: &[GlobalVarDecl],
        views: &[ViewDecl],
        models: &[ModelDecl],
        old_vars: &BTreeMap<String, Value>,
    ) -> Result<(), LangError> {
        let host_ctx = ExecCtx::host();
        for g in globals {
            let val = match old_vars.get(&g.name) {
                Some(live_val) => live_val.clone(),
                None => {
                    let mut empty_scopes = Scopes::new();
                    self.eval_expr_inner(&g.init, &mut empty_scopes, None, None, 0, host_ctx)?
                }
            };
            self.vars.insert(g.name.clone(), val);
        }
        // View state initialization reads live values from `self.vars`, so the previous values
        // stay visible there while the new state is collected into `next_vars`.
        let mut next_vars = std::mem::replace(&mut self.vars, old_vars.clone());
        let mut result = Ok(());
        for v in views {
            let mut view_scopes = Scopes::with_frame();
            result = self.init_view_state_vars(
                &v.body,
                &mut view_scopes,
                &mut next_vars,
                true,
                models,
                host_ctx,
            );
            if result.is_err() {
                break;
            }
        }
        self.vars = next_vars;
        result
    }

    /// Invokes a top-level Ahsare function by name with the supplied arguments.
    pub fn eval_fn(&mut self, name: &str, args: &[Value]) -> Result<Value, LangError> {
        if !self.secrets_seen && args.iter().any(Value::contains_secret) {
            self.secrets_seen = true;
        }
        self.eval_fn_depth(name, &mut args.to_vec(), 0, ExecCtx::host())
    }

    /// Evaluates all `view` / `ekran` declarations into a tree of [`UiNode`]s and records button actions.
    pub fn render_ui(&mut self) -> Result<Vec<UiNode>, LangError> {
        self.ui_actions.clear();
        let views = self.program.views.clone();
        let mut out = Vec::new();
        for view in &views {
            let mut scopes = Scopes::with_frame();
            let mut nodes = self.render_ui_stmts(&view.body, &mut scopes)?;
            out.append(&mut nodes);
        }
        Ok(out)
    }

    /// Executes the action associated with button `action_id` from the rendered view.
    pub fn dispatch_ui_action(&mut self, action_id: usize) -> Result<(), LangError> {
        if self.ui_actions.is_empty() && !self.program.views.is_empty() {
            let _ = self.render_ui()?;
        }
        let action = self
            .ui_actions
            .get(action_id)
            .cloned()
            .ok_or_else(|| LangError::UnknownSymbol(format!("UI action id {action_id}")))?;
        let ButtonAction::Stmts(stmts) = action;
        let mut scopes = Scopes::with_frame();
        let _ = self.exec_stmts(&stmts, &mut scopes, 0, ExecCtx::host())?;
        Ok(())
    }

    /// Updates a live state variable with an `i64` value (e.g. from a UI slider interaction).
    pub fn set_var_i64(&mut self, name: &str, value: i64) {
        self.vars.insert(name.to_string(), Value::Int(value));
    }

    /// Returns a reference to a live global variable value if present.
    pub fn get_var(&self, name: &str) -> Option<&Value> {
        self.vars.get(name)
    }

    /// Returns a map of all live global variables.
    pub fn vars(&self) -> &BTreeMap<String, Value> {
        &self.vars
    }

    /// Dispatches an HTTP route (`route` / `rota`) matching `method` and `path` and returns its formatted response.
    pub fn eval_route(&mut self, method: &str, path: &str) -> Result<String, LangError> {
        let method_upper = method.to_ascii_uppercase();
        let route_body = self
            .program
            .routes
            .iter()
            .find(|r| r.method == method_upper && r.path == path)
            .map(|r| r.body.clone())
            .ok_or_else(|| LangError::UnknownSymbol(format!("Route {method_upper} {path}")))?;

        let mut scopes = Scopes::with_frame();
        let val = match self.exec_stmts(&route_body, &mut scopes, 0, ExecCtx::host())? {
            ControlFlow::Return(v) => v,
            ControlFlow::Continue(Some(v)) => v,
            ControlFlow::Continue(None) | ControlFlow::Break | ControlFlow::Next => Value::Unit,
        };
        val.to_observable_string("route response")
    }

    /// Returns all lines emitted by `print` / `yaz` during interpreter execution.
    pub fn logs(&self) -> &[String] {
        &self.logs
    }

    /// Lowers the current Ahsare program into a serializable `.ahsr` [`AstModule`].
    pub fn lower_to_binary_ast(&self, module_name: &str) -> AstModule {
        lower_to_binary_ast(&self.program, module_name)
    }

    /// Computes the content-addressed BLAKE3 semantic hash of the current program.
    pub fn semantic_hash(&self) -> NodeHash {
        program_semantic_hash(&self.program)
    }

    pub(crate) fn has_fn(&self, name: &str) -> bool {
        self.fn_table.contains_key(name)
    }

    pub(crate) fn first_fn_name(&self) -> Option<&str> {
        self.program.functions.first().map(|f| f.name.as_str())
    }

    pub(crate) fn has_top_stmts(&self) -> bool {
        !self.program.top_stmts.is_empty()
    }

    pub(crate) fn take_trace_events(&mut self) -> Vec<TraceEvent> {
        self.trace_events.take().unwrap_or_default()
    }

    /// Calls `name`. The argument values are moved into the call; when it ends, with a value
    /// or an error, `args[i]` of every lent parameter (`effects.rs`) holds what the caller's
    /// place gets back.
    fn eval_fn_depth(
        &mut self,
        name: &str,
        args: &mut [Value],
        depth: usize,
        caller_ctx: ExecCtx<'_>,
    ) -> Result<Value, LangError> {
        if depth >= MAX_CALL_DEPTH {
            return Err(LangError::RuntimeError(format!(
                "Maximum call depth ({MAX_CALL_DEPTH}) exceeded calling `{name}`"
            )));
        }
        let entry = self
            .fn_table
            .get(name)
            .cloned()
            .ok_or_else(|| LangError::UnknownSymbol(name.to_string()))?;
        self.run_fn(
            &entry.decl,
            entry.effects.as_deref(),
            args,
            depth,
            caller_ctx,
        )
    }

    /// Runs the body of `func` (see [`Self::eval_fn_depth`]); `effects` is set when the
    /// function changes a value it is given.
    fn run_fn(
        &mut self,
        func: &FnDecl,
        effects: Option<&crate::effects::FnEffects>,
        args: &mut [Value],
        depth: usize,
        caller_ctx: ExecCtx<'_>,
    ) -> Result<Value, LangError> {
        let name = func.name.as_str();
        if depth >= MAX_CALL_DEPTH {
            return Err(LangError::RuntimeError(format!(
                "Maximum call depth ({MAX_CALL_DEPTH}) exceeded calling `{name}`"
            )));
        }

        if let Some(caller_name) = caller_ctx.fn_name {
            let missing = func.capabilities.missing_from(caller_ctx.caps);
            if !missing.is_pure() {
                return Err(LangError::CapabilityViolation {
                    fn_name: caller_name.to_string(),
                    missing: missing.to_string(),
                });
            }
        }

        if args.len() != func.params.len() {
            return Err(LangError::RuntimeError(format!(
                "Function `{name}` expects {} argument(s), got {}",
                func.params.len(),
                args.len()
            )));
        }

        let trace_slot = if let Some(events) = self.trace_events.as_mut() {
            if events.len() < MAX_TRACE_EVENTS {
                let idx = events.len();
                events.push(TraceEvent {
                    depth,
                    fn_name: func.name.clone(),
                    args: args.iter().map(format_trace_value).collect(),
                    result: String::new(),
                    elapsed_us: 0,
                });
                Some((idx, Instant::now()))
            } else {
                None
            }
        } else {
            None
        };

        let mut scopes = Scopes::for_call(func.params.len());
        for (p, arg) in func.params.iter().zip(args.iter_mut()) {
            scopes.bind(&p.name, std::mem::replace(arg, Value::Unit));
        }
        let fn_ctx = ExecCtx {
            caps: func.capabilities,
            fn_name: Some(&func.name),
            rebinds: effects.map(|e| &e.rebinds).filter(|r| !r.is_empty()),
        };

        let res = match self.exec_stmts(&func.body, &mut scopes, depth, fn_ctx) {
            Ok(ControlFlow::Return(v)) => Ok(v),
            Ok(ControlFlow::Continue(Some(v))) => Ok(v),
            Ok(ControlFlow::Continue(None) | ControlFlow::Break | ControlFlow::Next) => {
                Ok(Value::Unit)
            }
            Err(e) => Err(e),
        };

        if let Some(effects) = effects {
            for (i, p) in func.params.iter().enumerate() {
                if effects.lent[i] {
                    // The value the parameter had when it was given a new one, else its last.
                    args[i] = scopes.take_lent(&p.name).unwrap_or(Value::Unit);
                }
            }
        }

        if let Some((idx, started)) = trace_slot {
            let elapsed_us = started.elapsed().as_micros() as u64;
            if let Some(events) = self.trace_events.as_mut() {
                if let Some(ev) = events.get_mut(idx) {
                    ev.elapsed_us = elapsed_us;
                    ev.result = match &res {
                        Ok(val) => format_trace_value(val),
                        Err(err) => format!("error: {err}"),
                    };
                }
            }
        }

        res
    }

    fn render_ui_stmts<'a>(
        &mut self,
        stmts: &'a [UiStmt],
        scopes: &mut Scopes<'a>,
    ) -> Result<Vec<UiNode>, LangError> {
        let mut nodes = Vec::new();
        for stmt in stmts {
            match stmt {
                UiStmt::Title { expr, .. } => {
                    let val = self.eval_expr(expr, scopes, 0)?;
                    nodes.push(UiNode::Title(val.to_observable_string("Title")?));
                }
                UiStmt::Text { expr, .. } => {
                    let val = self.eval_expr(expr, scopes, 0)?;
                    nodes.push(UiNode::Text(val.to_observable_string("Text")?));
                }
                UiStmt::Badge { expr, .. } => {
                    let val = self.eval_expr(expr, scopes, 0)?;
                    nodes.push(UiNode::Badge(val.to_observable_string("Badge")?));
                }
                UiStmt::Button { label, action, .. } => {
                    let val = self.eval_expr(label, scopes, 0)?;
                    let label_str = val.to_observable_string("Button label")?;
                    let id = self.ui_actions.len();
                    self.ui_actions.push(action.clone());
                    nodes.push(UiNode::Button {
                        id,
                        label: label_str,
                    });
                }
                UiStmt::Slider {
                    label,
                    var_name,
                    min,
                    max,
                    ..
                } => {
                    let label_str = self
                        .eval_expr(label, scopes, 0)?
                        .to_observable_string("Slider label")?;
                    let current = self.lookup_var(var_name, scopes, None)?.as_i64()?;
                    let min_val = self.eval_expr(min, scopes, 0)?.as_i64()?;
                    let max_val = self.eval_expr(max, scopes, 0)?.as_i64()?;
                    nodes.push(UiNode::Slider {
                        var_name: var_name.clone(),
                        label: label_str,
                        current,
                        min: min_val,
                        max: max_val,
                    });
                }
                UiStmt::Progress {
                    label, value, max, ..
                } => {
                    let label_str = self
                        .eval_expr(label, scopes, 0)?
                        .to_observable_string("Progress label")?;
                    let v = self.eval_expr(value, scopes, 0)?.as_f64()?;
                    let m = self.eval_expr(max, scopes, 0)?.as_f64()?;
                    nodes.push(UiNode::Progress {
                        label: label_str,
                        value: v,
                        max: m,
                    });
                }
                UiStmt::Container { kind, children, .. } => {
                    scopes.push_frame();
                    let rendered_children = self.render_ui_stmts(children, scopes)?;
                    scopes.pop_frame();
                    nodes.push(UiNode::Container {
                        kind: kind.clone(),
                        children: rendered_children,
                    });
                }
                UiStmt::If {
                    cond,
                    then_body,
                    else_body,
                    ..
                } => {
                    let c = self.eval_expr(cond, scopes, 0)?.as_bool()?;
                    scopes.push_frame();
                    let mut branch_nodes = if c {
                        self.render_ui_stmts(then_body, scopes)?
                    } else {
                        self.render_ui_stmts(else_body, scopes)?
                    };
                    scopes.pop_frame();
                    nodes.append(&mut branch_nodes);
                }
                UiStmt::Stmt(s) => {
                    if let Stmt::Assign { name, value, .. } = s {
                        let in_local = scopes.contains(name);
                        if !in_local {
                            if !self.vars.contains_key(name) {
                                let val = self.eval_expr(value, scopes, 0)?;
                                self.vars.insert(name.clone(), val);
                            }
                            continue;
                        }
                    }
                    let _ = self.exec_stmt(s, scopes, 0, ExecCtx::host())?;
                }
            }
        }
        Ok(nodes)
    }

    fn init_view_state_vars<'a>(
        &mut self,
        stmts: &'a [UiStmt],
        scopes: &mut Scopes<'a>,
        target_vars: &mut BTreeMap<String, Value>,
        use_live_vars: bool,
        models: &[ModelDecl],
        ctx: ExecCtx<'_>,
    ) -> Result<(), LangError> {
        for stmt in stmts {
            match stmt {
                UiStmt::Stmt(Stmt::Let { name, value, .. }) => {
                    let val = self.eval_expr_inner(
                        value,
                        scopes,
                        Some(target_vars),
                        Some(models),
                        0,
                        ctx,
                    )?;
                    scopes.bind(name, val);
                }
                UiStmt::Stmt(Stmt::Assign { name, value, .. }) => {
                    let in_local = scopes.contains(name);
                    if !in_local && !target_vars.contains_key(name) {
                        if use_live_vars {
                            if let Some(live_val) = self.vars.get(name).cloned() {
                                target_vars.insert(name.clone(), live_val);
                                continue;
                            }
                        }
                        let val = self.eval_expr_inner(
                            value,
                            scopes,
                            Some(target_vars),
                            Some(models),
                            0,
                            ctx,
                        )?;
                        target_vars.insert(name.clone(), val);
                    }
                }
                UiStmt::Container { children, .. } => {
                    scopes.push_frame();
                    let res = self.init_view_state_vars(
                        children,
                        scopes,
                        target_vars,
                        use_live_vars,
                        models,
                        ctx,
                    );
                    scopes.pop_frame();
                    res?;
                }
                UiStmt::If {
                    cond,
                    then_body,
                    else_body,
                    ..
                } => {
                    let c = self
                        .eval_expr_inner(cond, scopes, Some(target_vars), Some(models), 0, ctx)?
                        .as_bool()?;
                    scopes.push_frame();
                    let branch = if c { then_body } else { else_body };
                    let res = self.init_view_state_vars(
                        branch,
                        scopes,
                        target_vars,
                        use_live_vars,
                        models,
                        ctx,
                    );
                    scopes.pop_frame();
                    res?;
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn exec_stmts<'a>(
        &mut self,
        stmts: &'a [Stmt],
        scopes: &mut Scopes<'a>,
        depth: usize,
        ctx: ExecCtx<'_>,
    ) -> Result<ControlFlow, LangError> {
        let mut last_val = None;
        for stmt in stmts {
            match self.exec_stmt(stmt, scopes, depth, ctx) {
                Ok(ControlFlow::Continue(v)) => last_val = v,
                Ok(jump) => return Ok(jump),
                Err(e) => {
                    // The innermost statement is the first to see the error.
                    crate::error::note_fault(stmt.line());
                    return Err(e);
                }
            }
        }
        Ok(ControlFlow::Continue(last_val))
    }

    #[inline(never)]
    fn exec_stmt<'a>(
        &mut self,
        stmt: &'a Stmt,
        scopes: &mut Scopes<'a>,
        depth: usize,
        ctx: ExecCtx<'_>,
    ) -> Result<ControlFlow, LangError> {
        self.enter_eval()?;
        let res = self.exec_stmt_node(stmt, scopes, depth, ctx);
        self.eval_depth -= 1;
        res
    }

    #[inline(never)]
    fn exec_stmt_node<'a>(
        &mut self,
        stmt: &'a Stmt,
        scopes: &mut Scopes<'a>,
        depth: usize,
        ctx: ExecCtx<'_>,
    ) -> Result<ControlFlow, LangError> {
        match stmt {
            Stmt::Let { name, value, .. } => {
                let val = self.eval_expr_ctx(value, scopes, depth, ctx)?;
                if scopes.depth() == 1 {
                    detach_lent(name, scopes, ctx);
                }
                if scopes.depth() > 0 {
                    scopes.bind(name, val);
                } else {
                    self.script.insert(name.clone(), val);
                }
                Ok(ControlFlow::Continue(None))
            }
            Stmt::Assign { name, value, .. } => {
                // `s = s + more` grows `s` in place when evaluating `more` cannot touch `s`
                // (it calls nothing), instead of copying `s` on every pass of a loop.
                if let Expr::Binary {
                    op: BinOp::Add,
                    left,
                    right,
                    ..
                } = value
                {
                    if matches!(left.as_ref(), Expr::Var(l, _) if l == name)
                        && is_call_free(right)
                        && self.var_mut(name, scopes).is_some()
                    {
                        let rhs = self.eval_expr_ctx(right, scopes, depth, ctx)?;
                        detach_lent(name, scopes, ctx);
                        return self.add_to_var(name, rhs, scopes);
                    }
                }
                let val = self.eval_expr_ctx(value, scopes, depth, ctx)?;
                if !crate::effects::is_method_store_back(name, value) {
                    detach_lent(name, scopes, ctx);
                }
                self.assign_var(name, val, scopes)?;
                Ok(ControlFlow::Continue(None))
            }
            Stmt::CompoundAssign {
                name, op, value, ..
            } => {
                let rhs = self.eval_expr_ctx(value, scopes, depth, ctx)?;
                detach_lent(name, scopes, ctx);
                if *op == CompoundOp::AddAssign {
                    return self.add_to_var(name, rhs, scopes);
                }
                if let Some(slot) = self.var_mut(name, scopes) {
                    if let Some(updated) = number_op(op.bin_op(), slot, &rhs) {
                        *slot = updated;
                        return Ok(ControlFlow::Continue(None));
                    }
                }
                let lhs = self.lookup_var(name, scopes, None)?;
                let op_str = op.bin_op().as_str();
                let updated = eval_arith(op_str, lhs, rhs)?;
                self.assign_var(name, updated, scopes)?;
                Ok(ControlFlow::Continue(None))
            }
            Stmt::IndexAssign {
                target,
                index,
                op,
                value,
                ..
            } => self.exec_index_assign(target, index, *op, value, scopes, depth, ctx),
            Stmt::FieldAssign {
                target,
                field,
                op,
                value,
                ..
            } => self.exec_field_assign(target, field, *op, value, scopes, depth, ctx),
            Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                let c = truth(self.eval_expr_ctx(cond, scopes, depth, ctx)?)?;
                scopes.push_frame();
                let res = if c {
                    self.exec_stmts(then_body, scopes, depth, ctx)?
                } else {
                    self.exec_stmts(else_body, scopes, depth, ctx)?
                };
                scopes.pop_frame();
                Ok(res)
            }
            Stmt::Try {
                body,
                err_name,
                handler,
                recover_only,
                ..
            } => {
                let saved_scopes = scopes.depth();
                scopes.push_frame();
                let res = self.exec_stmts(body, scopes, depth, ctx);
                scopes.truncate(saved_scopes);
                match res {
                    Ok(flow) => Ok(flow),
                    Err(err) => {
                        let message = match catchable_message(&err) {
                            Some(m) if !*recover_only || err.is_recoverable() => m,
                            _ => return Err(err),
                        };
                        crate::error::clear_fault();
                        // Output printed by the failed block before the error stays, as in
                        // Python; the block's local scopes are discarded.
                        scopes.push_frame();
                        if let Some(name) = err_name {
                            scopes.bind(name, Value::Str(message));
                        }
                        let res = self.exec_stmts(handler, scopes, depth, ctx);
                        scopes.truncate(saved_scopes);
                        res
                    }
                }
            }
            Stmt::Raise { value, .. } => {
                let val = self.eval_expr_ctx(value, scopes, depth, ctx)?;
                Err(LangError::Raised(format!("{val}")))
            }
            Stmt::Break { .. } => Ok(ControlFlow::Break),
            Stmt::Continue { .. } => Ok(ControlFlow::Next),
            Stmt::While { cond, body, .. } => self.exec_while_stmt(cond, body, scopes, depth, ctx),
            Stmt::For {
                var, iter, body, ..
            } => self.exec_for_stmt(var, iter, body, scopes, depth, ctx),
            Stmt::Return { value, .. } => {
                let val = match value {
                    Some(expr) => self.eval_expr_ctx(expr, scopes, depth, ctx)?,
                    None => Value::Unit,
                };
                Ok(ControlFlow::Return(val))
            }
            Stmt::Expr { expr, .. } => {
                let val = self.eval_expr_ctx(expr, scopes, depth, ctx)?;
                Ok(ControlFlow::Continue(Some(val)))
            }
        }
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn exec_index_assign<'a>(
        &mut self,
        target: &'a Expr,
        index: &'a Expr,
        op: Option<CompoundOp>,
        value: &'a Expr,
        scopes: &mut Scopes<'a>,
        depth: usize,
        ctx: ExecCtx<'_>,
    ) -> Result<ControlFlow, LangError> {
        let rhs = self.eval_expr_ctx(value, scopes, depth, ctx)?;
        let idx_val = self.eval_expr_ctx(index, scopes, depth, ctx)?;
        let insert_if_missing = op.is_none();
        if let Expr::Var(root, _) = target {
            // `name[index] = value`: the one step needs no list of its own.
            let steps = [PlaceStep::Index(idx_val)];
            self.mutate_place(root, &steps, scopes, insert_if_missing, |slot| {
                store_in_slot(slot, op, rhs)
            })?;
            return Ok(ControlFlow::Continue(None));
        }
        let (root, mut steps) = self.resolve_place(target, scopes, depth, ctx)?;
        steps.push(PlaceStep::Index(idx_val));
        self.mutate_place(root, &steps, scopes, insert_if_missing, |slot| {
            store_in_slot(slot, op, rhs)
        })?;
        Ok(ControlFlow::Continue(None))
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn exec_field_assign<'a>(
        &mut self,
        target: &'a Expr,
        field: &'a str,
        op: Option<CompoundOp>,
        value: &'a Expr,
        scopes: &mut Scopes<'a>,
        depth: usize,
        ctx: ExecCtx<'_>,
    ) -> Result<ControlFlow, LangError> {
        let rhs = self.eval_expr_ctx(value, scopes, depth, ctx)?;
        if let Expr::Var(root, _) = target {
            // `name.field = value`: the one step needs no list of its own.
            let steps = [PlaceStep::Field(field)];
            self.mutate_place(root, &steps, scopes, false, |slot| {
                store_in_slot(slot, op, rhs)
            })?;
            return Ok(ControlFlow::Continue(None));
        }
        let (root, mut steps) = self.resolve_place(target, scopes, depth, ctx)?;
        steps.push(PlaceStep::Field(field));
        self.mutate_place(root, &steps, scopes, false, |slot| {
            store_in_slot(slot, op, rhs)
        })?;
        Ok(ControlFlow::Continue(None))
    }

    #[inline(never)]
    fn exec_while_stmt<'a>(
        &mut self,
        cond: &'a Expr,
        body: &'a [Stmt],
        scopes: &mut Scopes<'a>,
        depth: usize,
        ctx: ExecCtx<'_>,
    ) -> Result<ControlFlow, LangError> {
        let mut iterations = 0usize;
        loop {
            let c = truth(self.eval_expr_ctx(cond, scopes, depth, ctx)?)?;
            if !c {
                break;
            }
            // Like `for`: the body runs at most MAX_LOOP_ITERATIONS times, and only an
            // iteration beyond that fails.
            if iterations >= MAX_LOOP_ITERATIONS {
                return Err(LangError::RuntimeError(format!(
                    "Loop iteration limit ({MAX_LOOP_ITERATIONS}) exceeded"
                )));
            }
            iterations += 1;
            scopes.push_frame();
            let cf = self.exec_stmts(body, scopes, depth, ctx)?;
            scopes.pop_frame();
            match cf {
                ControlFlow::Return(v) => return Ok(ControlFlow::Return(v)),
                ControlFlow::Break => break,
                ControlFlow::Continue(_) | ControlFlow::Next => {}
            }
        }
        Ok(ControlFlow::Continue(None))
    }

    #[inline(never)]
    fn exec_for_stmt<'a>(
        &mut self,
        var: &'a str,
        iter: &'a Expr,
        body: &'a [Stmt],
        scopes: &mut Scopes<'a>,
        depth: usize,
        ctx: ExecCtx<'_>,
    ) -> Result<ControlFlow, LangError> {
        if let Expr::Range { start, end, .. } = iter {
            let s = extract_range_bound(&self.eval_expr_ctx(start, scopes, depth, ctx)?)?;
            let e = extract_range_bound(&self.eval_expr_ctx(end, scopes, depth, ctx)?)?;
            let mut curr = s;
            let mut iterations = 0usize;
            while curr < e {
                if iterations >= MAX_LOOP_ITERATIONS {
                    return Err(LangError::RuntimeError(format!(
                        "Loop iteration limit ({MAX_LOOP_ITERATIONS}) exceeded"
                    )));
                }
                iterations += 1;
                scopes.push_frame();
                scopes.bind(var, Value::Int(curr));
                let cf = self.exec_stmts(body, scopes, depth, ctx)?;
                scopes.pop_frame();
                match cf {
                    ControlFlow::Return(v) => return Ok(ControlFlow::Return(v)),
                    ControlFlow::Break => break,
                    ControlFlow::Continue(_) | ControlFlow::Next => {}
                }
                curr += 1;
            }
            return Ok(ControlFlow::Continue(None));
        }

        let iter_val = self.eval_expr_ctx(iter, scopes, depth, ctx)?;
        // A list is walked in place: the loop holds the items as they were when it started,
        // and a body that changes the list gets its own copy (so the loop still visits the
        // original items, as before).
        let items = match iter_val {
            Value::List(items) => items,
            other => Arc::new(stdlib::iteration_items(other)?),
        };
        for (iterations, item) in items.iter().enumerate() {
            if iterations >= MAX_LOOP_ITERATIONS {
                return Err(LangError::RuntimeError(format!(
                    "Loop iteration limit ({MAX_LOOP_ITERATIONS}) exceeded"
                )));
            }
            scopes.push_frame();
            scopes.bind(var, item.clone());
            let cf = self.exec_stmts(body, scopes, depth, ctx)?;
            scopes.pop_frame();
            match cf {
                ControlFlow::Return(v) => return Ok(ControlFlow::Return(v)),
                ControlFlow::Break => break,
                ControlFlow::Continue(_) | ControlFlow::Next => {}
            }
        }
        Ok(ControlFlow::Continue(None))
    }

    fn eval_expr<'a>(
        &mut self,
        expr: &'a Expr,
        scopes: &mut Scopes<'a>,
        depth: usize,
    ) -> Result<Value, LangError> {
        self.eval_expr_inner(expr, scopes, None, None, depth, ExecCtx::host())
    }

    fn eval_expr_ctx<'a>(
        &mut self,
        expr: &'a Expr,
        scopes: &mut Scopes<'a>,
        depth: usize,
        ctx: ExecCtx<'_>,
    ) -> Result<Value, LangError> {
        self.eval_expr_inner(expr, scopes, None, None, depth, ctx)
    }

    fn eval_expr_inner<'a>(
        &mut self,
        expr: &'a Expr,
        scopes: &mut Scopes<'a>,
        globals_override: Option<&BTreeMap<String, Value>>,
        models_override: Option<&[ModelDecl]>,
        depth: usize,
        ctx: ExecCtx<'_>,
    ) -> Result<Value, LangError> {
        // A number or a name is read on the spot. It is charged the nesting level it stands
        // at (so the limit fails where it always did) but needs no stack check of its own.
        if self.eval_depth < MAX_EVAL_DEPTH {
            match expr {
                Expr::IntLit(n, _) => return Ok(Value::Int(*n)),
                Expr::FloatLit(f, _) => return Ok(Value::Float(*f)),
                Expr::Var(name, _) => return self.lookup_var(name, scopes, globals_override),
                _ => {}
            }
        }
        self.enter_eval()?;
        let res = self.eval_expr_node(expr, scopes, globals_override, models_override, depth, ctx);
        self.eval_depth -= 1;
        res
    }

    /// Charges one level of evaluation nesting; fails once [`MAX_EVAL_DEPTH`] is exceeded.
    #[inline(always)]
    fn enter_eval(&mut self) -> Result<(), LangError> {
        if self.eval_depth >= MAX_EVAL_DEPTH {
            return Err(nesting_error());
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            if self.eval_depth == 0 {
                self.stack_floor = crate::stack::floor();
            } else if crate::stack::here_inline() < self.stack_floor {
                return Err(stack_error());
            }
        }
        self.eval_depth += 1;
        Ok(())
    }

    fn eval_expr_node<'a>(
        &mut self,
        expr: &'a Expr,
        scopes: &mut Scopes<'a>,
        globals_override: Option<&BTreeMap<String, Value>>,
        models_override: Option<&[ModelDecl]>,
        depth: usize,
        ctx: ExecCtx<'_>,
    ) -> Result<Value, LangError> {
        match expr {
            Expr::IntLit(n, _) => Ok(Value::Int(*n)),
            Expr::FloatLit(f, _) => Ok(Value::Float(*f)),
            Expr::BoolLit(b, _) => Ok(Value::Bool(*b)),
            Expr::StrLit(s, _) => Ok(Value::Str(s.clone())),
            Expr::UnitLit(_) => Ok(Value::Unit),
            Expr::QtyLit {
                raw, dim, label, ..
            } => Ok(Value::Qty {
                raw: *raw,
                dim: *dim,
                label: label.clone(),
            }),
            Expr::StrInterp(parts, _) => {
                self.eval_str_interp(parts, scopes, globals_override, models_override, depth, ctx)
            }
            Expr::Var(name, _) => self.lookup_var(name, scopes, globals_override),
            Expr::Unary { op, expr, .. } => {
                let val = self.eval_expr_inner(
                    expr,
                    scopes,
                    globals_override,
                    models_override,
                    depth,
                    ctx,
                )?;
                match op {
                    UnaryOp::Neg => eval_neg(val),
                    UnaryOp::Not => eval_not(val),
                }
            }
            Expr::Binary {
                op, left, right, ..
            } => self.eval_binary_expr(
                *op,
                left,
                right,
                scopes,
                globals_override,
                models_override,
                depth,
                ctx,
            ),
            Expr::Secret { expr, .. } => {
                let inner = self.eval_expr_inner(
                    expr,
                    scopes,
                    globals_override,
                    models_override,
                    depth,
                    ctx,
                )?;
                self.secrets_seen = true;
                if inner.is_secret() {
                    Ok(inner)
                } else {
                    Ok(Value::Secret(Box::new(inner)))
                }
            }
            Expr::Print { args, .. } => {
                self.eval_print_expr(args, scopes, globals_override, models_override, depth, ctx)
            }
            Expr::ListLit(items, _) => {
                self.eval_list_lit(items, scopes, globals_override, models_override, depth, ctx)
            }
            Expr::Cond {
                cond,
                then_expr,
                else_expr,
                ..
            } => {
                let chosen = if self
                    .eval_expr_inner(cond, scopes, globals_override, models_override, depth, ctx)?
                    .as_bool()?
                {
                    then_expr
                } else {
                    else_expr
                };
                self.eval_expr_inner(
                    chosen,
                    scopes,
                    globals_override,
                    models_override,
                    depth,
                    ctx,
                )
            }
            Expr::ListComp {
                item,
                vars,
                iter,
                cond,
                ..
            } => self.eval_list_comp(
                ListCompParts {
                    item,
                    vars,
                    iter,
                    cond: cond.as_deref(),
                },
                scopes,
                globals_override,
                models_override,
                depth,
                ctx,
            ),
            Expr::MapLit(entries, _) => self.eval_map_lit(
                entries,
                scopes,
                globals_override,
                models_override,
                depth,
                ctx,
            ),
            Expr::Range { start, end, .. } => self.eval_range_expr(
                start,
                end,
                scopes,
                globals_override,
                models_override,
                depth,
                ctx,
            ),
            Expr::Index { target, index, .. } => {
                // `name[index]` reads the element where it is stored when evaluating the index
                // cannot change `name` (it calls nothing); a String is then not copied.
                if let Expr::Var(name, _) = target.as_ref() {
                    if is_call_free(index) && self.var_ref(name, scopes, globals_override).is_some()
                    {
                        let idx = self.eval_expr_inner(
                            index,
                            scopes,
                            globals_override,
                            models_override,
                            depth,
                            ctx,
                        )?;
                        return match self.var_ref(name, scopes, globals_override) {
                            Some(tgt) => eval_index(tgt, idx),
                            None => Err(LangError::UnknownSymbol(name.clone())),
                        };
                    }
                }
                let tgt = self.eval_expr_inner(
                    target,
                    scopes,
                    globals_override,
                    models_override,
                    depth,
                    ctx,
                )?;
                let idx = self.eval_expr_inner(
                    index,
                    scopes,
                    globals_override,
                    models_override,
                    depth,
                    ctx,
                )?;
                eval_index(&tgt, idx)
            }
            Expr::FieldAccess { target, field, .. } => {
                // `name.field` is read where `name` is stored: a record is not copied to
                // read one field of it.
                if let Expr::Var(name, _) = target.as_ref() {
                    if self.eval_depth < MAX_EVAL_DEPTH {
                        if let Some(tgt) = self.var_ref(name, scopes, globals_override) {
                            return field_of(tgt, field);
                        }
                    }
                }
                let tgt = self.eval_expr_inner(
                    target,
                    scopes,
                    globals_override,
                    models_override,
                    depth,
                    ctx,
                )?;
                field_of(&tgt, field)
            }
            Expr::MethodCall {
                target,
                method,
                args,
                ..
            } => self.eval_method_expr(
                target,
                method,
                args,
                scopes,
                globals_override,
                models_override,
                depth,
                ctx,
            ),
            Expr::ModelInit { name, fields, .. } => {
                let model = self
                    .find_model(name, models_override)
                    .ok_or_else(|| LangError::UnknownSymbol(name.clone()))?;
                let mut named = fields.iter().map(|(field, value)| (field.as_str(), value));
                self.eval_model_init(
                    &model,
                    &mut named,
                    scopes,
                    globals_override,
                    models_override,
                    depth,
                    ctx,
                )
            }
            Expr::Call { name, args, .. } => self.eval_call_expr(
                name,
                args,
                scopes,
                globals_override,
                models_override,
                depth,
                ctx,
            ),
        }
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn eval_str_interp<'a>(
        &mut self,
        parts: &'a [InterpPart],
        scopes: &mut Scopes<'a>,
        globals_override: Option<&BTreeMap<String, Value>>,
        models_override: Option<&[ModelDecl]>,
        depth: usize,
        ctx: ExecCtx<'_>,
    ) -> Result<Value, LangError> {
        let mut out = String::new();
        for part in parts {
            match part {
                InterpPart::Lit(s) => out.push_str(s),
                InterpPart::Expr(inner) => {
                    let val = self.eval_expr_inner(
                        inner,
                        scopes,
                        globals_override,
                        models_override,
                        depth,
                        ctx,
                    )?;
                    let s = val.to_observable_string("string interpolation")?;
                    out.push_str(&s);
                }
            }
        }
        Ok(Value::Str(out))
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn eval_binary_expr<'a>(
        &mut self,
        op: BinOp,
        left: &'a Expr,
        right: &'a Expr,
        scopes: &mut Scopes<'a>,
        globals_override: Option<&BTreeMap<String, Value>>,
        models_override: Option<&[ModelDecl]>,
        depth: usize,
        ctx: ExecCtx<'_>,
    ) -> Result<Value, LangError> {
        if op == BinOp::And {
            let l = self
                .eval_expr_inner(left, scopes, globals_override, models_override, depth, ctx)?
                .as_bool()?;
            if !l {
                return Ok(Value::Bool(false));
            }
            let r = self
                .eval_expr_inner(right, scopes, globals_override, models_override, depth, ctx)?
                .as_bool()?;
            return Ok(Value::Bool(r));
        }
        if op == BinOp::Or {
            let l = self
                .eval_expr_inner(left, scopes, globals_override, models_override, depth, ctx)?
                .as_bool()?;
            if l {
                return Ok(Value::Bool(true));
            }
            let r = self
                .eval_expr_inner(right, scopes, globals_override, models_override, depth, ctx)?
                .as_bool()?;
            return Ok(Value::Bool(r));
        }

        let l =
            self.eval_expr_inner(left, scopes, globals_override, models_override, depth, ctx)?;
        let r =
            self.eval_expr_inner(right, scopes, globals_override, models_override, depth, ctx)?;
        if let Some(value) = number_op(op, &l, &r) {
            return Ok(value);
        }
        match op {
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem => {
                eval_arith(op.as_str(), l, r)
            }
            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                eval_cmp(op.as_str(), l, r)
            }
            BinOp::And | BinOp::Or => unreachable!(),
        }
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn eval_print_expr<'a>(
        &mut self,
        args: &'a [Expr],
        scopes: &mut Scopes<'a>,
        globals_override: Option<&BTreeMap<String, Value>>,
        models_override: Option<&[ModelDecl]>,
        depth: usize,
        ctx: ExecCtx<'_>,
    ) -> Result<Value, LangError> {
        let mut rendered = Vec::with_capacity(args.len());
        for arg in args {
            let val =
                self.eval_expr_inner(arg, scopes, globals_override, models_override, depth, ctx)?;
            rendered.push(val.to_observable_string("print")?);
        }
        self.logs.push(rendered.join(" "));
        Ok(Value::Unit)
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn eval_list_lit<'a>(
        &mut self,
        items: &'a [Expr],
        scopes: &mut Scopes<'a>,
        globals_override: Option<&BTreeMap<String, Value>>,
        models_override: Option<&[ModelDecl]>,
        depth: usize,
        ctx: ExecCtx<'_>,
    ) -> Result<Value, LangError> {
        let mut out = Vec::with_capacity(items.len());
        for item in items {
            out.push(self.eval_expr_inner(
                item,
                scopes,
                globals_override,
                models_override,
                depth,
                ctx,
            )?);
        }
        Ok(Value::list(out))
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn eval_list_comp<'a>(
        &mut self,
        parts: ListCompParts<'a>,
        scopes: &mut Scopes<'a>,
        globals_override: Option<&BTreeMap<String, Value>>,
        models_override: Option<&[ModelDecl]>,
        depth: usize,
        ctx: ExecCtx<'_>,
    ) -> Result<Value, LangError> {
        let source = self.eval_expr_inner(
            parts.iter,
            scopes,
            globals_override,
            models_override,
            depth,
            ctx,
        )?;
        let elements = stdlib::iteration_items(source)?;
        if elements.len() > MAX_LOOP_ITERATIONS {
            return Err(LangError::RuntimeError(format!(
                "Loop iteration limit ({MAX_LOOP_ITERATIONS}) exceeded"
            )));
        }
        let mut out = Vec::new();
        for element in elements {
            if parts.vars.len() == 1 {
                scopes.push_frame();
                scopes.bind(&parts.vars[0], element);
            } else {
                let width = Value::Int(parts.vars.len() as i64);
                let unpacked = stdlib::call_function(stdlib::UNPACK_FN, &[element, width])?;
                scopes.push_frame();
                if let Some(Value::List(values)) = unpacked {
                    for (name, value) in parts.vars.iter().zip(unshare(values)) {
                        scopes.bind(name, value);
                    }
                }
            }
            let result = (|| {
                if let Some(cond) = parts.cond {
                    let keep = self
                        .eval_expr_inner(
                            cond,
                            scopes,
                            globals_override,
                            models_override,
                            depth,
                            ctx,
                        )?
                        .as_bool()?;
                    if !keep {
                        return Ok(None);
                    }
                }
                self.eval_expr_inner(
                    parts.item,
                    scopes,
                    globals_override,
                    models_override,
                    depth,
                    ctx,
                )
                .map(Some)
            })();
            scopes.pop_frame();
            if let Some(value) = result? {
                out.push(value);
            }
        }
        Ok(Value::list(out))
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn eval_map_lit<'a>(
        &mut self,
        entries: &'a [(Expr, Expr)],
        scopes: &mut Scopes<'a>,
        globals_override: Option<&BTreeMap<String, Value>>,
        models_override: Option<&[ModelDecl]>,
        depth: usize,
        ctx: ExecCtx<'_>,
    ) -> Result<Value, LangError> {
        let mut map = BTreeMap::new();
        for (k_expr, v_expr) in entries {
            let k_val = self.eval_expr_inner(
                k_expr,
                scopes,
                globals_override,
                models_override,
                depth,
                ctx,
            )?;
            let k = extract_map_key(k_val)?;
            let v = self.eval_expr_inner(
                v_expr,
                scopes,
                globals_override,
                models_override,
                depth,
                ctx,
            )?;
            map.insert(k, v);
        }
        Ok(Value::map(map))
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn eval_range_expr<'a>(
        &mut self,
        start: &'a Expr,
        end: &'a Expr,
        scopes: &mut Scopes<'a>,
        globals_override: Option<&BTreeMap<String, Value>>,
        models_override: Option<&[ModelDecl]>,
        depth: usize,
        ctx: ExecCtx<'_>,
    ) -> Result<Value, LangError> {
        let s = extract_range_bound(&self.eval_expr_inner(
            start,
            scopes,
            globals_override,
            models_override,
            depth,
            ctx,
        )?)?;
        let e = extract_range_bound(&self.eval_expr_inner(
            end,
            scopes,
            globals_override,
            models_override,
            depth,
            ctx,
        )?)?;
        if e > s && (i128::from(e) - i128::from(s)) > stdlib::MAX_BUILT_LEN as i128 {
            return Err(LangError::RuntimeError(format!(
                "Range size exceeds limit ({})",
                stdlib::MAX_BUILT_LEN
            )));
        }
        let items = (s..e).map(Value::Int).collect();
        Ok(Value::list(items))
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn eval_method_expr<'a>(
        &mut self,
        target: &'a Expr,
        method: &str,
        args: &'a [Expr],
        scopes: &mut Scopes<'a>,
        globals_override: Option<&BTreeMap<String, Value>>,
        models_override: Option<&[ModelDecl]>,
        depth: usize,
        ctx: ExecCtx<'_>,
    ) -> Result<Value, LangError> {
        if stdlib::is_mutating_list_method(method) {
            let mut eval_args = Vec::with_capacity(args.len());
            for a in args {
                eval_args.push(self.eval_expr_inner(
                    a,
                    scopes,
                    globals_override,
                    models_override,
                    depth,
                    ctx,
                )?);
            }
            if is_place_expr(target) {
                let (root, steps) = self.resolve_place(target, scopes, depth, ctx)?;
                return self.mutate_place(root, &steps, scopes, false, |slot| {
                    stdlib::mutate_list(slot, method, eval_args)
                });
            }
            // A temporary (`sorted(xs).pop()`): apply the method to a copy and return its result.
            let mut temp = self.eval_expr_inner(
                target,
                scopes,
                globals_override,
                models_override,
                depth,
                ctx,
            )?;
            return stdlib::mutate_list(&mut temp, method, eval_args);
        }

        let tgt = self.eval_expr_inner(
            target,
            scopes,
            globals_override,
            models_override,
            depth,
            ctx,
        )?;
        let mut eval_args = Vec::with_capacity(args.len());
        for a in args {
            eval_args.push(self.eval_expr_inner(
                a,
                scopes,
                globals_override,
                models_override,
                depth,
                ctx,
            )?);
        }
        eval_method_call(tgt, method, eval_args)
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn eval_call_expr<'a>(
        &mut self,
        name: &str,
        args: &'a [Expr],
        scopes: &mut Scopes<'a>,
        globals_override: Option<&BTreeMap<String, Value>>,
        models_override: Option<&[ModelDecl]>,
        depth: usize,
        ctx: ExecCtx<'_>,
    ) -> Result<Value, LangError> {
        let entry = self.fn_table.get(name).cloned();
        if entry.is_none() {
            if let Some(model) = self.find_model(name, models_override) {
                crate::checker::check_positional_count(name, model.fields.len(), args.len())?;
                let mut named = model.fields.iter().map(|f| f.name.as_str()).zip(args);
                return self.eval_model_init(
                    &model,
                    &mut named,
                    scopes,
                    globals_override,
                    models_override,
                    depth,
                    ctx,
                );
            }
        }
        // `len(name)` / `name.len` on a stored collection or String: no copy of the value, and
        // no search for secrets inside it while none exists.
        if name == "len" && entry.is_none() && !self.secrets_seen {
            if let [Expr::Var(var, _)] = args {
                match self.var_ref(var, scopes, globals_override) {
                    Some(Value::List(items)) => return Ok(Value::Int(items.len() as i64)),
                    Some(Value::Map(map)) => return Ok(Value::Int(map.len() as i64)),
                    Some(Value::Str(s)) => return Ok(Value::Int(stdlib::char_len(s) as i64)),
                    _ => {}
                }
            }
        }
        if let Some(entry) = &entry {
            if entry.effects.is_some() && globals_override.is_none() && models_override.is_none() {
                return self.eval_lending_call(entry, args, scopes, depth, ctx);
            }
        }
        let mut eval_args = ArgBuf::for_len(args.len());
        for arg in args {
            eval_args.push(self.eval_expr_inner(
                arg,
                scopes,
                globals_override,
                models_override,
                depth,
                ctx,
            )?);
        }
        let eval_args = eval_args.as_mut_slice();
        // A program's own function is called directly unless a built-in of the interpreter
        // has its name; every other name is a built-in, a library function or unknown.
        let Some(entry) = entry else {
            if let Some(res) = self.try_eval_builtin(name, eval_args, ctx)? {
                return Ok(res);
            }
            return self.eval_fn_depth(name, eval_args, depth + 1, ctx);
        };
        if entry.builtin_first {
            if let Some(res) = self.try_eval_builtin(name, eval_args, ctx)? {
                return Ok(res);
            }
        }
        self.run_fn(
            &entry.decl,
            entry.effects.as_deref(),
            eval_args,
            depth + 1,
            ctx,
        )
    }

    /// The model called `name`: of the running program, or of `models_override` when a
    /// program that is not installed yet is being initialized.
    fn find_model(
        &self,
        name: &str,
        models_override: Option<&[ModelDecl]>,
    ) -> Option<Arc<ModelDecl>> {
        match models_override {
            Some(models) => models
                .iter()
                .find(|m| m.name == name)
                .map(|m| Arc::new(m.clone())),
            None if self.model_table.is_empty() => None,
            None => self.model_table.get(name).cloned(),
        }
    }

    /// Calls a user function that changes values it is given (`effects.rs`): its place
    /// arguments are lent to it. Kept out of [`Self::eval_call_expr`] so every other call
    /// keeps its small native frame.
    #[inline(never)]
    fn eval_lending_call<'a>(
        &mut self,
        entry: &FnEntry,
        args: &'a [Expr],
        scopes: &mut Scopes<'a>,
        depth: usize,
        ctx: ExecCtx<'_>,
    ) -> Result<Value, LangError> {
        let name = entry.decl.name.as_str();
        let Some(effects) = entry.effects.as_deref() else {
            return Err(LangError::UnknownSymbol(name.to_string()));
        };
        // The caller's places lent to the function, by argument position.
        let mut places: Vec<(usize, &'a str, Vec<PlaceStep<'a>>)> = Vec::new();
        let mut eval_args = Vec::with_capacity(args.len());
        for (i, arg) in args.iter().enumerate() {
            let lent = effects.lent.get(i).copied().unwrap_or(false);
            if lent && crate::effects::place_root(arg).is_some() {
                // The index expressions of the place run once; its value is read as usual.
                let (root, steps) = self.resolve_place(arg, scopes, depth, ctx)?;
                let value = {
                    // Walked where it is stored: only the value at the end is copied.
                    let mut at = self
                        .var_ref(root, scopes, None)
                        .ok_or_else(|| LangError::UnknownSymbol(root.to_string()))?;
                    let mut done = 0;
                    while let Some(next) = steps.get(done).and_then(|step| stored_step(at, step)) {
                        at = next;
                        done += 1;
                    }
                    if done == steps.len() {
                        at.clone()
                    } else {
                        // A step that makes a value of its own (a character of a String, a
                        // field of every item of a list) or fails.
                        let mut value = read_step(at, &steps[done])?;
                        for step in &steps[done + 1..] {
                            value = read_step(&value, step)?;
                        }
                        value
                    }
                };
                eval_args.push(value);
                places.push((i, root, steps));
                continue;
            }
            eval_args.push(self.eval_expr_ctx(arg, scopes, depth, ctx)?);
        }
        if entry.builtin_first {
            if let Some(res) = self.try_eval_builtin(name, &eval_args, ctx)? {
                return Ok(res);
            }
        }

        // A place the function cannot reach in any other way is moved into the call, so the
        // function changes it without a copy. One it can also reach (a script-level name it
        // mentions, or a variable lent twice) keeps its value and gets the result afterwards.
        let mut lent: Vec<(usize, &'a str, Vec<PlaceStep<'a>>, Option<Value>)> =
            Vec::with_capacity(places.len());
        for k in 0..places.len() {
            let (i, root) = (places[k].0, places[k].1);
            let twice = places.iter().filter(|place| place.1 == root).count() > 1;
            let local = scopes.contains(root);
            let moved = !twice && (local || !effects.touches.contains(root));
            // The function gets what the place holds now, after every argument was evaluated.
            let held = self.mutate_place(root, &places[k].2, scopes, false, |slot| {
                Ok(if moved {
                    std::mem::replace(slot, Value::Unit)
                } else {
                    slot.clone()
                })
            });
            // A value that is not a place of its own (a character of a String) is only given.
            if let Ok(held) = held {
                let kept = (!moved).then(|| held.clone());
                eval_args[i] = held;
                lent.push((i, root, std::mem::take(&mut places[k].2), kept));
            }
        }
        let res = self.run_fn(&entry.decl, Some(effects), &mut eval_args, depth + 1, ctx);
        for (i, root, steps, kept) in lent {
            let back = std::mem::replace(&mut eval_args[i], Value::Unit);
            let Some(kept) = kept else {
                // Moved in: the place gets its value back whatever happened in the call.
                let stored = self.mutate_place(root, &steps, scopes, false, |slot| {
                    *slot = back;
                    Ok(())
                });
                if res.is_ok() {
                    stored?;
                }
                continue;
            };
            if res.is_err() || same_collection(&back, &kept) {
                continue;
            }
            // The function changed its copy. The place takes it unless the call also changed
            // the place itself, which would lose one of the two changes without a word.
            let now = self.mutate_place(root, &steps, scopes, false, |slot| Ok(slot.clone()));
            if !now.is_ok_and(|now| same_collection(&now, &kept)) {
                return Err(LangError::RuntimeError(format!(
                    "`{root}` was changed in two ways during the call of `{name}` (through a parameter and by its own name, or through two parameters); change it in one way only"
                )));
            }
            self.mutate_place(root, &steps, scopes, false, |slot| {
                *slot = back;
                Ok(())
            })?;
        }
        res
    }

    /// Builds a record of `model` from the fields given by name; the rest take their
    /// defaults.
    #[allow(clippy::too_many_arguments)]
    fn eval_model_init<'a>(
        &mut self,
        model: &ModelDecl,
        provided: &mut dyn Iterator<Item = (&str, &'a Expr)>,
        scopes: &mut Scopes<'a>,
        globals_override: Option<&BTreeMap<String, Value>>,
        models_override: Option<&[ModelDecl]>,
        depth: usize,
        ctx: ExecCtx<'_>,
    ) -> Result<Value, LangError> {
        let name = model.name.as_str();
        // By position of the declared field; a model has few fields, so the search is short.
        let mut provided_vals: Vec<Option<Value>> = Vec::new();
        provided_vals.resize_with(model.fields.len(), || None);
        for (fname, fexpr) in provided {
            let Some(pos) = model.fields.iter().position(|f| f.name == fname) else {
                return Err(LangError::RuntimeError(format!(
                    "Unknown field `{fname}` on model `{name}`"
                )));
            };
            if provided_vals[pos].is_some() {
                return Err(LangError::RuntimeError(format!(
                    "Duplicate field `{fname}` in `{name}` instantiation"
                )));
            }
            let val =
                self.eval_expr_inner(fexpr, scopes, globals_override, models_override, depth, ctx)?;
            provided_vals[pos] = Some(val);
        }

        let mut fields = BTreeMap::new();
        for (fdecl, given) in model.fields.iter().zip(provided_vals) {
            if let Some(v) = given {
                fields.insert(fdecl.name.clone(), v);
            } else if let Some(def_expr) = &fdecl.default {
                let mut empty_scopes = Scopes::new();
                // Defaults are pure: they never inherit the host's all-capabilities context.
                let default_ctx = ExecCtx {
                    caps: CapabilityMask::PURE,
                    fn_name: Some("<model default>"),
                    rebinds: None,
                };
                let v = self.eval_expr_inner(
                    def_expr,
                    &mut empty_scopes,
                    globals_override,
                    models_override,
                    depth,
                    default_ctx,
                )?;
                fields.insert(fdecl.name.clone(), v);
            } else {
                return Err(LangError::RuntimeError(format!(
                    "Missing required field `{}` for model `{name}`",
                    fdecl.name
                )));
            }
        }

        Ok(Value::Model {
            name: model.name.clone(),
            fields: Arc::new(fields),
        })
    }

    fn resolve_place<'a>(
        &mut self,
        expr: &'a Expr,
        scopes: &mut Scopes<'a>,
        depth: usize,
        ctx: ExecCtx<'_>,
    ) -> Result<(&'a str, Vec<PlaceStep<'a>>), LangError> {
        match expr {
            Expr::Var(name, _) => Ok((name.as_str(), Vec::new())),
            Expr::Index { target, index, .. } => {
                let (root, mut steps) = self.resolve_place(target, scopes, depth, ctx)?;
                let idx_val = self.eval_expr_ctx(index, scopes, depth, ctx)?;
                steps.push(PlaceStep::Index(idx_val));
                Ok((root, steps))
            }
            Expr::FieldAccess { target, field, .. } => {
                let (root, mut steps) = self.resolve_place(target, scopes, depth, ctx)?;
                steps.push(PlaceStep::Field(field));
                Ok((root, steps))
            }
            _ => Err(LangError::RuntimeError(
                "Target expression is not a mutable place".into(),
            )),
        }
    }

    fn mutate_place<F, R>(
        &mut self,
        root: &str,
        steps: &[PlaceStep<'_>],
        scopes: &mut Scopes<'_>,
        insert_last_map_key: bool,
        f: F,
    ) -> Result<R, LangError>
    where
        F: FnOnce(&mut Value) -> Result<R, LangError>,
    {
        let mut curr: &mut Value = {
            match scopes.get_mut(root) {
                Some(slot) => slot,
                None => match self.script.get_mut(root) {
                    Some(slot) => slot,
                    None => self
                        .vars
                        .get_mut(root)
                        .ok_or_else(|| LangError::UnknownSymbol(root.to_string()))?,
                },
            }
        };

        for (idx, step) in steps.iter().enumerate() {
            let is_last = idx + 1 == steps.len();
            match step {
                PlaceStep::Index(idx_val) => match curr {
                    Value::List(items) => {
                        let i = extract_list_index(idx_val)?;
                        let pos = stdlib::resolve_index(i, items.len(), "List")?;
                        // Copies the items only when another value still shares them.
                        curr = &mut Arc::make_mut(items)[pos];
                    }
                    Value::Map(map) => {
                        let key = extract_map_key_str(idx_val)?;
                        if is_last && insert_last_map_key {
                            let map = Arc::make_mut(map);
                            // An existing key keeps its allocation; only a new key is copied.
                            if !map.contains_key(key) {
                                map.insert(key.to_string(), Value::Unit);
                            }
                            curr = map.get_mut(key).expect("key was just ensured");
                        } else {
                            if !map.contains_key(key) {
                                return Err(LangError::RuntimeError(format!(
                                    "Key `{key}` not found in map"
                                )));
                            }
                            curr = Arc::make_mut(map)
                                .get_mut(key)
                                .expect("key was just checked");
                        }
                    }
                    Value::Secret(_) => {
                        return Err(LangError::SecretLeak(
                            "Cannot mutate inside a secret value".into(),
                        ))
                    }
                    other => {
                        return Err(LangError::RuntimeError(format!(
                            "Cannot index into {}",
                            crate::stdlib::type_name(other)
                        )))
                    }
                },
                PlaceStep::Field(field_name) => match curr {
                    Value::Model { name, fields } => {
                        if !fields.contains_key(*field_name) {
                            return Err(LangError::RuntimeError(format!(
                                "Model `{name}` has no field `{field_name}`"
                            )));
                        }
                        curr = Arc::make_mut(fields)
                            .get_mut(*field_name)
                            .expect("field was just checked");
                    }
                    Value::Secret(_) => {
                        return Err(LangError::SecretLeak(
                            "Cannot mutate field on a secret value".into(),
                        ))
                    }
                    other => {
                        return Err(LangError::RuntimeError(format!(
                            "Cannot access field `{field_name}` on {}",
                            crate::stdlib::type_name(other)
                        )))
                    }
                },
            }
        }

        f(curr)
    }

    /// Runs `name` when it is a function built into the interpreter or the library. The names
    /// handled here are those of [`is_interp_builtin`].
    fn try_eval_builtin(
        &mut self,
        name: &str,
        args: &[Value],
        ctx: ExecCtx<'_>,
    ) -> Result<Option<Value>, LangError> {
        let check_arity = |expected: usize| -> Result<(), LangError> {
            if args.len() != expected {
                Err(LangError::RuntimeError(format!(
                    "Function `{name}` expects {expected} argument(s), got {}",
                    args.len()
                )))
            } else {
                Ok(())
            }
        };

        match name {
            "abs" => {
                check_arity(1)?;
                Ok(Some(eval_abs(args[0].clone())?))
            }
            "min" | "max" if args.len() == 1 => {
                Ok(Some(stdlib::extreme_of(&args[0], name == "min")?))
            }
            "min" => {
                check_arity(2)?;
                Ok(Some(eval_min_max(&args[0], &args[1], true)?))
            }
            "max" => {
                check_arity(2)?;
                Ok(Some(eval_min_max(&args[0], &args[1], false)?))
            }
            "json_encode" => {
                check_arity(1)?;
                Ok(Some(Value::Str(json_encode_value(&args[0])?)))
            }
            "json_decode" => {
                check_arity(1)?;
                let src = extract_str_arg(&args[0], "json_decode")?;
                Ok(Some(json_decode_value(src)?))
            }
            "json_decode_exact" => {
                check_arity(1)?;
                let src = extract_str_arg(&args[0], "json_decode_exact")?;
                Ok(Some(crate::json_numbers::decode(src, true)?))
            }
            "tensor_t158_bench" => {
                check_arity(3)?;
                Ok(Some(eval_tensor_t158_bench(&args[0], &args[1], &args[2])?))
            }
            "table_insert" => {
                check_arity(2)?;
                let table_name = extract_str_arg(&args[0], "table_insert")?.to_string();
                let rows = self.tables.entry(table_name).or_default();
                rows.push(args[1].clone());
                Ok(Some(Value::Int(rows.len() as i64)))
            }
            "table_all" => {
                check_arity(1)?;
                let table_name = extract_str_arg(&args[0], "table_all")?;
                let rows = self.tables.get(table_name).cloned().unwrap_or_default();
                Ok(Some(Value::list(rows)))
            }
            "table_count" => {
                check_arity(1)?;
                let table_name = extract_str_arg(&args[0], "table_count")?;
                let count = self.tables.get(table_name).map(|v| v.len()).unwrap_or(0);
                Ok(Some(Value::Int(count as i64)))
            }
            "file_read" => {
                check_arity(1)?;
                enforce_fs_cap(ctx)?;
                let path = extract_str_arg(&args[0], "file_read")?;
                let content = std::fs::read_to_string(path).map_err(|e| {
                    LangError::RuntimeError(format!("file_read failed for `{path}`: {e}"))
                })?;
                Ok(Some(Value::Str(content)))
            }
            "file_write" => {
                check_arity(2)?;
                enforce_fs_cap(ctx)?;
                let path = extract_str_arg(&args[0], "file_write")?;
                let content = extract_str_arg(&args[1], "file_write")?;
                std::fs::write(path, content).map_err(|e| {
                    LangError::RuntimeError(format!("file_write failed for `{path}`: {e}"))
                })?;
                Ok(Some(Value::Bool(true)))
            }
            _ => stdlib::call_function_checked(name, args, self.secrets_seen),
        }
    }

    fn lookup_var(
        &self,
        name: &str,
        scopes: &Scopes<'_>,
        globals_override: Option<&BTreeMap<String, Value>>,
    ) -> Result<Value, LangError> {
        if let Some(val) = scopes.get(name) {
            return Ok(copy_of(val));
        }
        if globals_override.is_none() {
            if let Some(val) = self.script.get(name) {
                return Ok(copy_of(val));
            }
        }
        let globals = globals_override.unwrap_or(&self.vars);
        if let Some(val) = globals.get(name) {
            return Ok(val.clone());
        }
        Err(LangError::UnknownSymbol(name.to_string()))
    }

    /// The stored value of a variable, found in the same order as [`Self::lookup_var`].
    fn var_ref<'v>(
        &'v self,
        name: &str,
        scopes: &'v Scopes<'_>,
        globals_override: Option<&'v BTreeMap<String, Value>>,
    ) -> Option<&'v Value> {
        if let Some(val) = scopes.get(name) {
            return Some(val);
        }
        if globals_override.is_none() {
            if let Some(val) = self.script.get(name) {
                return Some(val);
            }
        }
        globals_override.unwrap_or(&self.vars).get(name)
    }

    /// The slot [`Self::assign_var`] would write to.
    fn var_mut<'v>(&'v mut self, name: &str, scopes: &'v mut Scopes<'_>) -> Option<&'v mut Value> {
        if let Some(slot) = scopes.get_mut(name) {
            return Some(slot);
        }
        if let Some(slot) = self.script.get_mut(name) {
            return Some(slot);
        }
        self.vars.get_mut(name)
    }

    /// `name += rhs`: a String or List grows in place; anything else is `name = name + rhs`.
    fn add_to_var(
        &mut self,
        name: &str,
        rhs: Value,
        scopes: &mut Scopes<'_>,
    ) -> Result<ControlFlow, LangError> {
        let slot = self
            .var_mut(name, scopes)
            .ok_or_else(|| LangError::UnknownSymbol(name.to_string()))?;
        if let Some(sum) = number_op(BinOp::Add, slot, &rhs) {
            *slot = sum;
        } else if !append_in_place(slot, &rhs) {
            *slot = eval_arith("+", slot.clone(), rhs)?;
        }
        Ok(ControlFlow::Continue(None))
    }

    fn assign_var(
        &mut self,
        name: &str,
        val: Value,
        scopes: &mut Scopes<'_>,
    ) -> Result<(), LangError> {
        if let Some(slot) = scopes.get_mut(name) {
            *slot = val;
            return Ok(());
        }
        if let Some(slot) = self.script.get_mut(name) {
            *slot = val;
            return Ok(());
        }
        if let Some(slot) = self.vars.get_mut(name) {
            *slot = val;
            return Ok(());
        }
        Err(LangError::UnknownSymbol(name.to_string()))
    }
}

#[cold]
#[inline(never)]
fn nesting_error() -> LangError {
    LangError::RuntimeError(format!(
        "Evaluation nesting too deep (limit is {MAX_EVAL_DEPTH})"
    ))
}

#[cold]
#[inline(never)]
#[cfg(not(target_arch = "wasm32"))]
fn stack_error() -> LangError {
    LangError::RuntimeError(
        "Evaluation nesting too deep for this thread's stack (run the program with the \
         `ahsare` command, or see `ahsare_lang::stack`)"
            .into(),
    )
}

/// The functions [`AhsareInterpreter::try_eval_builtin`] runs itself, before the library.
fn is_interp_builtin(name: &str) -> bool {
    matches!(
        name,
        "abs"
            | "min"
            | "max"
            | "json_encode"
            | "json_decode"
            | "json_decode_exact"
            | "tensor_t158_bench"
            | "table_insert"
            | "table_all"
            | "table_count"
            | "file_read"
            | "file_write"
    )
}

fn extract_range_bound(val: &Value) -> Result<i64, LangError> {
    match val {
        Value::Int(n) => Ok(*n),
        Value::Secret(_) => Err(LangError::SecretLeak(
            "Cannot use secret value as range bound".into(),
        )),
        other => Err(LangError::RuntimeError(format!(
            "Range bounds must be integers, found {}",
            crate::stdlib::type_name(other)
        ))),
    }
}

fn extract_list_index(val: &Value) -> Result<i64, LangError> {
    match val {
        Value::Int(n) => Ok(*n),
        Value::Secret(_) => Err(LangError::SecretLeak(
            "Cannot use secret value as list index".into(),
        )),
        other => Err(LangError::RuntimeError(format!(
            "List index must be an integer, found {}",
            crate::stdlib::type_name(other)
        ))),
    }
}

fn extract_map_key(val: Value) -> Result<String, LangError> {
    match val {
        Value::Str(s) => Ok(s),
        Value::Secret(_) => Err(LangError::SecretLeak(
            "Cannot use secret value as map key".into(),
        )),
        other => Err(LangError::RuntimeError(format!(
            "Map key must be a string, found {}",
            crate::stdlib::type_name(&other)
        ))),
    }
}

fn extract_map_key_ref(val: &Value) -> Result<String, LangError> {
    extract_map_key_str(val).map(str::to_string)
}

/// The key a value names, without copying it.
fn extract_map_key_str(val: &Value) -> Result<&str, LangError> {
    match val {
        Value::Str(s) => Ok(s.as_str()),
        Value::Secret(_) => Err(LangError::SecretLeak(
            "Cannot use secret value as map key".into(),
        )),
        other => Err(LangError::RuntimeError(format!(
            "Map key must be a string, found {}",
            crate::stdlib::type_name(other)
        ))),
    }
}

fn extract_str_arg<'a>(val: &'a Value, fn_name: &str) -> Result<&'a str, LangError> {
    match val {
        Value::Str(s) => Ok(s.as_str()),
        Value::Secret(_) => Err(LangError::SecretLeak(format!(
            "Cannot pass secret value to `{fn_name}`"
        ))),
        other => Err(LangError::RuntimeError(format!(
            "Expected string argument in `{fn_name}`, found {}",
            crate::stdlib::type_name(other)
        ))),
    }
}

fn enforce_fs_cap(ctx: ExecCtx<'_>) -> Result<(), LangError> {
    if !ctx.caps.contains(CapabilityMask::FS) {
        return Err(LangError::CapabilityViolation {
            fn_name: ctx.fn_name.unwrap_or("<host>").to_string(),
            missing: CapabilityMask::FS.to_string(),
        });
    }
    Ok(())
}

/// The value one step into `value`, as reading `value[index]` or `value.field` gives it.
fn read_step(value: &Value, step: &PlaceStep<'_>) -> Result<Value, LangError> {
    match step {
        PlaceStep::Index(index) => eval_index(value, index.clone()),
        PlaceStep::Field(field) => field_of(value, field),
    }
}

/// Where [`read_step`] would copy an element stored inside `value`: that element. `None`
/// for every other step, a failing one included.
fn stored_step<'v>(value: &'v Value, step: &PlaceStep<'_>) -> Option<&'v Value> {
    match (step, value) {
        (PlaceStep::Index(Value::Int(i)), Value::List(items)) => {
            let pos = stdlib::resolve_index(*i, items.len(), "List").ok()?;
            items.get(pos)
        }
        (PlaceStep::Index(Value::Str(key)), Value::Map(map)) => map.get(key),
        (PlaceStep::Field(field), Value::Model { fields, .. }) => fields.get(*field),
        (PlaceStep::Field(field), Value::Map(map)) => map.get(*field),
        _ => None,
    }
}

/// `slot = rhs`, or `slot op= rhs` when `op` is given.
fn store_in_slot(slot: &mut Value, op: Option<CompoundOp>, rhs: Value) -> Result<(), LangError> {
    let Some(cop) = op else {
        *slot = rhs;
        return Ok(());
    };
    if let Some(updated) = number_op(cop.bin_op(), slot, &rhs) {
        *slot = updated;
        return Ok(());
    }
    if cop == CompoundOp::AddAssign && append_in_place(slot, &rhs) {
        return Ok(());
    }
    *slot = eval_arith(cop.bin_op().as_str(), slot.clone(), rhs)?;
    Ok(())
}

/// `left += right` done inside `left` when both are Strings or both are Lists, with the result
/// `left + right` would give. `false` (and `left` untouched) for every other pair, and for a
/// list that would pass the length limit, which the caller's `+` then reports.
fn append_in_place(left: &mut Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Str(l), Value::Str(r)) => {
            l.push_str(r);
            true
        }
        (Value::List(l), Value::List(r))
            if l.len().saturating_add(r.len()) <= stdlib::MAX_BUILT_LEN =>
        {
            Arc::make_mut(l).extend(r.iter().cloned());
            true
        }
        _ => false,
    }
}

/// `true` when evaluating `expr` runs no function, method, model initializer, comprehension,
/// `print` or `secret`, so that it cannot change any variable.
fn is_call_free(expr: &Expr) -> bool {
    match expr {
        Expr::IntLit(..)
        | Expr::FloatLit(..)
        | Expr::BoolLit(..)
        | Expr::StrLit(..)
        | Expr::UnitLit(..)
        | Expr::QtyLit { .. }
        | Expr::Var(..) => true,
        Expr::StrInterp(parts, _) => parts.iter().all(|part| match part {
            InterpPart::Lit(_) => true,
            InterpPart::Expr(inner) => is_call_free(inner),
        }),
        Expr::Unary { expr, .. } => is_call_free(expr),
        Expr::Binary { left, right, .. } => is_call_free(left) && is_call_free(right),
        Expr::ListLit(items, _) => items.iter().all(is_call_free),
        Expr::MapLit(entries, _) => entries
            .iter()
            .all(|(k, v)| is_call_free(k) && is_call_free(v)),
        Expr::Cond {
            cond,
            then_expr,
            else_expr,
            ..
        } => is_call_free(cond) && is_call_free(then_expr) && is_call_free(else_expr),
        Expr::Range { start, end, .. } => is_call_free(start) && is_call_free(end),
        Expr::Index { target, index, .. } => is_call_free(target) && is_call_free(index),
        Expr::FieldAccess { target, .. } => is_call_free(target),
        Expr::Call { .. }
        | Expr::MethodCall { .. }
        | Expr::ModelInit { .. }
        | Expr::ListComp { .. }
        | Expr::Print { .. }
        | Expr::Secret { .. } => false,
    }
}

/// `true` when `a` and `b` are the very same list, map or record (not merely equal ones): a
/// collection someone else also holds is copied before it is changed, so a kept second
/// holder shows whether a change happened.
fn same_collection(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::List(x), Value::List(y)) => Arc::ptr_eq(x, y),
        (Value::Map(x), Value::Map(y)) => Arc::ptr_eq(x, y),
        (Value::Model { fields: x, .. }, Value::Model { fields: y, .. }) => Arc::ptr_eq(x, y),
        // Any other value cannot be changed in place.
        (a, b) => std::mem::discriminant(a) == std::mem::discriminant(b),
    }
}

/// Before the running function gives its lent parameter `name` a new value: keeps the value
/// the caller gets back, once (see `effects.rs`).
fn detach_lent<'a>(name: &'a str, scopes: &mut Scopes<'a>, ctx: ExecCtx<'_>) {
    let Some(rebinds) = ctx.rebinds else { return };
    if !rebinds.contains(name) || scopes.bound_above_first(name) {
        return;
    }
    scopes.detach(name);
}

fn eval_index(target: &Value, index: Value) -> Result<Value, LangError> {
    match target {
        Value::List(items) => {
            let i = extract_list_index(&index)?;
            let pos = stdlib::resolve_index(i, items.len(), "List")?;
            Ok(items[pos].clone())
        }
        Value::Str(s) => {
            let i = extract_list_index(&index)?;
            if s.is_ascii() {
                // One byte per character: no walk over the text.
                let pos = stdlib::resolve_index(i, s.len(), "String")?;
                return Ok(Value::Str(char::from(s.as_bytes()[pos]).to_string()));
            }
            let len = s.chars().count();
            let pos = stdlib::resolve_index(i, len, "String")?;
            Ok(Value::Str(
                s.chars().nth(pos).map(String::from).unwrap_or_default(),
            ))
        }
        Value::Map(map) => {
            let key = extract_map_key(index)?;
            map.get(&key)
                .cloned()
                .ok_or_else(|| LangError::RuntimeError(format!("Key `{key}` not found in map")))
        }
        Value::Secret(_) => Err(LangError::SecretLeak(
            "Cannot index into a secret value".into(),
        )),
        other => Err(LangError::RuntimeError(format!(
            "Cannot index into {}",
            crate::stdlib::type_name(other)
        ))),
    }
}

fn eval_method_call(target: Value, method: &str, args: Vec<Value>) -> Result<Value, LangError> {
    let check_arity = |expected: usize| -> Result<(), LangError> {
        if args.len() != expected {
            Err(LangError::RuntimeError(format!(
                "Method `.{method}()` expects {expected} argument(s), got {}",
                args.len()
            )))
        } else {
            Ok(())
        }
    };

    if let Some(result) = stdlib::call_method(&target, method, &args)? {
        return Ok(result);
    }
    match target {
        Value::Secret(_) => Err(LangError::SecretLeak(
            "Cannot call method on a secret value".into(),
        )),
        Value::List(items) => match method {
            "len" => {
                check_arity(0)?;
                Ok(Value::Int(items.len() as i64))
            }
            _ => Err(LangError::RuntimeError(format!(
                "List has no method `.{method}()`"
            ))),
        },
        Value::Map(map) => match method {
            "len" => {
                check_arity(0)?;
                Ok(Value::Int(map.len() as i64))
            }
            "keys" => {
                check_arity(0)?;
                Ok(Value::list(map.keys().cloned().map(Value::Str).collect()))
            }
            "contains" => {
                check_arity(1)?;
                let key = extract_map_key_ref(&args[0])?;
                Ok(Value::Bool(map.contains_key(&key)))
            }
            _ => Err(LangError::RuntimeError(format!(
                "Map has no method `.{method}()`"
            ))),
        },
        Value::Str(s) => match method {
            "len" => {
                check_arity(0)?;
                Ok(Value::Int(s.chars().count() as i64))
            }
            "upper" => {
                check_arity(0)?;
                Ok(Value::Str(crate::case_map::upper(&s)))
            }
            "lower" => {
                check_arity(0)?;
                Ok(Value::Str(crate::case_map::lower(&s)))
            }
            "trim" => {
                check_arity(0)?;
                Ok(Value::Str(s.trim().to_string()))
            }
            "split" => {
                check_arity(1)?;
                let sep = extract_str_arg(&args[0], "Str.split")?;
                let parts: Vec<Value> = if sep.is_empty() {
                    s.split_whitespace()
                        .map(|p| Value::Str(p.to_string()))
                        .collect()
                } else {
                    s.split(sep).map(|p| Value::Str(p.to_string())).collect()
                };
                Ok(Value::list(parts))
            }
            "contains" => {
                check_arity(1)?;
                let sub = extract_str_arg(&args[0], "Str.contains")?;
                Ok(Value::Bool(s.contains(sub)))
            }
            _ => Err(LangError::RuntimeError(format!(
                "String has no method `.{method}()`"
            ))),
        },
        other => Err(LangError::RuntimeError(format!(
            "Type {} has no method `.{method}()`",
            crate::stdlib::type_name(&other)
        ))),
    }
}

fn eval_abs(val: Value) -> Result<Value, LangError> {
    match val {
        Value::Secret(inner) => Ok(Value::Secret(Box::new(eval_abs(*inner)?))),
        Value::Int(n) => n
            .checked_abs()
            .map(Value::Int)
            .ok_or_else(|| LangError::RuntimeError("Integer overflow in `abs`".into())),
        Value::Float(f) => Ok(Value::Float(f.abs())),
        Value::Qty { raw, dim, label } => Ok(Value::Qty {
            raw: raw.abs(),
            dim,
            label,
        }),
        other => Err(LangError::RuntimeError(format!(
            "`abs` expects numeric or quantity value, found {}",
            crate::stdlib::type_name(&other)
        ))),
    }
}

fn eval_min_max(a: &Value, b: &Value, is_min: bool) -> Result<Value, LangError> {
    let cmp = eval_cmp("<", a.clone(), b.clone())?;
    let a_lt_b = cmp.as_bool()?;
    if (is_min && a_lt_b) || (!is_min && !a_lt_b) {
        Ok(a.clone())
    } else {
        Ok(b.clone())
    }
}

fn json_encode_value(val: &Value) -> Result<String, LangError> {
    if val.contains_secret() {
        return Err(LangError::SecretLeak(
            "Cannot encode secret value to JSON".into(),
        ));
    }
    let json_val = value_to_json(val)?;
    crate::json_numbers::to_text(&json_val)
        .map_err(|e| LangError::RuntimeError(format!("JSON encoding failed: {e}")))
}

fn value_to_json(val: &Value) -> Result<serde_json::Value, LangError> {
    match val {
        Value::Int(n) => Ok(serde_json::Value::Number(serde_json::Number::from(*n))),
        Value::Float(f) => {
            let num = serde_json::Number::from_f64(*f).ok_or_else(|| {
                LangError::RuntimeError("Cannot encode non-finite float to JSON".into())
            })?;
            Ok(serde_json::Value::Number(num))
        }
        Value::Bool(b) => Ok(serde_json::Value::Bool(*b)),
        Value::Str(s) => Ok(serde_json::Value::String(s.clone())),
        Value::Unit => Ok(serde_json::Value::Null),
        Value::Qty { raw, label, .. } => {
            let num = serde_json::Number::from_f64(*raw).ok_or_else(|| {
                LangError::RuntimeError("Cannot encode non-finite quantity to JSON".into())
            })?;
            let mut obj = serde_json::Map::new();
            obj.insert("value".to_string(), serde_json::Value::Number(num));
            obj.insert("unit".to_string(), serde_json::Value::String(label.clone()));
            Ok(serde_json::Value::Object(obj))
        }
        Value::List(items) => {
            let mut arr = Vec::with_capacity(items.len());
            for item in items.iter() {
                arr.push(value_to_json(item)?);
            }
            Ok(serde_json::Value::Array(arr))
        }
        Value::Map(map) => {
            let mut obj = serde_json::Map::new();
            for (k, v) in map.iter() {
                obj.insert(k.clone(), value_to_json(v)?);
            }
            Ok(serde_json::Value::Object(obj))
        }
        Value::Model { fields, .. } => {
            let mut obj = serde_json::Map::new();
            for (k, v) in fields.iter() {
                obj.insert(k.clone(), value_to_json(v)?);
            }
            Ok(serde_json::Value::Object(obj))
        }
        Value::Secret(_) => Err(LangError::SecretLeak(
            "Cannot encode secret value to JSON".into(),
        )),
    }
}

fn json_decode_value(src: &str) -> Result<Value, LangError> {
    crate::json_numbers::decode(src, false)
}

fn extract_pos_dim(val: &Value, name: &str) -> Result<usize, LangError> {
    match val {
        Value::Int(n) if *n > 0 => Ok(*n as usize),
        Value::Int(n) => Err(LangError::RuntimeError(format!(
            "`tensor_t158_bench` expected positive `{name}`, got {n}"
        ))),
        Value::Secret(_) => Err(LangError::SecretLeak(
            "Cannot pass secret value to `tensor_t158_bench`".into(),
        )),
        other => Err(LangError::RuntimeError(format!(
            "`tensor_t158_bench` expected integer `{name}`, found {}",
            crate::stdlib::type_name(other)
        ))),
    }
}

fn eval_tensor_t158_bench(
    batch_val: &Value,
    dim_val: &Value,
    hidden_val: &Value,
) -> Result<Value, LangError> {
    // The browser build has no clock to time the kernels with.
    if cfg!(all(target_arch = "wasm32", target_os = "unknown")) {
        return Err(LangError::RuntimeError(
            "`tensor_t158_bench` times kernels and needs a clock, which the browser build does not have".into(),
        ));
    }
    let batch = extract_pos_dim(batch_val, "batch")?;
    let dim = extract_pos_dim(dim_val, "dim")?;
    let hidden = extract_pos_dim(hidden_val, "hidden")?;

    let dense = DenseMatF32::deterministic_init(dim, hidden, 42);
    let bitmat = BitMat158::from_f32_absmean(&dense.data, dim, hidden)
        .map_err(|e| LangError::RuntimeError(format!("BitMat158 quantization failed: {e}")))?;
    let x = DenseMatF32::deterministic_init(batch, dim, 1337).data;

    let out_len = batch
        .checked_mul(hidden)
        .ok_or_else(|| LangError::RuntimeError("tensor_t158_bench output size overflow".into()))?;
    let mut dense_out = vec![0.0_f32; out_len];
    let mut tmac_out = vec![0.0_f32; out_len];

    const ITERS: usize = 20;

    let t_dense = Instant::now();
    for _ in 0..ITERS {
        dense
            .matmul(&x, batch, &mut dense_out)
            .map_err(|e| LangError::RuntimeError(format!("DenseMatF32::matmul failed: {e}")))?;
    }
    let dense_us = t_dense.elapsed().as_micros() as i64;

    let t_tmac = Instant::now();
    for _ in 0..ITERS {
        bitmat
            .matmul_tmac_simd(&x, batch, &mut tmac_out)
            .map_err(|e| {
                LangError::RuntimeError(format!("BitMat158::matmul_tmac_simd failed: {e}"))
            })?;
    }
    let tmac_us = t_tmac.elapsed().as_micros() as i64;

    let dense_bytes = dense.memory_bytes() as i64;
    let t158_bytes = bitmat.memory_bytes() as i64;
    let ram_ratio = (dense_bytes as f64) / (t158_bytes.max(1) as f64);

    let mut dot = 0.0_f64;
    let mut norm_a = 0.0_f64;
    let mut norm_b = 0.0_f64;
    for (&a, &b) in dense_out.iter().zip(tmac_out.iter()) {
        let af = a as f64;
        let bf = b as f64;
        dot += af * bf;
        norm_a += af * af;
        norm_b += bf * bf;
    }
    let denom = norm_a.sqrt() * norm_b.sqrt();
    let cosine_sim = if denom > 0.0 { dot / denom } else { 1.0 };

    let mut result = BTreeMap::new();
    result.insert("dense_bytes".to_string(), Value::Int(dense_bytes));
    result.insert("t158_bytes".to_string(), Value::Int(t158_bytes));
    result.insert("ram_ratio".to_string(), Value::Float(ram_ratio));
    result.insert("dense_us".to_string(), Value::Int(dense_us));
    result.insert("tmac_us".to_string(), Value::Int(tmac_us));
    result.insert("cosine_sim".to_string(), Value::Float(cosine_sim));
    result.insert(
        "simd_backend".to_string(),
        Value::Str(active_simd_backend().to_string()),
    );

    Ok(Value::map(result))
}

/// The pieces of a `[item for vars in iter if cond]` comprehension.
struct ListCompParts<'e> {
    item: &'e Expr,
    vars: &'e [String],
    iter: &'e Expr,
    cond: Option<&'e Expr>,
}

/// `true` for expressions `resolve_place` can turn into a mutable location.
/// `value.field`: a model field, a map key, or on a list the field of every element.
fn field_of(value: &Value, field: &str) -> Result<Value, LangError> {
    match value {
        Value::Model { name, fields } => fields.get(field).cloned().ok_or_else(|| {
            LangError::RuntimeError(format!("Model `{name}` has no field `{field}`"))
        }),
        Value::Map(map) => map
            .get(field)
            .cloned()
            .ok_or_else(|| LangError::RuntimeError(format!("Key `{field}` not found in map"))),
        Value::List(items) => items
            .iter()
            .map(|item| field_of(item, field))
            .collect::<Result<Vec<_>, _>>()
            .map(Value::list),
        Value::Secret(_) => Err(LangError::SecretLeak(
            "Cannot access field on a secret value".into(),
        )),
        other => Err(LangError::RuntimeError(format!(
            "Cannot access field `{field}` on {}",
            crate::stdlib::type_name(other)
        ))),
    }
}

fn is_place_expr(expr: &Expr) -> bool {
    match expr {
        Expr::Var(..) => true,
        Expr::Index { target, .. } | Expr::FieldAccess { target, .. } => is_place_expr(target),
        _ => false,
    }
}

/// Message a `try` / `dene` handler receives for `err`, or `None` when the error must not be
/// caught: security violations (secret leaks, missing capabilities) always stop the program.
fn catchable_message(err: &LangError) -> Option<String> {
    match err {
        LangError::RuntimeError(msg) | LangError::Raised(msg) => Some(msg.clone()),
        LangError::DimensionMismatch { .. } | LangError::UnknownSymbol(_) => Some(err.to_string()),
        LangError::SecretLeak(_)
        | LangError::CapabilityViolation { .. }
        | LangError::LexError { .. }
        | LangError::ParseError { .. } => None,
    }
}
