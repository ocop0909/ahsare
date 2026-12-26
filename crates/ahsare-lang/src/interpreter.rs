//! Live state-preserving interpreter, UI renderer, and route dispatcher for Ahsare.
//!
//! This file holds the interpreter's state, what a host can ask of it, and the functions
//! built into it. A checked program is first resolved (`resolve.rs`: every name becomes a
//! numbered place) and then run (`eval.rs`).

use crate::ast::*;
use crate::checker::check_program;
use crate::eval::{Act, Flow, STACK_SLOTS};
use crate::lexer::lex;
use crate::lower::{lower_to_binary_ast, program_semantic_hash};
use crate::parser::parse;
use crate::resolve::{Compiled, ExUnit, Names, Unit, UnitInfo, ViewCode};
use crate::stdlib;
use crate::tracer::TraceEvent;
use crate::ui::UiNode;
use crate::value::{copy_of, eval_arith, eval_cmp, number_op, Value};
use crate::LangError;
use ahsare_ast::{AstModule, CapabilityMask, NodeHash};
use ahsare_matrix::{active_simd_backend, BitMat158, DenseMatF32};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

// The shared execution profile (see `limits.rs`). The expression-nesting limit bounds native
// stack usage: the call-depth limit alone is not enough, because every active call may itself
// sit deep inside a nested expression.
use crate::limits::MAX_EVAL_DEPTH;

pub(crate) enum PlaceStep<'a> {
    Index(Value),
    Field(&'a str),
}

/// The argument values of one call. Up to [`ArgBuf::INLINE`] of them need no allocation.
pub(crate) struct ArgBuf {
    inline: [Value; ArgBuf::INLINE],
    len: usize,
    rest: Vec<Value>,
}

impl ArgBuf {
    const INLINE: usize = 3;

    pub(crate) fn for_len(len: usize) -> Self {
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
    pub(crate) fn push(&mut self, value: Value) {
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

    pub(crate) fn as_mut_slice(&mut self) -> &mut [Value] {
        if self.rest.is_empty() {
            &mut self.inline[..self.len]
        } else {
            &mut self.rest
        }
    }
}

/// Live state-preserving Ahsare interpreter supporting hot reload, interactive UI rendering,
/// route dispatch, and `.ahsr` binary AST lowering.
pub struct AhsareInterpreter {
    program: Program,
    /// The running program as the evaluator reads it (`resolve.rs`). Shared, so that an
    /// evaluation holds it while the interpreter's state changes.
    code: Arc<Compiled>,
    /// Every name the script or a declaration gives a value outside a function, by number.
    /// The numbers outlive a hot reload.
    pub(crate) names: Names,
    pub(crate) vars: BTreeMap<String, Value>,
    /// Names bound by the script's own statements outside any block, by their number in
    /// `names`. Functions read them (and update them in place) after their locals and before
    /// the declared globals.
    pub(crate) script: Vec<Option<Value>>,
    /// While the initial state of a view is collected: the state collected so far, which the
    /// view's expressions read in place of `script` and `vars`.
    pub(crate) ovr: Option<BTreeMap<String, Value>>,
    /// The value stack (`eval.rs`). All `Unit` between evaluations.
    stack: Vec<Value>,
    pub(crate) tables: BTreeMap<String, Vec<Value>>,
    pub(crate) logs: Vec<String>,
    pub(crate) ui_actions: Vec<Arc<Unit>>,
    pub(crate) trace_events: Option<Vec<TraceEvent>>,
    /// Lowest native stack address this evaluation may reach (see [`crate::stack`]). The
    /// browser build cannot measure its stack and never reads it.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub(crate) stack_floor: usize,
    /// `false` until this interpreter has evaluated a `secret` expression or been handed a
    /// secret by its host. Until then no value can hold a secret, so the library skips the
    /// search for one inside each argument (which visits every element of a collection).
    pub(crate) secrets_seen: bool,
    /// The calls the instruction lists are in the middle of (see [`crate::vm`]).
    pub(crate) vm_frames: Vec<crate::vm::VmFrame>,
    /// Where a body goes on after [`Self::vm_step`] ran one instruction of it.
    pub(crate) vm_step_at: usize,
    /// The error a method's fast case met (`vm_fast`), for the instruction (list and
    /// position) `vm.rs` runs next, so that the method is not worked out twice.
    pub(crate) meth_err: Option<(usize, usize, LangError)>,
    /// A loop asks for machine code (`vmjit.rs`) when its count of passes has all these
    /// bits set; `usize::MAX` never asks.
    pub(crate) jit_tick: usize,
    /// A list asks for machine code when its heat reaches this (`vmjit::hot`).
    pub(crate) jit_calls: usize,
    /// What a loop's tick adds to its list's heat (`vmjit::tick_heat`).
    pub(crate) jit_heat: usize,
    /// The method an operator of a class calls, found once for each operator function,
    /// class and running program (`vm::ocall_method`, docs/DESIGN_V188.md).
    pub(crate) ocall_cache: Vec<crate::vm::OCallHit>,
}

/// Makes room for a host's frame of `nslots` values at the start of the value stack.
fn host_frame(stack: &mut Vec<Value>, nslots: usize) {
    if stack.len() < nslots {
        stack.resize(nslots + STACK_SLOTS, Value::Unit);
    }
}

fn clear_frame(stack: &mut [Value], nslots: usize) {
    for slot in &mut stack[..nslots] {
        *slot = Value::Unit;
    }
}

impl AhsareInterpreter {
    /// The running program, for a thread that compiles its lists (`vmjit.rs`).
    #[cfg_attr(
        not(all(feature = "jit", not(target_arch = "wasm32"))),
        allow(dead_code)
    )]
    pub(crate) fn compiled(&self) -> &Arc<Compiled> {
        &self.code
    }

    /// The names an error on each source line shows (`fault.rs`).
    pub(crate) fn debug_table(&self) -> &Arc<[crate::fault::LineName]> {
        &self.code.debug
    }

    /// Lexes, parses, type/unit/secret checks, and initializes an [`AhsareInterpreter`].
    pub fn from_source(src: &str) -> Result<Self, LangError> {
        Self::from_source_internal(src, false).map_err(|(e, _)| e)
    }

    /// Like [`from_source`](Self::from_source), but a failing program also returns the lines it
    /// printed before the error (so a CLI can show them, as a native binary does).
    pub fn from_source_keeping_output(src: &str) -> Result<Self, (LangError, Vec<String>)> {
        Self::from_source_internal(src, false)
    }

    /// An interpreter for a program that is already parsed and checked.
    pub(crate) fn from_program(program: Program) -> Result<Self, LangError> {
        let mut interp = Self::empty(false);
        interp.start(program)?;
        Ok(interp)
    }

    /// Forgets the lines printed so far.
    pub(crate) fn clear_logs(&mut self) {
        self.logs.clear();
    }

    /// The program as it runs (after the parser's rewriting passes).
    pub(crate) fn program(&self) -> &Program {
        &self.program
    }

    pub(crate) fn from_source_traced(src: &str) -> Result<Self, LangError> {
        Self::from_source_internal(src, true).map_err(|(e, _)| e)
    }

    /// The program read, checked and made ready, with none of its statements run: what
    /// `ahsare check` looks at. It touches nothing outside the process.
    pub fn check_only(src: &str) -> Result<Self, LangError> {
        let program = Self::read(src)?;
        let mut interp = Self::empty(false);
        interp.install_program(program);
        Ok(interp)
    }

    fn from_source_internal(
        src: &str,
        enable_trace: bool,
    ) -> Result<Self, (LangError, Vec<String>)> {
        let program = Self::read(src).map_err(|e| (e, Vec::new()))?;
        let mut interp = Self::empty(enable_trace);
        match interp.start(program) {
            Ok(()) => Ok(interp),
            Err(e) => Err((e, std::mem::take(&mut interp.logs))),
        }
    }

    /// Parses and checks a program.
    fn read(src: &str) -> Result<Program, LangError> {
        crate::error::clear_fault();
        crate::pyrt::reset();
        // The loader that checked the file may have read it already (`parser::keep_read`).
        let kept = if crate::why::on() {
            None
        } else {
            crate::parser::take_read(src)
        };
        let mut program = match kept {
            Some(program) => program,
            None => {
                let tokens = lex(src)?;
                if crate::why::on() {
                    crate::lookahead::without(|| parse(&tokens))
                } else {
                    parse(&tokens)
                }?
            }
        };
        let mut checked = check_program(&program);
        if checked.is_err() && crate::lookahead::planned() {
            // The hidden calls of the read-ahead pass must never be why a program is
            // refused: it is taken again as it was written.
            let tokens = lex(src)?;
            program = crate::lookahead::without(|| parse(&tokens))?;
            checked = check_program(&program);
        }
        if let Err(e) = checked {
            crate::error::note_fault(crate::checker::last_checked_line());
            return Err(e);
        }
        if crate::why::on() {
            crate::why::mark(&mut program);
        }
        Ok(program)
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
                contracts: Vec::new(),
                examples: Vec::new(),
            },
            code: Arc::new(Compiled::empty()),
            names: Names::default(),
            vars: BTreeMap::new(),
            script: Vec::new(),
            ovr: None,
            stack: Vec::new(),
            tables: BTreeMap::new(),
            logs: Vec::new(),
            ui_actions: Vec::new(),
            trace_events: if enable_trace { Some(Vec::new()) } else { None },
            stack_floor: 0,
            secrets_seen: false,
            vm_frames: Vec::new(),
            vm_step_at: usize::MAX,
            meth_err: None,
            jit_tick: crate::vmjit::tick(),
            jit_calls: crate::vmjit::hot(),
            jit_heat: crate::vmjit::tick_heat(),
            ocall_cache: Vec::new(),
        }
    }

    /// Starts an evaluation asked for by the host: notes how far the native stack may grow
    /// and hands out the value stack, which the caller gives back when it is done.
    fn begin(&mut self) -> Vec<Value> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.stack_floor = crate::stack::floor();
        }
        let mut stack = std::mem::take(&mut self.stack);
        if stack.len() < STACK_SLOTS {
            stack.resize(STACK_SLOTS, Value::Unit);
        }
        stack
    }

    /// Evaluates an expression of the program itself (a global's initializer).
    fn host_expr(
        &mut self,
        unit: &ExUnit,
        code: &Compiled,
        stack: &mut Vec<Value>,
    ) -> Result<Value, LangError> {
        host_frame(stack, unit.nslots);
        let mut act = Act {
            slots: stack,
            top: unit.nslots,
            code,
            info: &code.host,
            depth: 0,
        };
        let res = self.eval(&unit.ex, &mut act, 0);
        clear_frame(stack, unit.nslots);
        res
    }

    /// Runs statements of the program itself: the script, a route, a button's action.
    fn host_stmts(
        &mut self,
        unit: &Unit,
        code: &Compiled,
        stack: &mut Vec<Value>,
    ) -> Result<Flow, LangError> {
        host_frame(stack, unit.nslots);
        let mut act = Act {
            slots: stack,
            top: unit.nslots,
            code,
            info: &code.host,
            depth: 0,
        };
        let res = match &unit.vm {
            Some(vc)
                if self.trace_events.is_none()
                    && vc.dmax < MAX_EVAL_DEPTH
                    && act.slots.len() >= vc.frame =>
            {
                self.vm_run(vc, &mut act, 0)
            }
            _ => self.exec_stmts(&unit.block.stmts, &mut act, 0),
        };
        clear_frame(stack, unit.nslots);
        res
    }

    /// Collects the initial state of `view` into `self.ovr`.
    fn host_init(
        &mut self,
        view: &ViewCode,
        code: &Compiled,
        stack: &mut Vec<Value>,
        use_live_vars: bool,
    ) -> Result<(), LangError> {
        host_frame(stack, view.init_slots);
        let mut act = Act {
            slots: stack,
            top: view.init_slots,
            code,
            info: &code.host,
            depth: 0,
        };
        let res = self.init_items(&view.init, &mut act, use_live_vars);
        clear_frame(stack, view.init_slots);
        res
    }

    /// Installs a checked program and runs its global initializers and top-level statements.
    fn start(&mut self, program: Program) -> Result<(), LangError> {
        // Functions and models are installed before any global initializer runs, so an
        // initializer may call a function declared anywhere in the file, and that function sees
        // every global initialized before it (in source order).
        self.install_program(program);
        let code = self.code.clone();
        let mut stack = self.begin();
        crate::run::began();
        let res = self.start_in(&code, &mut stack);
        self.stack = stack;
        res
    }

    fn start_in(&mut self, code: &Compiled, stack: &mut Vec<Value>) -> Result<(), LangError> {
        for g in &code.globals {
            let val = self.host_expr(&g.init, code, stack).inspect_err(|_| {
                crate::error::note_fault(g.line);
            })?;
            self.vars.insert(g.name.clone(), val);
        }
        self.ovr = Some(std::mem::take(&mut self.vars));
        let mut result = Ok(());
        for view in &code.views {
            result = self.host_init(view, code, stack, false);
            if result.is_err() {
                break;
            }
        }
        let init_vars = self.ovr.take().unwrap_or_default();
        result?;
        self.vars = init_vars;

        if !code.top.block.stmts.is_empty() {
            // No block of its own: what the script binds outside a block goes to `script`.
            let _ = self.host_stmts(&code.top, code, stack)?;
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
        let (old_program, old_code) = self.install_program(new_program);
        let old_vars = std::mem::take(&mut self.vars);
        let code = self.code.clone();
        let mut stack = self.begin();
        let res = self.init_reloaded_state(&code, &mut stack, &old_vars);
        self.stack = stack;

        match res {
            Ok(()) => {
                self.ui_actions.clear();
                Ok(())
            }
            Err(e) => {
                self.program = old_program;
                self.code = old_code;
                self.ocall_cache.clear();
                self.vars = old_vars;
                Err(e)
            }
        }
    }

    /// Makes `program` the running program and returns the one it replaces.
    fn install_program(&mut self, mut program: Program) -> (Program, Arc<Compiled>) {
        crate::par::parallelize(&mut program);
        let code = Arc::new(crate::resolve::resolve(&program, &mut self.names));
        // A program's place can be a later program's: what its operators found goes too.
        self.ocall_cache.clear();
        if self.script.len() < self.names.len() {
            self.script.resize(self.names.len(), None);
        }
        (
            std::mem::replace(&mut self.program, program),
            std::mem::replace(&mut self.code, code),
        )
    }

    /// Builds `self.vars` for a hot-reloaded program: live values are kept for globals that
    /// already existed, new globals are initialized in source order.
    fn init_reloaded_state(
        &mut self,
        code: &Compiled,
        stack: &mut Vec<Value>,
        old_vars: &BTreeMap<String, Value>,
    ) -> Result<(), LangError> {
        for g in &code.globals {
            let val = match old_vars.get(&g.name) {
                Some(live_val) => live_val.clone(),
                None => self.host_expr(&g.init, code, stack)?,
            };
            self.vars.insert(g.name.clone(), val);
        }
        // View state initialization reads live values from `self.vars`, so the previous values
        // stay visible there while the new state is collected.
        let next_vars = std::mem::replace(&mut self.vars, old_vars.clone());
        self.ovr = Some(next_vars);
        let mut result = Ok(());
        for view in &code.views {
            result = self.host_init(view, code, stack, true);
            if result.is_err() {
                break;
            }
        }
        self.vars = self.ovr.take().unwrap_or_default();
        result
    }

    /// Invokes a top-level Ahsare function by name with the supplied arguments.
    pub fn eval_fn(&mut self, name: &str, args: &[Value]) -> Result<Value, LangError> {
        if !self.secrets_seen && args.iter().any(Value::contains_secret) {
            self.secrets_seen = true;
        }
        let code = self.code.clone();
        let Some(&f) = code.fn_index.get(name) else {
            return Err(LangError::UnknownSymbol(name.to_string()));
        };
        let mut args = args.to_vec();
        let mut stack = self.begin();
        let mut act = Act {
            slots: &mut stack,
            top: 0,
            code: &code,
            info: &code.host,
            depth: 0,
        };
        let res = self.run_fn(&code.fns[f as usize], &mut args, 0, &mut act, 0);
        self.stack = stack;
        res
    }

    /// Evaluates all `view` / `ekran` declarations into a tree of [`UiNode`]s and records button actions.
    pub fn render_ui(&mut self) -> Result<Vec<UiNode>, LangError> {
        self.ui_actions.clear();
        let code = self.code.clone();
        let mut stack = self.begin();
        let mut out = Vec::new();
        let mut result = Ok(());
        for view in &code.views {
            host_frame(&mut stack, view.render_slots);
            let mut act = Act {
                slots: &mut stack,
                top: view.render_slots,
                code: &code,
                info: &code.host,
                depth: 0,
            };
            let rendered = self.render_items(&view.render, &mut act);
            clear_frame(&mut stack, view.render_slots);
            match rendered {
                Ok(mut nodes) => out.append(&mut nodes),
                Err(e) => {
                    result = Err(e);
                    break;
                }
            }
        }
        self.stack = stack;
        result.map(|()| out)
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
        let code = self.code.clone();
        let mut stack = self.begin();
        let res = self.host_stmts(&action, &code, &mut stack);
        self.stack = stack;
        res.map(|_| ())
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
        let code = self.code.clone();
        let route = code
            .routes
            .iter()
            .find(|r| r.method == method_upper && r.path == path)
            .ok_or_else(|| LangError::UnknownSymbol(format!("Route {method_upper} {path}")))?;

        let mut stack = self.begin();
        let res = self.host_stmts(&route.unit, &code, &mut stack);
        self.stack = stack;
        let val = match res? {
            Flow::Ret(v) | Flow::Val(v) => v,
            Flow::Go | Flow::Break | Flow::Next => Value::Unit,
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

    /// The program's functions, in the order they were written.
    pub(crate) fn functions(&self) -> &[crate::ast::FnDecl] {
        &self.program.functions
    }

    pub(crate) fn has_fn(&self, name: &str) -> bool {
        self.code.fn_index.contains_key(name)
    }

    pub(crate) fn first_fn_name(&self) -> Option<&str> {
        self.program
            .functions
            .first()
            .map(|f| f.name.as_str())
            .filter(|name| !crate::desugar::generated_fn(name))
    }

    pub(crate) fn has_top_stmts(&self) -> bool {
        !self.program.top_stmts.is_empty()
    }

    pub(crate) fn take_trace_events(&mut self) -> Vec<TraceEvent> {
        self.trace_events.take().unwrap_or_default()
    }

    /// Runs `name` when it is a function built into the interpreter or the library. The names
    /// handled here are those of [`crate::resolve::is_interp_builtin`].
    pub(crate) fn try_eval_builtin(
        &mut self,
        name: &str,
        args: &[Value],
        info: &UnitInfo,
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

        // `f"{n:02d}"`: a whole number in a width, before the long list of names below.
        if name == stdlib::FMT_FN {
            if let [Value::Int(n), Value::Str(spec)] = args {
                if let Some(text) = stdlib::whole_in_width(*n, spec.as_str()) {
                    return Ok(Some(Value::Str(text)));
                }
            }
        }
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
                Ok(Some(Value::Str(crate::Text::from(json_encode_value(
                    &args[0],
                )?))))
            }
            "json_decode" => {
                check_arity(1)?;
                if let Some(text) = crate::pybytes::as_text(&args[0]) {
                    return Ok(Some(json_decode_value(&text?)?));
                }
                let src = extract_str_arg(&args[0], "json_decode")?;
                Ok(Some(json_decode_value(src)?))
            }
            "json_decode_exact" => {
                check_arity(1)?;
                if let Some(text) = crate::pybytes::as_text(&args[0]) {
                    return Ok(Some(crate::json_numbers::decode(&text?, true)?));
                }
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
            "tool" => {
                if args.is_empty() || args.len() > 2 {
                    return Err(LangError::RuntimeError(format!(
                        "Function `tool` expects 1 or 2 argument(s), got {}",
                        args.len()
                    )));
                }
                enforce_cap(info, CapabilityMask::TOOLS)?;
                let tool_name = extract_str_arg(&args[0], "tool")?;
                let args_json = match args.get(1) {
                    None => "{}".to_string(),
                    Some(map @ Value::Map(_)) => json_encode_value(map)?,
                    Some(Value::Secret(_)) => {
                        return Err(LangError::SecretLeak(
                            "Cannot pass secret value to `tool`".into(),
                        ))
                    }
                    Some(other) => {
                        return Err(LangError::RuntimeError(format!(
                            "`tool` takes the tool's arguments as a map, `tool(\"{tool_name}\", {{\"key\": value}})`, found {}",
                            crate::stdlib::type_name(other)
                        )))
                    }
                };
                Ok(Some(crate::tools::call(tool_name, &args_json)?))
            }
            crate::lookahead::AHEAD_FN | crate::lookahead::AFTER_FN => {
                crate::lookahead::ahead(args);
                Ok(Some(Value::Unit))
            }
            "file_read" => {
                check_arity(1)?;
                enforce_fs_cap(info)?;
                let path = extract_str_arg(&args[0], "file_read")?;
                crate::tools::files_allowed("file_read", path)?;
                let read = || {
                    read_text(path)
                        .map(|t| Value::Str(crate::Text::from(t)))
                        .map_err(|e| {
                            LangError::RuntimeError(format!("file_read failed for `{path}`: {e}"))
                        })
                };
                #[cfg(not(target_arch = "wasm32"))]
                return crate::tape::around(crate::tape::Ask::Look, "file_read", &args[..1], read)
                    .map(Some);
                #[cfg(target_arch = "wasm32")]
                read().map(Some)
            }
            "file_write" => {
                check_arity(2)?;
                enforce_fs_cap(info)?;
                let path = extract_str_arg(&args[0], "file_write")?;
                crate::tools::files_allowed("file_write", path)?;
                let content = extract_str_arg(&args[1], "file_write")?;
                let failed = |e: std::io::Error| {
                    LangError::RuntimeError(format!("file_write failed for `{path}`: {e}"))
                };
                #[cfg(not(target_arch = "wasm32"))]
                crate::tape::around(crate::tape::Ask::Change, "file_write", &args[..2], || {
                    crate::disk::write(std::path::Path::new(path), content.as_bytes())
                        .map(|()| Value::Unit)
                        .map_err(failed)
                })?;
                #[cfg(target_arch = "wasm32")]
                std::fs::write(path, content).map_err(failed)?;
                Ok(Some(Value::Bool(true)))
            }
            // What a program written as Python reaches outside itself with (`pyrt.rs`).
            // The name is looked up once: its arity says whether it is one of them.
            n if n.starts_with("__py_") => match crate::pyrt::arity(n) {
                Some(want) => {
                    if crate::pyrt::needs_files(n) {
                        enforce_fs_cap(info)?;
                    }
                    crate::pyrt::call_with_arity(n, want, args, &mut self.logs).map(Some)
                }
                None => stdlib::call_function_checked(name, args, self.secrets_seen),
            },
            _ => stdlib::call_function_checked(name, args, self.secrets_seen),
        }
    }
}

#[cold]
#[inline(never)]
pub(crate) fn nesting_error() -> LangError {
    LangError::RuntimeError(format!(
        "Evaluation nesting too deep (limit is {MAX_EVAL_DEPTH})"
    ))
}

#[cold]
#[inline(never)]
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn stack_error() -> LangError {
    LangError::RuntimeError(
        "Evaluation nesting too deep for this thread's stack (run the program with the \
         `ahsare` command, or see `ahsare_lang::stack`)"
            .into(),
    )
}

pub(crate) fn extract_range_bound(val: &Value) -> Result<i64, LangError> {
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

pub(crate) fn extract_list_index(val: &Value) -> Result<i64, LangError> {
    match val {
        Value::Int(n) => Ok(*n),
        // `["no", "yes"][n > 1]` of Python.
        Value::Bool(b) if crate::dict::python_rules_running() => Ok(i64::from(*b)),
        Value::Secret(_) => Err(LangError::SecretLeak(
            "Cannot use secret value as list index".into(),
        )),
        other => Err(LangError::RuntimeError(format!(
            "List index must be an integer, found {}",
            crate::stdlib::type_name(other)
        ))),
    }
}

pub(crate) fn extract_map_key(val: Value) -> Result<String, LangError> {
    match val {
        Value::Str(s) if crate::map_keys::is_plain(&s) => Ok(String::from(s)),
        other => crate::map_keys::key_of(&other).map(|k| k.into_owned()),
    }
}

/// The key a value names, without copying a text key.
pub(crate) fn extract_map_key_str(val: &Value) -> Result<std::borrow::Cow<'_, str>, LangError> {
    crate::map_keys::key_of(val)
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

fn enforce_fs_cap(info: &UnitInfo) -> Result<(), LangError> {
    enforce_cap(info, CapabilityMask::FS)
}

fn enforce_cap(info: &UnitInfo, cap: CapabilityMask) -> Result<(), LangError> {
    if !info.caps.contains(cap) {
        return Err(LangError::CapabilityViolation {
            fn_name: info.fn_name.as_deref().unwrap_or("<host>").to_string(),
            missing: cap.to_string(),
        });
    }
    Ok(())
}

/// The value one step into `value`, as reading `value[index]` or `value.field` gives it.
pub(crate) fn read_step(value: &Value, step: &PlaceStep<'_>) -> Result<Value, LangError> {
    match step {
        PlaceStep::Index(index) => eval_index(value, index.clone()),
        PlaceStep::Field(field) => field_of(value, field),
    }
}

/// Where [`read_step`] would copy an element stored inside `value`: that element. `None`
/// for every other step, a failing one included.
pub(crate) fn stored_step<'v>(value: &'v Value, step: &PlaceStep<'_>) -> Option<&'v Value> {
    match (step, value) {
        // An item of a list of plain numbers is not a value stored on its own: it is
        // copied, as the other steps that make a value are.
        (PlaceStep::Index(Value::Int(i)), Value::List(items)) => match items.items() {
            crate::list::Items::Any(items) => {
                let pos = stdlib::resolve_index(*i, items.len(), "List").ok()?;
                items.get(pos)
            }
            _ => None,
        },
        (PlaceStep::Index(Value::Str(key)), Value::Map(map)) => map.get(key),
        (PlaceStep::Field(field), Value::Model(record)) => record.get(field),
        (PlaceStep::Field(field), Value::Map(map)) => map.get(field),
        _ => None,
    }
}

/// `slot = rhs`, or `slot op= rhs` when `op` is given.
pub(crate) fn store_in_slot(
    slot: &mut Value,
    op: Option<CompoundOp>,
    rhs: Value,
) -> Result<(), LangError> {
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
pub(crate) fn append_in_place(left: &mut Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Str(l), Value::Str(r)) => {
            l.push_str(r);
            true
        }
        // Python's `t += (3,)` makes a new tuple: another name of `t` keeps the old one.
        (Value::List(l), Value::List(r)) if l.is_tuple() || r.is_tuple() => false,
        // `a.extend([65])` of a `bytearray`: numbers that are bytes.
        (Value::List(l), Value::List(r))
            if l.shape() == crate::list::Shape::ByteArray
                && !r.shape().is_bytes()
                && r.iter().all(|v| matches!(v, Value::Int(0..=255))) =>
        {
            l.items_mut().extend_from(r.items());
            true
        }
        (Value::List(l), Value::List(r))
            if !l.alike(r) || l.shape() == crate::list::Shape::Bytes =>
        {
            false
        }
        (Value::List(l), Value::List(r))
            if l.len().saturating_add(r.len()) <= stdlib::MAX_BUILT_LEN =>
        {
            if l.same(r) {
                let own = r.items().clone();
                l.items_mut().extend_from(&own);
            } else {
                l.items_mut().extend_from(r.items());
            }
            true
        }
        _ => false,
    }
}

/// `true` when `a` and `b` are the very same list, map or record (not merely equal ones): a
/// collection someone else also holds is copied before it is changed, so a kept second
/// holder shows whether a change happened.
pub(crate) fn same_collection(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::List(x), Value::List(y)) => x.same(y),
        (Value::Map(x), Value::Map(y)) => Arc::ptr_eq(x, y),
        (Value::Model(x), Value::Model(y)) => x.same(y),
        // Any other value cannot be changed in place.
        (a, b) => std::mem::discriminant(a) == std::mem::discriminant(b),
    }
}

pub(crate) fn eval_index(target: &Value, index: Value) -> Result<Value, LangError> {
    match target {
        Value::List(items) => {
            let i = extract_list_index(&index)?;
            let pos = stdlib::resolve_index(i, items.len(), "List")?;
            Ok(items.get(pos).unwrap_or(Value::Unit))
        }
        Value::Str(s) => {
            let i = extract_list_index(&index)?;
            // The text knows whether it is ASCII and how many characters it has.
            let pos = stdlib::resolve_index(i, s.char_len(), "String")?;
            Ok(Value::Str(crate::Text::from(
                s.char_at(pos).unwrap_or_default(),
            )))
        }
        Value::Map(map) => {
            // A whole number key is searched for with no text made.
            if let Value::Int(n) = index {
                if let Some(v) = map.get_int(n) {
                    return Ok(v.clone());
                }
            }
            // `dist[(x, y)]`: a tuple of whole numbers is searched for with no text made.
            if let Value::List(t) = &index {
                if let (crate::list::Items::Int(ns), false) = (t.items(), t.shape().is_bytes()) {
                    let found = crate::map_keys::with_int_tuple_key(ns.iter().copied(), |k| {
                        map.find_formless(k).and_then(|at| map.value_at(at)).cloned()
                    });
                    if let Some(v) = found {
                        return Ok(v);
                    }
                }
            }
            let key = extract_map_key(index)?;
            match map.get(&key) {
                Some(v) => Ok(v.clone()),
                None if map.made().is_some() => match map.made() {
                    Some(Value::List(_) | Value::Map(_) | Value::Model(_)) => {
                        Err(LangError::RuntimeError(
                            "a key is read from a defaultdict that a call has just given, and \
                             is not there: give the dict a name first, then read `name[key]`"
                                .into(),
                        ))
                    }
                    made => Ok(made.unwrap_or(Value::Unit)),
                },
                // `m[1]`, `m["name"]` of a match of `re` is its group.
                None => crate::pyre::group_at(map, &crate::map_keys::value_of(&key))
                    .unwrap_or_else(|| {
                        Err(LangError::RuntimeError(format!(
                            "Key {} not found in map",
                            crate::map_keys::shown(&key)
                        )))
                    }),
            }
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

/// Where `needle` (not empty) first stands in `hay` at or after byte `from`: a plain scan,
/// which on short texts beats building the general searcher.
fn find_short(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    let (&first, rest) = needle.split_first()?;
    let last = hay.len().checked_sub(needle.len())?;
    (from..=last).find(|&at| hay[at] == first && &hay[at + 1..at + needle.len()] == rest)
}

/// `s.replace(from, to)` for a short `s`: every place `from` stands, left to right, without
/// overlaps, as `str::replace` does.
fn replace_short(s: &str, from: &str, to: &str) -> crate::Text {
    let hay = s.as_bytes();
    let mut out = crate::Text::with_capacity(s.len());
    let mut start = 0;
    while let Some(at) = find_short(hay, from.as_bytes(), start) {
        out.push_str(&s[start..at]);
        out.push_str(to);
        start = at + from.len();
    }
    out.push_str(&s[start..]);
    out
}

/// Python refuses to split at the empty text (Ahsare splits at white space there).
fn empty_separator(sep: &str) -> Result<(), LangError> {
    if sep.is_empty() && crate::dict::python_rules_running() {
        return Err(LangError::RuntimeError(
            "ValueError: empty separator".into(),
        ));
    }
    Ok(())
}

/// The pieces of `s` between the places `sep` stands; the empty separator splits at runs of
/// white space.
pub(crate) fn split_text(s: &str, sep: &str) -> Vec<Value> {
    let piece = |p: &str| Value::Str(crate::Text::from(p));
    if sep.is_empty() {
        if s.is_ascii() {
            return split_ascii_space(s);
        }
        return s.split_whitespace().map(piece).collect();
    }
    if s.len() <= 256 && sep.len() > 1 {
        let (hay, needle) = (s.as_bytes(), sep.as_bytes());
        let mut out = Vec::with_capacity(4);
        let mut start = 0;
        while let Some(at) = find_short(hay, needle, start) {
            out.push(piece(&s[start..at]));
            start = at + sep.len();
        }
        out.push(piece(&s[start..]));
        return out;
    }
    if let [byte] = sep.as_bytes() {
        // One ASCII byte: a plain scan of the bytes, which beats the general searcher on the
        // short texts programs mostly split. A UTF-8 byte below 0x80 is always a whole
        // character, so every piece is whole text.
        let bytes = s.as_bytes();
        let mut out = Vec::with_capacity(4);
        let mut start = 0;
        for (at, b) in bytes.iter().enumerate() {
            if b == byte {
                out.push(piece(&s[start..at]));
                start = at + 1;
            }
        }
        out.push(piece(&s[start..]));
        return out;
    }
    s.split(sep).map(piece).collect()
}

/// `split()` of ASCII text: the same pieces as `split_whitespace` (tab, line feed, vertical
/// tab, form feed, carriage return and space are its ASCII whitespace), found by a plain
/// scan of the bytes instead of decoding each character.
fn split_ascii_space(s: &str) -> Vec<Value> {
    let space = |b: u8| b == b' ' || b.wrapping_sub(b'\t') < 5;
    let bytes = s.as_bytes();
    let n = bytes.len();
    let mut out = Vec::with_capacity(n / 8 + 1);
    let mut at = 0;
    loop {
        while at < n && space(bytes[at]) {
            at += 1;
        }
        if at == n {
            return out;
        }
        let from = at;
        while at < n && !space(bytes[at]) {
            at += 1;
        }
        out.push(Value::Str(crate::Text::from(&s[from..at])));
    }
}

pub(crate) fn eval_method_call(
    target: &Value,
    method: &str,
    args: &[Value],
) -> Result<Value, LangError> {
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

    // The most frequent text and map methods, before the general table.
    match (target, method, args) {
        (Value::Str(s), "split", [Value::Str(sep)]) => {
            empty_separator(sep)?;
            return Ok(Value::list(split_text(s, sep)));
        }
        (Value::Map(map), "contains", [Value::Str(key)])
            if !key.starts_with(crate::map_keys::MARK) =>
        {
            return Ok(Value::Bool(map.contains_key(key)));
        }
        (Value::Str(s), "trim", []) => return Ok(Value::Str(crate::Text::from(s.trim()))),
        // ASCII text has no characters whose case maps to more than one character.
        (Value::Str(s), "upper" | "lower", []) if s.is_ascii_text() => {
            let mut out = s.clone();
            out.ascii_case(method == "upper");
            return Ok(Value::Str(out));
        }
        (Value::Str(s), "replace", [Value::Str(from), Value::Str(to)])
            if !from.is_empty() && s.len() <= 256 && to.len() <= 256 =>
        {
            return Ok(Value::Str(replace_short(s, from, to)));
        }
        _ => {}
    }
    if let Some(result) = stdlib::call_method(target, method, args)? {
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
                Ok(Value::list(
                    map.keys().map(|k| crate::map_keys::value_of(k)).collect(),
                ))
            }
            "contains" => {
                check_arity(1)?;
                let key = extract_map_key_str(&args[0])?;
                Ok(Value::Bool(map.contains_key(&key)))
            }
            _ => Err(LangError::RuntimeError(format!(
                "Map has no method `.{method}()`"
            ))),
        },
        Value::Str(s) => match method {
            "len" => {
                check_arity(0)?;
                Ok(Value::Int(s.char_len() as i64))
            }
            "upper" => {
                check_arity(0)?;
                Ok(Value::Str(crate::Text::from(crate::case_map::upper(s))))
            }
            "lower" => {
                check_arity(0)?;
                Ok(Value::Str(crate::Text::from(crate::case_map::lower(s))))
            }
            "trim" => {
                check_arity(0)?;
                Ok(Value::Str(crate::Text::from(s.trim())))
            }
            "split" => {
                check_arity(1)?;
                let sep = extract_str_arg(&args[0], "Str.split")?;
                empty_separator(sep)?;
                Ok(Value::list(split_text(s, sep)))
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
            crate::stdlib::type_name(other)
        ))),
    }
}

fn eval_abs(val: Value) -> Result<Value, LangError> {
    match val {
        Value::Secret(inner) => Ok(Value::Secret(Box::new(eval_abs(*inner)?))),
        Value::Int(n) if n == i64::MIN && crate::dict::python_rules_running() => {
            Ok(crate::bigint::Big::from_i64(n).abs().into_value())
        }
        Value::Big(b) => Ok(b.abs().into_value()),
        Value::Bool(b) if crate::dict::python_rules_running() => Ok(Value::Int(i64::from(b))),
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

pub(crate) fn json_encode_value(val: &Value) -> Result<String, LangError> {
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
        // Its exact digits, as Python's `json.dumps` writes them.
        Value::Big(b) => serde_json::from_str(&b.to_string())
            .map_err(|e| LangError::RuntimeError(format!("JSON encoding failed: {e}"))),
        Value::Float(f) => {
            let num = serde_json::Number::from_f64(*f).ok_or_else(|| {
                LangError::RuntimeError("Cannot encode non-finite float to JSON".into())
            })?;
            Ok(serde_json::Value::Number(num))
        }
        Value::Bool(b) => Ok(serde_json::Value::Bool(*b)),
        Value::Str(s) => Ok(serde_json::Value::String(String::from(s.clone()))),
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
                arr.push(value_to_json(&item)?);
            }
            Ok(serde_json::Value::Array(arr))
        }
        Value::Map(map) => {
            let mut obj = serde_json::Map::new();
            for (k, v) in map.iter() {
                let key = if crate::map_keys::is_plain(k) {
                    String::from(k.clone())
                } else {
                    crate::map_keys::value_of(k).to_string()
                };
                obj.insert(key, value_to_json(v)?);
            }
            Ok(serde_json::Value::Object(obj))
        }
        Value::Model(record) => {
            let mut obj = serde_json::Map::new();
            for (k, v) in record.fields() {
                obj.insert(k.to_string(), value_to_json(v)?);
            }
            Ok(serde_json::Value::Object(obj))
        }
        Value::Secret(_) => Err(LangError::SecretLeak(
            "Cannot encode secret value to JSON".into(),
        )),
    }
}

pub(crate) fn json_decode_value(src: &str) -> Result<Value, LangError> {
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
        Value::Str(crate::Text::from(active_simd_backend())),
    );

    Ok(Value::map(result))
}

/// `value.field`: a model field, a map key, or on a list the field of every element.
pub(crate) fn field_of(value: &Value, field: &str) -> Result<Value, LangError> {
    match value {
        Value::Model(record) => match record.get(field) {
            Some(val) => Ok(copy_of(val)),
            None => Err(no_field(record.name(), field)),
        },
        Value::Map(map) => map
            .get(field)
            .cloned()
            .ok_or_else(|| LangError::RuntimeError(format!("Key `{field}` not found in map"))),
        Value::List(items) => items
            .iter()
            .map(|item| field_of(&item, field))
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

#[cold]
#[inline(never)]
pub(crate) fn no_field(model: &str, field: &str) -> LangError {
    LangError::RuntimeError(format!("Model `{model}` has no field `{field}`"))
}

/// Message a `try` / `dene` handler receives for `err`, or `None` when the error must not be
/// caught: security violations (secret leaks, missing capabilities) always stop the program.
pub(crate) fn catchable_message(err: &LangError) -> Option<String> {
    match err {
        // A broken contract line is a fault in the program: no handler takes it.
        LangError::RuntimeError(msg) if crate::error::contract_message(msg) => None,
        // The host of a tool run stopped it (a limit, a change outside the approved plan):
        // the program does not go on past that.
        LangError::RuntimeError(msg) if msg.starts_with(crate::tools::STOPPED) => None,
        // `sys.exit(..)`: the program ends itself, whatever `try` it is in.
        LangError::RuntimeError(msg) if msg.starts_with(crate::pyrt::EXIT_PREFIX) => None,
        LangError::RuntimeError(msg) | LangError::Raised(msg) => Some(msg.clone()),
        LangError::DimensionMismatch { .. } | LangError::UnknownSymbol(_) => Some(err.to_string()),
        LangError::SecretLeak(_)
        | LangError::CapabilityViolation { .. }
        | LangError::LexError { .. }
        | LangError::ParseError { .. } => None,
    }
}

thread_local! {
    /// Set on a thread that works out items of a parallel comprehension: one inside it
    /// runs on that thread alone.
    static IN_PARALLEL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

thread_local! {
    /// Set on a thread that makes one of two calls side by side (docs/DESIGN_V172.md): two
    /// calls inside it may go side by side too, while comprehensions stay on it.
    static IN_FORK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The deepest call at which two calls of a recursive function go side by side.
const FORK_DEPTH: usize = 12;

/// Two calls that took less than this, in microseconds, at one place and depth are made one
/// after the other there from then on.
const FORK_SHORT_US: u128 = 300;

/// The places and depths of two calls seen to be short (see [`FORK_SHORT_US`]).
static FORK_SMALL: std::sync::Mutex<std::collections::BTreeSet<(u32, usize)>> =
    std::sync::Mutex::new(std::collections::BTreeSet::new());

/// Threads kept for two calls made side by side (docs/DESIGN_V172.md). A call is handed to
/// a thread only when [`take`] has found one idle and set it aside, so every call handed
/// over has a thread of its own, also when a thread hands over a call itself.
mod forks {
    use std::collections::VecDeque;
    use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Condvar, Mutex};

    struct Task {
        call: unsafe fn(usize),
        data: usize,
        done: Arc<(Mutex<Option<bool>>, Condvar)>,
    }

    /// # Safety
    /// `data` is the address of an `F` that lives until the call returns.
    unsafe fn call<F: Fn() + Sync>(data: usize) {
        // SAFETY: as the function's contract says.
        let f = unsafe { &*(data as *const F) };
        f();
    }

    static QUEUE: Mutex<VecDeque<Task>> = Mutex::new(VecDeque::new());
    static READY: Condvar = Condvar::new();
    static IDLE: AtomicUsize = AtomicUsize::new(0);
    static STARTED: Mutex<usize> = Mutex::new(0);

    fn start() -> bool {
        std::thread::Builder::new()
            .name("ahsare-fork".into())
            .stack_size(crate::stack::PROFILE_STACK_BYTES)
            .spawn(|| {
                crate::stack::declare_stack(crate::stack::PROFILE_STACK_BYTES);
                loop {
                    let task = {
                        let mut q = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
                        loop {
                            if let Some(t) = q.pop_front() {
                                break t;
                            }
                            q = READY.wait(q).unwrap_or_else(|e| e.into_inner());
                        }
                    };
                    // SAFETY: `run` keeps the function alive until this call ends.
                    let ok = catch_unwind(AssertUnwindSafe(|| unsafe { (task.call)(task.data) })).is_ok();
                    IDLE.fetch_add(1, Ordering::AcqRel);
                    let (m, c) = &*task.done;
                    *m.lock().unwrap_or_else(|e| e.into_inner()) = Some(ok);
                    c.notify_all();
                }
            })
            .is_ok()
    }

    /// Whether a thread may be idle now.
    pub(super) fn idle() -> bool {
        IDLE.load(Ordering::Relaxed) > 0 || {
            let started = STARTED.lock().map(|s| *s).unwrap_or(usize::MAX);
            started < super::par_threads().saturating_sub(1)
        }
    }

    /// Sets an idle thread aside for one call, starting threads up to the cores but one.
    pub(super) fn take() -> bool {
        {
            let mut started = STARTED.lock().unwrap_or_else(|e| e.into_inner());
            while *started < super::par_threads().saturating_sub(1) {
                if !start() {
                    break;
                }
                *started += 1;
                IDLE.fetch_add(1, Ordering::AcqRel);
            }
        }
        let mut n = IDLE.load(Ordering::Acquire);
        while n > 0 {
            match IDLE.compare_exchange_weak(n, n - 1, Ordering::AcqRel, Ordering::Acquire) {
                Ok(_) => return true,
                Err(now) => n = now,
            }
        }
        false
    }

    /// After [`take`] gave true: `f` on the thread set aside and `here` on this one; returns
    /// when both have returned, and a panic of `f` goes on here.
    pub(super) fn run<F: Fn() + Sync>(f: &F, here: impl FnOnce()) {
        let done = Arc::new((Mutex::new(None), Condvar::new()));
        QUEUE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push_back(Task {
                call: call::<F>,
                data: f as *const F as usize,
                done: done.clone(),
            });
        READY.notify_one();
        let mine = catch_unwind(AssertUnwindSafe(here));
        let (m, c) = &*done;
        let mut g = m.lock().unwrap_or_else(|e| e.into_inner());
        while g.is_none() {
            g = c.wait(g).unwrap_or_else(|e| e.into_inner());
        }
        let ok = g.unwrap_or(false);
        drop(g);
        if let Err(p) = mine {
            resume_unwind(p);
        }
        if !ok {
            resume_unwind(Box::new("a call made side by side panicked"));
        }
    }
}

/// Whether this thread works out items of a parallel comprehension.
#[cfg_attr(
    not(all(feature = "jit", not(target_arch = "wasm32"))),
    allow(dead_code)
)]
pub(crate) fn in_parallel() -> bool {
    IN_PARALLEL.with(std::cell::Cell::get)
}

/// How many threads a parallel comprehension may use: `AHSARE_THREADS`, else the cores.
fn par_threads() -> usize {
    if par_forced() {
        return 4;
    }
    static THREADS: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *THREADS.get_or_init(|| {
        std::env::var("AHSARE_THREADS")
            .ok()
            .and_then(|v| v.parse().ok())
            .filter(|n: &usize| *n >= 1)
            .unwrap_or_else(|| {
                std::thread::available_parallelism()
                    .map(|n| n.get())
                    .unwrap_or(1)
            })
            .min(64)
    })
}

/// `AHSARE_PAR_EAGER=1`: every comprehension that may run in parallel does, after its
/// first item, however little work it is (for tests of the parallel path).
/// Tests turn this on: every comprehension and loop taken goes to threads at once, on at
/// least four, whatever the machine has. Results must not change, so tests running side
/// by side may share it.
#[cfg(test)]
pub(crate) static PAR_FORCE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

#[cfg(test)]
fn par_forced() -> bool {
    PAR_FORCE.load(std::sync::atomic::Ordering::Relaxed)
}

#[cfg(not(test))]
fn par_forced() -> bool {
    false
}

fn par_eager() -> bool {
    if par_forced() {
        return true;
    }
    static EAGER: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *EAGER.get_or_init(|| std::env::var_os("AHSARE_PAR_EAGER").is_some_and(|v| v == "1"))
}

thread_local! {
    /// Set while this thread works out a loop's calls ahead.
    static PRE_ACTIVE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Set while a checked part is worked out ahead (docs/DESIGN_V129.md): calls cheaper
    /// than [`CHECKED_MIN_NS`] each give no part, since the loop's check on every pass would
    /// cost more than the threads save.
    static PRE_CHECKED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The slots `par_map` runs its items in on the calling thread, kept between calls: a
    /// small loop inside a long one asks for work ahead on every pass of the long one, and
    /// a fresh stack of `STACK_SLOTS` values each time cost more than the loop itself.
    /// Every call leaves its slots empty (`run_in` clears its frame), so the stack comes
    /// back as it went.
    static PAR_STACK: std::cell::RefCell<Vec<Value>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The fewest elements `__par_pre` works out ahead at once.
const PRE_MIN_PART: usize = 8;

/// The least time of one call, in nanoseconds, for a checked part (see `PRE_CHECKED`).
const CHECKED_MIN_NS: u128 = 2_000;

/// The thread's `PAR_STACK`, given back when dropped.
struct ParStack(Vec<Value>);

impl ParStack {
    fn take() -> Self {
        let mut s = PAR_STACK.with(|p| std::mem::take(&mut *p.borrow_mut()));
        if s.len() < STACK_SLOTS {
            s = vec![Value::Unit; STACK_SLOTS];
        }
        ParStack(s)
    }
}

impl Drop for ParStack {
    fn drop(&mut self) {
        let s = std::mem::take(&mut self.0);
        PAR_STACK.with(|p| *p.borrow_mut() = s);
    }
}

/// One item of a parallel comprehension: `None` when its condition leaves it out.
type ParItem = Result<Option<Value>, LangError>;

/// What one thread worked out of one block of a parallel comprehension: its items, plain
/// numbers kept plain, and the element that failed with its error, if one did (the block
/// stops there).
struct ParBlock {
    items: crate::list::Builder,
    failed: Option<(usize, LangError)>,
}

impl AhsareInterpreter {
    /// An interpreter for another thread: the same program and the same values of the
    /// script's names, nothing printed yet.
    fn par_worker(&self) -> AhsareInterpreter {
        let mut w = Self::empty(false);
        w.code = self.code.clone();
        w.vars = self.vars.clone();
        w.names = self.names.clone();
        w.ovr = self.ovr.clone();
        w.script = self.script.clone();
        w.secrets_seen = self.secrets_seen;
        w.jit_tick = self.jit_tick;
        w.jit_calls = self.jit_calls;
        w.jit_heat = self.jit_heat;
        w
    }

    /// Calls function `f` of the program with `args` from a call `depth` deep (calls, then
    /// expressions nested), on the
    /// value stack `stack`.
    fn par_call(
        &mut self,
        code: &Compiled,
        f: u32,
        args: &mut [Value],
        depth: (usize, usize),
        stack: &mut Vec<Value>,
    ) -> Result<Value, LangError> {
        let mut act = Act {
            slots: stack,
            top: 0,
            code,
            info: &code.host,
            depth: depth.0,
        };
        // The generated function stands for an expression of the caller's own body: it
        // takes no place of its own in the count of calls, so a recursion goes as deep as
        // it does without threads.
        self.run_fn(&code.fns[f as usize], args, depth.0, &mut act, depth.1)
    }

    /// One element: its condition, then its item.
    #[allow(clippy::too_many_arguments)]
    fn par_one(
        &mut self,
        code: &Compiled,
        (item, cond): (u32, Option<u32>),
        x: &Value,
        caps: &[Value],
        depth: (usize, usize),
        stack: &mut Vec<Value>,
    ) -> ParItem {
        let mut args = ArgBuf::for_len(caps.len() + 1);
        let fill = |args: &mut ArgBuf| {
            args.push(x.clone());
            for c in caps {
                args.push(c.clone());
            }
        };
        if let Some(c) = cond {
            fill(&mut args);
            if !self
                .par_call(code, c, args.as_mut_slice(), depth, stack)?
                .as_bool()?
            {
                return Ok(None);
            }
            args = ArgBuf::for_len(caps.len() + 1);
        }
        fill(&mut args);
        self.par_call(code, item, args.as_mut_slice(), depth, stack)
            .map(Some)
    }

    /// `__par_map(items, item, cond, captured)` (`par.rs`, docs/DESIGN_V38.md): the list
    /// the comprehension gives, its items worked out on several threads when they are many
    /// and slow enough, and put in their order.
    /// `__par_pre`: the calls a `for` loop makes for the elements from `from` on, worked
    /// out on every core, up to the first that fails. An empty list when threads would not
    /// pay or when the loop's body may change what the calls read.
    pub(crate) fn par_pre(
        &mut self,
        args: &[Value],
        depth: (usize, usize),
    ) -> Result<Value, LangError> {
        // The seventh argument: 0, or 1 for the values with the elements they were worked out
        // from (`[values, elements]`, for `__par_ok`), or 2 for that over the second of each
        // pair the loop walks (docs/DESIGN_V129.md), 3 over the pairs whole
        // (docs/DESIGN_V133.md), 4 over the values of a map walked by its keys
        // (docs/DESIGN_V143.md).
        let (items, item, cond, caps, plain, from, mode) = match args {
            [items, item, cond, caps, plain, from] => (items, item, cond, caps, plain, from, 0),
            [items, item, cond, caps, plain, from, mode] => {
                let mode = match mode {
                    Value::Int(m) => *m,
                    Value::Bool(true) => 1,
                    _ => 0,
                };
                (items, item, cond, caps, plain, from, mode)
            }
            _ => {
                return Err(LangError::RuntimeError(
                    "`__par_pre` takes 6 or 7 arguments".into(),
                ))
            }
        };
        let empty = || Value::List(crate::List::new(Vec::new()));
        let none = || {
            Ok(if mode != 0 {
                Value::List(crate::List::new(vec![empty(), empty()]))
            } else {
                empty()
            })
        };
        // A traced run records every step on this thread, in order; a run that keeps the
        // errors a `try` took (`--caught`) keeps them on this thread too.
        let threads = if IN_PARALLEL.with(std::cell::Cell::get)
            || self.trace_events.is_some()
            || crate::fault::caught_reported()
        {
            1
        } else {
            par_threads()
        };
        let Value::Int(from) = from else {
            return none();
        };
        let Ok(from) = usize::try_from(*from) else {
            return none();
        };
        // A map walked by its keys (mode 4, docs/DESIGN_V143.md): the part is the values at
        // those places in the map's order. A value is taken only while the loop's value is
        // the one it was worked out from, so a map the body changes stays right.
        let n = match (items, mode) {
            (Value::List(list), m) if m != 4 => list.len(),
            (Value::Map(map), 4) => map.len(),
            _ => return none(),
        };
        // Work ahead inside work ahead (a recursive function whose loop calls itself) is
        // left to the body: a failing call deep down would otherwise be made again at every
        // level, twice as often at each.
        if threads < 2 || from >= n || PRE_ACTIVE.with(std::cell::Cell::get) {
            return none();
        }
        let w = from.max(threads * 32).min(1 << 15).min(n - from);
        // A part of a few elements gives threads nothing to share, and a list that grows
        // just ahead of the loop would ask again every few passes: no part, and with an
        // empty answer the loop stops asking.
        if w < PRE_MIN_PART {
            return none();
        }
        let mut window: Vec<Value> = match items {
            Value::List(list) => (from..from + w).filter_map(|i| list.get(i)).collect(),
            Value::Map(map) => map.values().skip(from).take(w).cloned().collect(),
            _ => return none(),
        };
        if mode == 2 {
            let mut seconds = Vec::with_capacity(window.len());
            for p in &window {
                match p {
                    Value::List(pair) if pair.len() == 2 => seconds.extend(pair.get(1)),
                    _ => return none(),
                }
            }
            window = seconds;
        }
        // Pairs whole (docs/DESIGN_V133.md): each a pair of plain values, copied, so a pair
        // the body changes in place later still shows what its value was worked out from.
        let flat = |v: &Value| {
            matches!(
                v,
                Value::Int(_) | Value::Float(_) | Value::Bool(_) | Value::Str(_) | Value::Unit
            )
        };
        if mode == 3 {
            let mut pairs = Vec::with_capacity(window.len());
            for p in &window {
                match p {
                    Value::List(pair) if pair.len() == 2 && pair.iter().all(|v| flat(&v)) => {
                        pairs.push(Value::List(crate::List::new(pair.to_vec())))
                    }
                    _ => return none(),
                }
            }
            window = pairs;
        }
        let checked = mode != 0;
        // Plain values only, but for the first `n` captured values when `plain` is a number:
        // lists the front end made for the loop alone (`zip`'s), which nothing changes
        // (docs/DESIGN_V151.md).
        let plain_from = match plain {
            Value::Bool(true) => Some(0),
            Value::Int(n) => usize::try_from(*n).ok(),
            _ => None,
        };
        if let Some(skip) = plain_from {
            let caps_flat = match caps {
                Value::List(l) => l.iter().skip(skip).all(|v| flat(&v)),
                _ => true,
            };
            if !caps_flat || (mode != 3 && !window.iter().all(flat)) {
                return none();
            }
        }
        // Mode 5: each element with its place, for a call that reads the place too
        // (docs/DESIGN_V166.md); the elements alone are what the part is checked against.
        let called = if mode == 5 {
            window
                .iter()
                .enumerate()
                .map(|(j, v)| {
                    let at = i64::try_from(from + j).unwrap_or(i64::MAX);
                    Value::List(crate::List::new(vec![Value::Int(at), v.clone()]))
                })
                .collect()
        } else {
            window.clone()
        };
        let args = [
            Value::List(crate::List::new(called)),
            item.clone(),
            cond.clone(),
            caps.clone(),
        ];
        PRE_ACTIVE.with(|p| p.set(true));
        PRE_CHECKED.with(|p| p.set(checked));
        let r = self.par_map(&args, depth, true);
        PRE_CHECKED.with(|p| p.set(false));
        PRE_ACTIVE.with(|p| p.set(false));
        // Checked: the values and the elements they were worked out from, for `__par_ok`.
        match r {
            Ok(Value::List(values)) if checked => {
                // As many elements as values: the part stops at the first call that failed.
                let mut window = window;
                window.truncate(values.len());
                Ok(Value::List(crate::List::new(vec![
                    Value::List(values),
                    Value::List(crate::List::new(window)),
                ])))
            }
            Err(e) => Err(e),
            Ok(_) if checked => none(),
            r => r,
        }
    }

    /// `__par_fork_try()`: whether two calls of a recursive function at this depth may be
    /// made side by side: near the top of the recursion, threads allowed and one idle
    /// (docs/DESIGN_V172.md). Cheap, so the calls deeper down stay as written.
    pub(crate) fn par_fork_try(&self, depth: (usize, usize)) -> Value {
        Value::Bool(
            depth.0 <= FORK_DEPTH
                && self.trace_events.is_none()
                && !crate::fault::caught_reported()
                && (!IN_PARALLEL.with(std::cell::Cell::get) || IN_FORK.with(std::cell::Cell::get))
                && par_threads() > 1
                && forks::idle(),
        )
    }

    /// `__par_fork(name, captured)` (see [`crate::par::PAR_FORK`]): `[name(0, ..), name(1,
    /// ..)]`, the first on an idle thread and the second here when the two calls at this
    /// place and depth have not been seen to be short, else one after the other. An error
    /// is the first in order, worked out again here so that its report is one thread's.
    pub(crate) fn par_fork(
        &mut self,
        args: &[Value],
        depth: (usize, usize),
    ) -> Result<Value, LangError> {
        let (Some(Value::Str(name)), Some(caps)) = (args.first(), args.get(1)) else {
            return Err(LangError::RuntimeError("`__par_fork` takes 2 arguments".into()));
        };
        let code = self.code.clone();
        let Some(item) = code.fn_index.get(&**name).copied() else {
            return Err(LangError::RuntimeError(format!("unknown function {name}")));
        };
        let caps: Vec<Value> = match caps {
            Value::List(l) => l.iter().collect(),
            _ => Vec::new(),
        };
        let key = (item, depth.0);
        static EAGER: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let eager = *EAGER.get_or_init(|| std::env::var_os("AHSARE_PAR_EAGER").is_some());
        let small = !par_forced()
            && !eager
            && FORK_SMALL
                .lock()
                .map(|s| s.contains(&key))
                .unwrap_or(true);
        let started = Instant::now();
        let mut kept = ParStack::take();
        let stack = &mut kept.0;
        let one = |interp: &mut Self, side: i64, stack: &mut Vec<Value>| {
            interp.par_one(&code, (item, None), &Value::Int(side), &caps, depth, stack)
        };
        let (first, second) = if !small && forks::take() {
            let python = crate::dict::python_rules_running();
            let classes = crate::value::kinds();
            let worker = std::sync::Mutex::new(Some(self.par_worker()));
            let own_caps: Vec<Value> = caps.iter().map(copy_of).collect();
            let out: std::sync::Mutex<Option<(ParItem, usize)>> = std::sync::Mutex::new(None);
            let job = || {
                let Some(mut w) = worker.lock().ok().and_then(|mut g| g.take()) else {
                    return;
                };
                crate::dict::set_insertion_order(python);
                crate::value::set_kinds(classes.clone());
                IN_PARALLEL.with(|c| c.set(true));
                IN_FORK.with(|c| c.set(true));
                #[cfg(not(target_arch = "wasm32"))]
                {
                    w.stack_floor = crate::stack::floor();
                }
                let before = par_made();
                let mut s = ParStack::take();
                let r = w.par_one(&code, (item, None), &Value::Int(0), &own_caps, depth, &mut s.0);
                drop(s);
                IN_FORK.with(|c| c.set(false));
                IN_PARALLEL.with(|c| c.set(false));
                if let Ok(mut o) = out.lock() {
                    *o = Some((r, par_made() - before));
                }
            };
            let mut second = None;
            forks::run(&job, || second = Some(one(self, 1, stack)));
            let first = match out.into_inner().ok().flatten() {
                Some((r, made)) => {
                    par_made_add(made);
                    r
                }
                None => one(self, 0, stack),
            };
            (first, second.unwrap_or_else(|| one(self, 1, stack)))
        } else {
            let first = one(self, 0, stack);
            let second = if first.is_ok() { one(self, 1, stack) } else { Ok(None) };
            (first, second)
        };
        if started.elapsed().as_micros() < FORK_SHORT_US {
            if let Ok(mut s) = FORK_SMALL.lock() {
                s.insert(key);
            }
        }
        // A call that failed: the statement runs as written, for its own error.
        match (first, second) {
            (Ok(a), Ok(b)) => Ok(Value::List(crate::List::new(vec![
                Value::Bool(true),
                a.unwrap_or(Value::Unit),
                b.unwrap_or(Value::Unit),
            ]))),
            _ => Ok(Value::List(crate::List::new(vec![Value::Bool(false)]))),
        }
    }

    pub(crate) fn par_map(
        &mut self,
        args: &[Value],
        depth: (usize, usize),
        partial: bool,
    ) -> Result<Value, LangError> {
        let [items, item, cond, caps] = args else {
            return Err(LangError::RuntimeError(
                "`__par_map` takes 4 arguments".into(),
            ));
        };
        // The elements stay in their list: a range of millions is millions of plain numbers,
        // five times the memory as whole values.
        let items = match items {
            Value::List(list) => list.clone(),
            other => crate::List::new(stdlib::iteration_items(other.clone())?),
        };
        let code = self.code.clone();
        let find = |v: &Value| match v {
            Value::Str(s) if !s.is_empty() => code.fn_index.get(&**s).copied(),
            _ => None,
        };
        let Some(item) = find(item) else {
            return Err(LangError::RuntimeError(
                "`__par_map`: no item function".into(),
            ));
        };
        let cond = find(cond);
        let caps: Vec<Value> = match caps {
            Value::List(l) => l.to_vec(),
            _ => Vec::new(),
        };
        let n = items.len();
        let mut out = crate::list::Builder::new(n);
        let mut kept = ParStack::take();
        let stack = &mut kept.0;
        // A traced run records every step on this thread, in order; a run that keeps the
        // errors a `try` took (`--caught`) keeps them on this thread too.
        let threads = if IN_PARALLEL.with(std::cell::Cell::get)
            || self.trace_events.is_some()
            || crate::fault::caught_reported()
        {
            1
        } else {
            par_threads()
        };
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.stack_floor = crate::stack::floor();
        }
        let started = std::time::Instant::now();
        let mut i = 0;
        while i < n {
            let x = items.get(i).unwrap_or(Value::Unit);
            match self.par_one(&code, (item, cond), &x, &caps, depth, stack) {
                Ok(Some(v)) => out.push(v),
                // Worked out ahead of a loop, a pass whose condition does not hold keeps its
                // place: the loop makes no call there.
                Ok(None) if partial => out.push(Value::Unit),
                Ok(None) => {}
                // Worked out ahead of a loop: the loop makes this call itself.
                Err(_) if partial => {
                    par_forget();
                    break;
                }
                Err(e) => return Err(e),
            }
            i += 1;
            if threads > 1 && i < n {
                let spent = started.elapsed();
                // Threads pay for themselves when what is left takes some milliseconds.
                if par_eager() {
                    self.par_rest(
                        &code,
                        (item, cond),
                        (&items, i),
                        &caps,
                        (depth, partial),
                        threads,
                        &mut out,
                        stack,
                    )?;
                    break;
                }
                if spent.as_micros() >= 50 {
                    if partial
                        && spent.as_nanos() / (i as u128) < CHECKED_MIN_NS
                        && PRE_CHECKED.with(std::cell::Cell::get)
                    {
                        return Ok(Value::List(crate::List::new(Vec::new())));
                    }
                    let rest = spent.as_secs_f64() / i as f64 * (n - i) as f64;
                    if rest >= 0.0005 {
                        self.par_rest(
                            &code,
                            (item, cond),
                            (&items, i),
                            &caps,
                            (depth, partial),
                            threads,
                            &mut out,
                            stack,
                        )?;
                        break;
                    }
                    if rest < 0.0005 {
                        // Little is left: the rest runs here without looking at the clock.
                        for at in i..n {
                            let x = items.get(at).unwrap_or(Value::Unit);
                            match self.par_one(&code, (item, cond), &x, &caps, depth, stack) {
                                Ok(Some(v)) => out.push(v),
                                Ok(None) if partial => out.push(Value::Unit),
                                Ok(None) => {}
                                Err(_) if partial => {
                                    par_forget();
                                    break;
                                }
                                Err(e) => return Err(e),
                            }
                        }
                        break;
                    }
                }
            }
        }
        Ok(Value::List(out.finish()))
    }

    /// The elements `rest` on `threads` threads, this one among them; their items go to
    /// the end of `out` in order. The first error in order is the one given, worked out
    /// again on this thread so that its report is the one a single thread gives.
    #[allow(clippy::too_many_arguments)]
    fn par_rest(
        &mut self,
        code: &Arc<Compiled>,
        fns: (u32, Option<u32>),
        (list, from): (&crate::List, usize),
        caps: &[Value],
        (depth, partial): ((usize, usize), bool),
        threads: usize,
        out: &mut crate::list::Builder,
        stack: &mut Vec<Value>,
    ) -> Result<(), LangError> {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        let n = list.len() - from;
        let rest = |at: usize| list.get(from + at).unwrap_or(Value::Unit);
        let threads = threads.min(n);
        // Small blocks, taken in turn: items of unequal cost spread over the threads.
        let block = (n / (threads * 16)).max(1);
        let blocks = n.div_ceil(block);
        let next = AtomicUsize::new(0);
        let failed = AtomicBool::new(false);
        let python = crate::dict::python_rules_running();
        let classes = crate::value::kinds();
        let mut results: Vec<Option<ParBlock>> = Vec::with_capacity(blocks);
        results.resize_with(blocks, || None);
        let results = std::sync::Mutex::new(results);
        let work = |interp: &mut AhsareInterpreter, stack: &mut Vec<Value>| {
            // Each thread its own handles: no count shared between the threads per item.
            let own: &Compiled = code;
            let own_caps: Vec<Value> = caps.iter().map(crate::value::copy_of).collect();
            #[cfg(not(target_arch = "wasm32"))]
            {
                interp.stack_floor = crate::stack::floor();
            }
            loop {
                let b = next.fetch_add(1, Ordering::Relaxed);
                if b >= blocks || failed.load(Ordering::Relaxed) {
                    break;
                }
                let lo = b * block;
                let hi = (lo + block).min(n);
                let mut done = ParBlock {
                    items: crate::list::Builder::new(hi - lo),
                    failed: None,
                };
                for at in lo..hi {
                    match interp.par_one(own, fns, &rest(at), &own_caps, depth, stack) {
                        Ok(Some(v)) => done.items.push(v),
                        Ok(None) if partial => done.items.push(Value::Unit),
                        Ok(None) => {}
                        Err(e) => {
                            done.failed = Some((at - lo, e));
                            failed.store(true, Ordering::Relaxed);
                            break;
                        }
                    }
                }
                if let Ok(mut all) = results.lock() {
                    all[b] = Some(done);
                }
            }
        };
        let workers: Vec<std::sync::Mutex<Option<AhsareInterpreter>>> = (1..threads)
            .map(|_| std::sync::Mutex::new(Some(self.par_worker())))
            .collect();
        let made = std::sync::atomic::AtomicUsize::new(0);
        // Each kept thread takes one worker, as a new thread took it before
        // (docs/DESIGN_V155.md).
        let job = |i: usize| {
            let Some(mut w) = workers
                .get(i)
                .and_then(|m| m.lock().ok().and_then(|mut g| g.take()))
            else {
                return;
            };
            crate::dict::set_insertion_order(python);
            crate::value::set_kinds(classes.clone());
            IN_PARALLEL.with(|c| c.set(true));
            let before = par_made();
            let mut stack = ParStack::take();
            work(&mut w, &mut stack.0);
            drop(stack);
            IN_PARALLEL.with(|c| c.set(false));
            made.fetch_add(par_made() - before, Ordering::Relaxed);
        };
        IN_PARALLEL.with(|c| c.set(true));
        // A thread that cannot start leaves its blocks to the others.
        keep::run(threads - 1, &job, || work(self, stack));
        par_made_add(made.load(Ordering::Relaxed));
        IN_PARALLEL.with(|c| c.set(false));
        let results = results.into_inner().unwrap_or_default();
        for (b, done) in results.into_iter().enumerate() {
            let Some(done) = done else {
                // Not reached because an error came first: worked out here, in order.
                for at in b * block..((b + 1) * block).min(n) {
                    if partial {
                        return Ok(());
                    }
                    if let Some(v) = self.par_one(code, fns, &rest(at), caps, depth, stack)? {
                        out.push(v);
                    }
                }
                continue;
            };
            out.append(done.items);
            if let Some((k, e)) = done.failed {
                if partial {
                    par_forget();
                    return Ok(());
                }
                // Again on this thread, for the report a single thread gives.
                self.par_one(code, fns, &rest(b * block + k), caps, depth, stack)?;
                return Err(e);
            }
        }
        Ok(())
    }
}

/// Worker threads kept between parallel jobs (docs/DESIGN_V155.md): a job hands its calls to
/// threads already there instead of starting new ones, which cost a program that spreads
/// many small jobs (a row of a table at a time) more than the work.
mod keep {
    use std::any::Any;
    use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
    use std::sync::{mpsc, Arc, Condvar, Mutex};

    /// The calls of one job still running, and the first panic among them.
    struct Latch {
        left: Mutex<(usize, Option<Box<dyn Any + Send>>)>,
        done: Condvar,
    }

    impl Latch {
        fn finish(&self, panic: Option<Box<dyn Any + Send>>) {
            let mut g = self.left.lock().unwrap_or_else(|e| e.into_inner());
            g.0 -= 1;
            if g.1.is_none() {
                g.1 = panic;
            }
            if g.0 == 0 {
                self.done.notify_all();
            }
        }
    }

    /// One call of a job: the job's function, erased to an address that stays valid until
    /// `run` returns, since `run` waits for every call it handed out.
    struct Task {
        call: unsafe fn(usize, usize),
        data: usize,
        at: usize,
        latch: Arc<Latch>,
    }

    /// # Safety
    /// `data` is the address of an `F` that lives until the call returns.
    unsafe fn call<F: Fn(usize) + Sync>(data: usize, at: usize) {
        // SAFETY: as the function's contract says.
        let f = unsafe { &*(data as *const F) };
        f(at);
    }

    static WORKERS: Mutex<Vec<mpsc::Sender<Task>>> = Mutex::new(Vec::new());

    fn start() -> Option<mpsc::Sender<Task>> {
        let (tx, rx) = mpsc::channel::<Task>();
        std::thread::Builder::new()
            .name("ahsare-par".into())
            .stack_size(crate::stack::PROFILE_STACK_BYTES)
            .spawn(move || {
                crate::stack::declare_stack(crate::stack::PROFILE_STACK_BYTES);
                while let Ok(task) = rx.recv() {
                    // SAFETY: `run` keeps the job's function alive until this call ends.
                    let r = catch_unwind(AssertUnwindSafe(|| unsafe { (task.call)(task.data, task.at) }));
                    task.latch.finish(r.err());
                }
            })
            .ok()
            .map(|_| tx)
    }

    /// Calls `f(0)` to `f(k - 1)` on kept threads and `here` on this one, and returns once
    /// every call has returned; a panic in any of them goes on here afterwards.
    pub(super) fn run<F: Fn(usize) + Sync>(k: usize, f: &F, here: impl FnOnce()) {
        let latch = Arc::new(Latch {
            left: Mutex::new((k, None)),
            done: Condvar::new(),
        });
        let mut sent = 0;
        {
            let mut ws = WORKERS.lock().unwrap_or_else(|e| e.into_inner());
            while ws.len() < k {
                match start() {
                    Some(tx) => ws.push(tx),
                    None => break,
                }
            }
            for (at, tx) in ws.iter().take(k).enumerate() {
                let task = Task {
                    call: call::<F>,
                    data: f as *const F as usize,
                    at,
                    latch: latch.clone(),
                };
                if tx.send(task).is_ok() {
                    sent += 1;
                }
            }
        }
        for _ in sent..k {
            latch.finish(None);
        }
        let mine = catch_unwind(AssertUnwindSafe(here));
        let mut g = latch.left.lock().unwrap_or_else(|e| e.into_inner());
        while g.0 > 0 {
            g = latch.done.wait(g).unwrap_or_else(|e| e.into_inner());
        }
        let theirs = g.1.take();
        drop(g);
        if let Err(p) = mine {
            resume_unwind(p);
        }
        if let Some(p) = theirs {
            resume_unwind(p);
        }
    }
}

/// For the tests: the lists a thread of a parallel comprehension gave machine code, counted
/// on the thread that started it as well.
#[cfg(all(test, feature = "jit", not(target_arch = "wasm32")))]
fn par_made() -> usize {
    crate::vmjit::made()
}

#[cfg(all(test, feature = "jit", not(target_arch = "wasm32")))]
fn par_made_add(n: usize) {
    crate::vmjit::add_made(n);
}

#[cfg(not(all(test, feature = "jit", not(target_arch = "wasm32"))))]
fn par_made() -> usize {
    0
}

#[cfg(not(all(test, feature = "jit", not(target_arch = "wasm32"))))]
fn par_made_add(_: usize) {}

/// An element worked out ahead of a loop failed: the loop makes that call itself and
/// reports it, so nothing of this try is kept.
#[cold]
#[inline(never)]
fn par_forget() {
    crate::fault::clear();
    crate::error::clear_fault();
}

/// The text of a file, as the run sees the disk (docs/DESIGN_V68.md).
fn read_text(path: &str) -> std::io::Result<String> {
    #[cfg(not(target_arch = "wasm32"))]
    return crate::disk::read(std::path::Path::new(path)).and_then(|b| {
        String::from_utf8(b).map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "stream did not contain valid UTF-8",
            )
        })
    });
    #[cfg(target_arch = "wasm32")]
    std::fs::read_to_string(path)
}

/// `__par_ok(part, i, element)` (see [`crate::par::PAR_OK`]): the pair at `i` exists and was
/// worked out from a value that is this element: the same kind and the same value, so the
/// pure call gives the same result.
pub(crate) fn par_ok(args: &[Value]) -> Value {
    fn plain_same(a: &Value, b: &Value) -> bool {
        match (a, b) {
            (Value::Int(x), Value::Int(y)) => x == y,
            (Value::Float(x), Value::Float(y)) => x.to_bits() == y.to_bits(),
            (Value::Bool(x), Value::Bool(y)) => x == y,
            (Value::Str(x), Value::Str(y)) => x == y,
            (Value::Unit, Value::Unit) => true,
            _ => false,
        }
    }
    // A pair (DESIGN_V133) is the same when both its parts are.
    let same = |a: &Value, b: &Value| match (a, b) {
        (Value::List(x), Value::List(y)) => {
            x.len() == 2
                && y.len() == 2
                && x.iter().zip(y.iter()).all(|(p, q)| plain_same(&p, &q))
        }
        _ => plain_same(a, b),
    };
    let ok = match args {
        [Value::List(elems), Value::Int(i), elem] => usize::try_from(*i)
            .ok()
            .and_then(|i| elems.get(i))
            .is_some_and(|e| same(&e, elem)),
        _ => false,
    };
    Value::Bool(ok)
}
