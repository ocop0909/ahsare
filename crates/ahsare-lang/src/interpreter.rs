//! Live state-preserving interpreter, UI renderer, and route dispatcher for Ahsare.

use crate::ast::*;
use crate::checker::check_program;
use crate::lexer::lex;
use crate::lower::{lower_to_binary_ast, program_semantic_hash};
use crate::parser::parse;
use crate::ui::UiNode;
use crate::value::{eval_arith, eval_cmp, eval_neg, eval_not, Value};
use crate::LangError;
use ahsare_ast::{AstModule, CapabilityMask, NodeHash};
use std::collections::{BTreeMap, HashMap, HashSet};

const MAX_LOOP_ITERATIONS: usize = 100_000;
const MAX_CALL_DEPTH: usize = 512;
const MAX_JSON_DEPTH: usize = 256;

#[derive(Copy, Clone)]
struct ExecCtx<'a> {
    caps: CapabilityMask,
    fn_name: Option<&'a str>,
}

impl<'a> ExecCtx<'a> {
    const fn host() -> Self {
        Self {
            caps: CapabilityMask(!0),
            fn_name: None,
        }
    }
}

enum PlaceStep {
    Index(Value),
    Field(String),
}

enum ControlFlow {
    Continue(Option<Value>),
    Return(Value),
}

/// Live state-preserving Ahsare interpreter supporting hot reload, interactive UI rendering,
/// route dispatch, and `.ahsr` binary AST lowering.
pub struct AhsareInterpreter {
    program: Program,
    vars: BTreeMap<String, Value>,
    tables: BTreeMap<String, Vec<Value>>,
    logs: Vec<String>,
    ui_actions: Vec<ButtonAction>,
}

impl AhsareInterpreter {
    /// Lexes, parses, type/unit/secret checks, and initializes an [`AhsareInterpreter`].
    pub fn from_source(src: &str) -> Result<Self, LangError> {
        let tokens = lex(src)?;
        let program = parse(&tokens)?;
        check_program(&program)?;

        let mut interp = Self {
            program: Program {
                models: Vec::new(),
                globals: Vec::new(),
                functions: Vec::new(),
                views: Vec::new(),
                routes: Vec::new(),
            },
            vars: BTreeMap::new(),
            tables: BTreeMap::new(),
            logs: Vec::new(),
            ui_actions: Vec::new(),
        };

        let mut init_vars = BTreeMap::new();
        let host_ctx = ExecCtx::host();
        for g in &program.globals {
            let mut empty_scopes = Vec::new();
            let val = interp.eval_expr_inner(
                &g.init,
                &mut empty_scopes,
                Some(&init_vars),
                Some(&program.models),
                0,
                host_ctx,
            )?;
            init_vars.insert(g.name.clone(), val);
        }
        for v in &program.views {
            let mut view_scopes = vec![HashMap::new()];
            interp.init_view_state_vars(
                &v.body,
                &mut view_scopes,
                &mut init_vars,
                false,
                &program.models,
                host_ctx,
            )?;
        }

        interp.program = program;
        interp.vars = init_vars;
        Ok(interp)
    }

    /// Parses and checks `new_src`, updating functions, views, routes, and newly added variables
    /// while preserving existing live values of matching `var` / `sync var` names.
    pub fn hot_reload_source(&mut self, new_src: &str) -> Result<(), LangError> {
        let tokens = lex(new_src)?;
        let new_program = parse(&tokens)?;
        check_program(&new_program)?;

        let mut next_vars = BTreeMap::new();
        let host_ctx = ExecCtx::host();
        for g in &new_program.globals {
            if let Some(live_val) = self.vars.get(&g.name) {
                next_vars.insert(g.name.clone(), live_val.clone());
            } else {
                let mut empty_scopes = Vec::new();
                let val = self.eval_expr_inner(
                    &g.init,
                    &mut empty_scopes,
                    Some(&next_vars),
                    Some(&new_program.models),
                    0,
                    host_ctx,
                )?;
                next_vars.insert(g.name.clone(), val);
            }
        }
        for v in &new_program.views {
            let mut view_scopes = vec![HashMap::new()];
            self.init_view_state_vars(
                &v.body,
                &mut view_scopes,
                &mut next_vars,
                true,
                &new_program.models,
                host_ctx,
            )?;
        }

        self.program = new_program;
        self.vars = next_vars;
        self.ui_actions.clear();
        Ok(())
    }

    /// Invokes a top-level Ahsare function by name with the supplied arguments.
    pub fn eval_fn(&mut self, name: &str, args: &[Value]) -> Result<Value, LangError> {
        self.eval_fn_depth(name, args, 0, ExecCtx::host())
    }

    /// Evaluates all `view` / `ekran` declarations into a tree of [`UiNode`]s and records button actions.
    pub fn render_ui(&mut self) -> Result<Vec<UiNode>, LangError> {
        self.ui_actions.clear();
        let views = self.program.views.clone();
        let mut out = Vec::new();
        for view in &views {
            let mut scopes = vec![HashMap::new()];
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
        let mut scopes = vec![HashMap::new()];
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

        let mut scopes = vec![HashMap::new()];
        let val = match self.exec_stmts(&route_body, &mut scopes, 0, ExecCtx::host())? {
            ControlFlow::Return(v) => v,
            ControlFlow::Continue(Some(v)) => v,
            ControlFlow::Continue(None) => Value::Unit,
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

    fn eval_fn_depth(
        &mut self,
        name: &str,
        args: &[Value],
        depth: usize,
        caller_ctx: ExecCtx<'_>,
    ) -> Result<Value, LangError> {
        if depth >= MAX_CALL_DEPTH {
            return Err(LangError::RuntimeError(format!(
                "Maximum call depth ({MAX_CALL_DEPTH}) exceeded calling `{name}`"
            )));
        }

        let func = self
            .program
            .functions
            .iter()
            .find(|f| f.name == name)
            .cloned()
            .ok_or_else(|| LangError::UnknownSymbol(name.to_string()))?;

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

        let mut frame = HashMap::new();
        for (p, arg) in func.params.iter().zip(args.iter()) {
            frame.insert(p.name.clone(), arg.clone());
        }
        let mut scopes = vec![frame];
        let fn_ctx = ExecCtx {
            caps: func.capabilities,
            fn_name: Some(&func.name),
        };

        match self.exec_stmts(&func.body, &mut scopes, depth, fn_ctx)? {
            ControlFlow::Return(v) => Ok(v),
            ControlFlow::Continue(Some(v)) => Ok(v),
            ControlFlow::Continue(None) => Ok(Value::Unit),
        }
    }

    fn render_ui_stmts(
        &mut self,
        stmts: &[UiStmt],
        scopes: &mut Vec<HashMap<String, Value>>,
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
                    let current = self
                        .lookup_var(var_name, scopes, None)?
                        .as_i64()?;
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
                    scopes.push(HashMap::new());
                    let rendered_children = self.render_ui_stmts(children, scopes)?;
                    scopes.pop();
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
                    scopes.push(HashMap::new());
                    let mut branch_nodes = if c {
                        self.render_ui_stmts(then_body, scopes)?
                    } else {
                        self.render_ui_stmts(else_body, scopes)?
                    };
                    scopes.pop();
                    nodes.append(&mut branch_nodes);
                }
                UiStmt::Stmt(s) => {
                    if let Stmt::Assign { name, value, .. } = s {
                        let in_local = scopes.iter().any(|f| f.contains_key(name));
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

    fn init_view_state_vars(
        &mut self,
        stmts: &[UiStmt],
        scopes: &mut Vec<HashMap<String, Value>>,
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
                    if let Some(frame) = scopes.last_mut() {
                        frame.insert(name.clone(), val);
                    }
                }
                UiStmt::Stmt(Stmt::Assign { name, value, .. }) => {
                    let in_local = scopes.iter().any(|s| s.contains_key(name));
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
                    scopes.push(HashMap::new());
                    let res = self.init_view_state_vars(
                        children,
                        scopes,
                        target_vars,
                        use_live_vars,
                        models,
                        ctx,
                    );
                    scopes.pop();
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
                    scopes.push(HashMap::new());
                    let branch = if c { then_body } else { else_body };
                    let res = self.init_view_state_vars(
                        branch,
                        scopes,
                        target_vars,
                        use_live_vars,
                        models,
                        ctx,
                    );
                    scopes.pop();
                    res?;
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn exec_stmts(
        &mut self,
        stmts: &[Stmt],
        scopes: &mut Vec<HashMap<String, Value>>,
        depth: usize,
        ctx: ExecCtx<'_>,
    ) -> Result<ControlFlow, LangError> {
        let mut last_val = None;
        for stmt in stmts {
            match self.exec_stmt(stmt, scopes, depth, ctx)? {
                ControlFlow::Return(v) => return Ok(ControlFlow::Return(v)),
                ControlFlow::Continue(v) => last_val = v,
            }
        }
        Ok(ControlFlow::Continue(last_val))
    }

    fn exec_stmt(
        &mut self,
        stmt: &Stmt,
        scopes: &mut Vec<HashMap<String, Value>>,
        depth: usize,
        ctx: ExecCtx<'_>,
    ) -> Result<ControlFlow, LangError> {
        match stmt {
            Stmt::Let { name, value, .. } => {
                let val = self.eval_expr_ctx(value, scopes, depth, ctx)?;
                if let Some(frame) = scopes.last_mut() {
                    frame.insert(name.clone(), val);
                } else {
                    self.vars.insert(name.clone(), val);
                }
                Ok(ControlFlow::Continue(None))
            }
            Stmt::Assign { name, value, .. } => {
                let val = self.eval_expr_ctx(value, scopes, depth, ctx)?;
                self.assign_var(name, val, scopes)?;
                Ok(ControlFlow::Continue(None))
            }
            Stmt::CompoundAssign {
                name, op, value, ..
            } => {
                let rhs = self.eval_expr_ctx(value, scopes, depth, ctx)?;
                let lhs = self.lookup_var(name, scopes, None)?;
                let op_str = match op {
                    CompoundOp::AddAssign => "+",
                    CompoundOp::SubAssign => "-",
                };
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
            } => {
                let rhs = self.eval_expr_ctx(value, scopes, depth, ctx)?;
                let idx_val = self.eval_expr_ctx(index, scopes, depth, ctx)?;
                let (root, mut steps) = self.resolve_place(target, scopes, depth, ctx)?;
                steps.push(PlaceStep::Index(idx_val));
                let insert_if_missing = op.is_none();
                self.mutate_place(&root, &steps, scopes, insert_if_missing, |slot| {
                    if let Some(cop) = op {
                        let op_str = match cop {
                            CompoundOp::AddAssign => "+",
                            CompoundOp::SubAssign => "-",
                        };
                        *slot = eval_arith(op_str, slot.clone(), rhs)?;
                    } else {
                        *slot = rhs;
                    }
                    Ok(())
                })?;
                Ok(ControlFlow::Continue(None))
            }
            Stmt::FieldAssign {
                target,
                field,
                op,
                value,
                ..
            } => {
                let rhs = self.eval_expr_ctx(value, scopes, depth, ctx)?;
                let (root, mut steps) = self.resolve_place(target, scopes, depth, ctx)?;
                steps.push(PlaceStep::Field(field.clone()));
                self.mutate_place(&root, &steps, scopes, false, |slot| {
                    if let Some(cop) = op {
                        let op_str = match cop {
                            CompoundOp::AddAssign => "+",
                            CompoundOp::SubAssign => "-",
                        };
                        *slot = eval_arith(op_str, slot.clone(), rhs)?;
                    } else {
                        *slot = rhs;
                    }
                    Ok(())
                })?;
                Ok(ControlFlow::Continue(None))
            }
            Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                let c = self.eval_expr_ctx(cond, scopes, depth, ctx)?.as_bool()?;
                scopes.push(HashMap::new());
                let res = if c {
                    self.exec_stmts(then_body, scopes, depth, ctx)?
                } else {
                    self.exec_stmts(else_body, scopes, depth, ctx)?
                };
                scopes.pop();
                Ok(res)
            }
            Stmt::While { cond, body, .. } => {
                let mut iterations = 0usize;
                loop {
                    if iterations >= MAX_LOOP_ITERATIONS {
                        return Err(LangError::RuntimeError(format!(
                            "Loop iteration limit ({MAX_LOOP_ITERATIONS}) exceeded"
                        )));
                    }
                    let c = self.eval_expr_ctx(cond, scopes, depth, ctx)?.as_bool()?;
                    if !c {
                        break;
                    }
                    iterations += 1;
                    scopes.push(HashMap::new());
                    let cf = self.exec_stmts(body, scopes, depth, ctx)?;
                    scopes.pop();
                    if let ControlFlow::Return(v) = cf {
                        return Ok(ControlFlow::Return(v));
                    }
                }
                Ok(ControlFlow::Continue(None))
            }
            Stmt::For {
                var, iter, body, ..
            } => {
                if let Expr::Range { start, end, .. } = iter {
                    let s = extract_range_bound(
                        &self.eval_expr_ctx(start, scopes, depth, ctx)?,
                    )?;
                    let e = extract_range_bound(
                        &self.eval_expr_ctx(end, scopes, depth, ctx)?,
                    )?;
                    let mut curr = s;
                    let mut iterations = 0usize;
                    while curr < e {
                        if iterations >= MAX_LOOP_ITERATIONS {
                            return Err(LangError::RuntimeError(format!(
                                "Loop iteration limit ({MAX_LOOP_ITERATIONS}) exceeded"
                            )));
                        }
                        iterations += 1;
                        let mut frame = HashMap::new();
                        frame.insert(var.clone(), Value::Int(curr));
                        scopes.push(frame);
                        let cf = self.exec_stmts(body, scopes, depth, ctx)?;
                        scopes.pop();
                        if let ControlFlow::Return(v) = cf {
                            return Ok(ControlFlow::Return(v));
                        }
                        curr += 1;
                    }
                    return Ok(ControlFlow::Continue(None));
                }

                let iter_val = self.eval_expr_ctx(iter, scopes, depth, ctx)?;
                let items = match iter_val {
                    Value::List(items) => items,
                    Value::Secret(_) => {
                        return Err(LangError::SecretLeak(
                            "Cannot iterate `for` over a secret value".into(),
                        ))
                    }
                    other => {
                        return Err(LangError::RuntimeError(format!(
                            "Cannot iterate `for` over {other:?}"
                        )))
                    }
                };
                let mut iterations = 0usize;
                for item in items {
                    if iterations >= MAX_LOOP_ITERATIONS {
                        return Err(LangError::RuntimeError(format!(
                            "Loop iteration limit ({MAX_LOOP_ITERATIONS}) exceeded"
                        )));
                    }
                    iterations += 1;
                    let mut frame = HashMap::new();
                    frame.insert(var.clone(), item);
                    scopes.push(frame);
                    let cf = self.exec_stmts(body, scopes, depth, ctx)?;
                    scopes.pop();
                    if let ControlFlow::Return(v) = cf {
                        return Ok(ControlFlow::Return(v));
                    }
                }
                Ok(ControlFlow::Continue(None))
            }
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

    fn eval_expr(
        &mut self,
        expr: &Expr,
        scopes: &mut Vec<HashMap<String, Value>>,
        depth: usize,
    ) -> Result<Value, LangError> {
        self.eval_expr_inner(expr, scopes, None, None, depth, ExecCtx::host())
    }

    fn eval_expr_ctx(
        &mut self,
        expr: &Expr,
        scopes: &mut Vec<HashMap<String, Value>>,
        depth: usize,
        ctx: ExecCtx<'_>,
    ) -> Result<Value, LangError> {
        self.eval_expr_inner(expr, scopes, None, None, depth, ctx)
    }

    fn eval_expr_inner(
        &mut self,
        expr: &Expr,
        scopes: &mut Vec<HashMap<String, Value>>,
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
            } => {
                if *op == BinOp::And {
                    let l = self
                        .eval_expr_inner(
                            left,
                            scopes,
                            globals_override,
                            models_override,
                            depth,
                            ctx,
                        )?
                        .as_bool()?;
                    if !l {
                        return Ok(Value::Bool(false));
                    }
                    let r = self
                        .eval_expr_inner(
                            right,
                            scopes,
                            globals_override,
                            models_override,
                            depth,
                            ctx,
                        )?
                        .as_bool()?;
                    return Ok(Value::Bool(r));
                }
                if *op == BinOp::Or {
                    let l = self
                        .eval_expr_inner(
                            left,
                            scopes,
                            globals_override,
                            models_override,
                            depth,
                            ctx,
                        )?
                        .as_bool()?;
                    if l {
                        return Ok(Value::Bool(true));
                    }
                    let r = self
                        .eval_expr_inner(
                            right,
                            scopes,
                            globals_override,
                            models_override,
                            depth,
                            ctx,
                        )?
                        .as_bool()?;
                    return Ok(Value::Bool(r));
                }

                let l = self.eval_expr_inner(
                    left,
                    scopes,
                    globals_override,
                    models_override,
                    depth,
                    ctx,
                )?;
                let r = self.eval_expr_inner(
                    right,
                    scopes,
                    globals_override,
                    models_override,
                    depth,
                    ctx,
                )?;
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
            Expr::Secret { expr, .. } => {
                let inner = self.eval_expr_inner(
                    expr,
                    scopes,
                    globals_override,
                    models_override,
                    depth,
                    ctx,
                )?;
                if inner.is_secret() {
                    Ok(inner)
                } else {
                    Ok(Value::Secret(Box::new(inner)))
                }
            }
            Expr::Print { args, .. } => {
                let mut rendered = Vec::with_capacity(args.len());
                for arg in args {
                    let val = self.eval_expr_inner(
                        arg,
                        scopes,
                        globals_override,
                        models_override,
                        depth,
                        ctx,
                    )?;
                    rendered.push(val.to_observable_string("print")?);
                }
                self.logs.push(rendered.join(" "));
                Ok(Value::Unit)
            }
            Expr::ListLit(items, _) => {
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
                Ok(Value::List(out))
            }
            Expr::MapLit(entries, _) => {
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
                Ok(Value::Map(map))
            }
            Expr::Range { start, end, .. } => {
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
                if e > s && (e - s) as usize > MAX_LOOP_ITERATIONS {
                    return Err(LangError::RuntimeError(format!(
                        "Range size exceeds limit ({MAX_LOOP_ITERATIONS})"
                    )));
                }
                let items = (s..e).map(Value::Int).collect();
                Ok(Value::List(items))
            }
            Expr::Index { target, index, .. } => {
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
                eval_index(tgt, idx)
            }
            Expr::FieldAccess { target, field, .. } => {
                let tgt = self.eval_expr_inner(
                    target,
                    scopes,
                    globals_override,
                    models_override,
                    depth,
                    ctx,
                )?;
                match tgt {
                    Value::Model { name, fields } => fields.get(field).cloned().ok_or_else(|| {
                        LangError::RuntimeError(format!("Model `{name}` has no field `{field}`"))
                    }),
                    Value::Secret(_) => Err(LangError::SecretLeak(
                        "Cannot access field on a secret value".into(),
                    )),
                    other => Err(LangError::RuntimeError(format!(
                        "Cannot access field `{field}` on {other:?}"
                    ))),
                }
            }
            Expr::MethodCall {
                target,
                method,
                args,
                ..
            } => {
                if method == "push" {
                    if args.len() != 1 {
                        return Err(LangError::RuntimeError(format!(
                            "Method `.push()` expects 1 argument, got {}",
                            args.len()
                        )));
                    }
                    let val = self.eval_expr_inner(
                        &args[0],
                        scopes,
                        globals_override,
                        models_override,
                        depth,
                        ctx,
                    )?;
                    let (root, steps) = self.resolve_place(target, scopes, depth, ctx)?;
                    return self.mutate_place(&root, &steps, scopes, false, |slot| match slot {
                        Value::List(items) => {
                            items.push(val);
                            Ok(Value::Unit)
                        }
                        Value::Secret(_) => Err(LangError::SecretLeak(
                            "Cannot call `.push()` on a secret value".into(),
                        )),
                        other => Err(LangError::RuntimeError(format!(
                            "Method `.push()` is only supported on List, found {other:?}"
                        ))),
                    });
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
            Expr::ModelInit { name, fields, .. } => self.eval_model_init(
                name,
                fields,
                scopes,
                globals_override,
                models_override,
                depth,
                ctx,
            ),
            Expr::Call { name, args, .. } => {
                let models = models_override.unwrap_or(&self.program.models);
                if args.is_empty()
                    && !self.program.functions.iter().any(|f| f.name == *name)
                    && models.iter().any(|m| m.name == *name)
                {
                    return self.eval_model_init(
                        name,
                        &[],
                        scopes,
                        globals_override,
                        models_override,
                        depth,
                        ctx,
                    );
                }
                let mut eval_args = Vec::with_capacity(args.len());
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
                if let Some(res) = self.try_eval_builtin(name, &eval_args, ctx)? {
                    return Ok(res);
                }
                self.eval_fn_depth(name, &eval_args, depth + 1, ctx)
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn eval_model_init(
        &mut self,
        name: &str,
        provided: &[(String, Expr)],
        scopes: &mut Vec<HashMap<String, Value>>,
        globals_override: Option<&BTreeMap<String, Value>>,
        models_override: Option<&[ModelDecl]>,
        depth: usize,
        ctx: ExecCtx<'_>,
    ) -> Result<Value, LangError> {
        let model = models_override
            .unwrap_or(&self.program.models)
            .iter()
            .find(|m| m.name == name)
            .cloned()
            .ok_or_else(|| LangError::UnknownSymbol(name.to_string()))?;

        let valid_names: HashSet<&str> = model.fields.iter().map(|f| f.name.as_str()).collect();
        let mut provided_vals = BTreeMap::new();
        for (fname, fexpr) in provided {
            if !valid_names.contains(fname.as_str()) {
                return Err(LangError::RuntimeError(format!(
                    "Unknown field `{fname}` on model `{name}`"
                )));
            }
            if provided_vals.contains_key(fname) {
                return Err(LangError::RuntimeError(format!(
                    "Duplicate field `{fname}` in `{name}` instantiation"
                )));
            }
            let val = self.eval_expr_inner(
                fexpr,
                scopes,
                globals_override,
                models_override,
                depth,
                ctx,
            )?;
            provided_vals.insert(fname.clone(), val);
        }

        let mut fields = BTreeMap::new();
        for fdecl in &model.fields {
            if let Some(v) = provided_vals.remove(&fdecl.name) {
                fields.insert(fdecl.name.clone(), v);
            } else if let Some(def_expr) = &fdecl.default {
                let mut empty_scopes = Vec::new();
                let v = self.eval_expr_inner(
                    def_expr,
                    &mut empty_scopes,
                    globals_override,
                    models_override,
                    depth,
                    ExecCtx::host(),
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
            name: model.name,
            fields,
        })
    }

    fn resolve_place(
        &mut self,
        expr: &Expr,
        scopes: &mut Vec<HashMap<String, Value>>,
        depth: usize,
        ctx: ExecCtx<'_>,
    ) -> Result<(String, Vec<PlaceStep>), LangError> {
        match expr {
            Expr::Var(name, _) => Ok((name.clone(), Vec::new())),
            Expr::Index { target, index, .. } => {
                let (root, mut steps) = self.resolve_place(target, scopes, depth, ctx)?;
                let idx_val = self.eval_expr_ctx(index, scopes, depth, ctx)?;
                steps.push(PlaceStep::Index(idx_val));
                Ok((root, steps))
            }
            Expr::FieldAccess { target, field, .. } => {
                let (root, mut steps) = self.resolve_place(target, scopes, depth, ctx)?;
                steps.push(PlaceStep::Field(field.clone()));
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
        steps: &[PlaceStep],
        scopes: &mut [HashMap<String, Value>],
        insert_last_map_key: bool,
        f: F,
    ) -> Result<R, LangError>
    where
        F: FnOnce(&mut Value) -> Result<R, LangError>,
    {
        let mut curr: &mut Value = {
            let mut found = None;
            for frame in scopes.iter_mut().rev() {
                if let Some(slot) = frame.get_mut(root) {
                    found = Some(slot);
                    break;
                }
            }
            match found {
                Some(slot) => slot,
                None => self
                    .vars
                    .get_mut(root)
                    .ok_or_else(|| LangError::UnknownSymbol(root.to_string()))?,
            }
        };

        for (idx, step) in steps.iter().enumerate() {
            let is_last = idx + 1 == steps.len();
            match step {
                PlaceStep::Index(idx_val) => match curr {
                    Value::List(items) => {
                        let i = extract_list_index(idx_val)?;
                        if i < 0 || (i as usize) >= items.len() {
                            return Err(LangError::RuntimeError(format!(
                                "List index {i} out of bounds (len={})",
                                items.len()
                            )));
                        }
                        curr = &mut items[i as usize];
                    }
                    Value::Map(map) => {
                        let key = extract_map_key_ref(idx_val)?;
                        if is_last && insert_last_map_key {
                            curr = map.entry(key).or_insert(Value::Unit);
                        } else {
                            curr = map.get_mut(&key).ok_or_else(|| {
                                LangError::RuntimeError(format!("Key `{key}` not found in map"))
                            })?;
                        }
                    }
                    Value::Secret(_) => {
                        return Err(LangError::SecretLeak(
                            "Cannot mutate inside a secret value".into(),
                        ))
                    }
                    other => {
                        return Err(LangError::RuntimeError(format!(
                            "Cannot index into {other:?}"
                        )))
                    }
                },
                PlaceStep::Field(field_name) => match curr {
                    Value::Model { name, fields } => {
                        let m_name = name.clone();
                        curr = fields.get_mut(field_name).ok_or_else(|| {
                            LangError::RuntimeError(format!(
                                "Model `{m_name}` has no field `{field_name}`"
                            ))
                        })?;
                    }
                    Value::Secret(_) => {
                        return Err(LangError::SecretLeak(
                            "Cannot mutate field on a secret value".into(),
                        ))
                    }
                    other => {
                        return Err(LangError::RuntimeError(format!(
                            "Cannot access field `{field_name}` on {other:?}"
                        )))
                    }
                },
            }
        }

        f(curr)
    }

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
                Ok(Some(json_decode_str(src)?))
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
                Ok(Some(Value::List(rows)))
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
            _ => Ok(None),
        }
    }

    fn lookup_var(
        &self,
        name: &str,
        scopes: &[HashMap<String, Value>],
        globals_override: Option<&BTreeMap<String, Value>>,
    ) -> Result<Value, LangError> {
        for frame in scopes.iter().rev() {
            if let Some(val) = frame.get(name) {
                return Ok(val.clone());
            }
        }
        let globals = globals_override.unwrap_or(&self.vars);
        if let Some(val) = globals.get(name) {
            return Ok(val.clone());
        }
        Err(LangError::UnknownSymbol(name.to_string()))
    }

    fn assign_var(
        &mut self,
        name: &str,
        val: Value,
        scopes: &mut [HashMap<String, Value>],
    ) -> Result<(), LangError> {
        for frame in scopes.iter_mut().rev() {
            if let Some(slot) = frame.get_mut(name) {
                *slot = val;
                return Ok(());
            }
        }
        if let Some(slot) = self.vars.get_mut(name) {
            *slot = val;
            return Ok(());
        }
        Err(LangError::UnknownSymbol(name.to_string()))
    }
}

fn extract_range_bound(val: &Value) -> Result<i64, LangError> {
    match val {
        Value::Int(n) => Ok(*n),
        Value::Secret(_) => Err(LangError::SecretLeak(
            "Cannot use secret value as range bound".into(),
        )),
        other => Err(LangError::RuntimeError(format!(
            "Range bounds must be integers, found {other:?}"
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
            "List index must be an integer, found {other:?}"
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
            "Map key must be a string, found {other:?}"
        ))),
    }
}

fn extract_map_key_ref(val: &Value) -> Result<String, LangError> {
    match val {
        Value::Str(s) => Ok(s.clone()),
        Value::Secret(_) => Err(LangError::SecretLeak(
            "Cannot use secret value as map key".into(),
        )),
        other => Err(LangError::RuntimeError(format!(
            "Map key must be a string, found {other:?}"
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
            "Expected string argument in `{fn_name}`, found {other:?}"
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

fn eval_index(target: Value, index: Value) -> Result<Value, LangError> {
    match target {
        Value::List(items) => {
            let i = extract_list_index(&index)?;
            if i < 0 || (i as usize) >= items.len() {
                return Err(LangError::RuntimeError(format!(
                    "List index {i} out of bounds (len={})",
                    items.len()
                )));
            }
            Ok(items[i as usize].clone())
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
            "Cannot index into {other:?}"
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
                Ok(Value::List(map.into_keys().map(Value::Str).collect()))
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
                Ok(Value::Str(s.to_uppercase()))
            }
            "lower" => {
                check_arity(0)?;
                Ok(Value::Str(s.to_lowercase()))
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
            "Type {other:?} has no method `.{method}()`"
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
            "`abs` expects numeric or quantity value, found {other:?}"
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
    let mut out = String::new();
    write_json_value(val, &mut out)?;
    Ok(out)
}

fn write_json_value(val: &Value, out: &mut String) -> Result<(), LangError> {
    match val {
        Value::Int(n) => out.push_str(&n.to_string()),
        Value::Float(f) => {
            if !f.is_finite() {
                return Err(LangError::RuntimeError(
                    "Cannot encode non-finite float to JSON".into(),
                ));
            }
            if f.fract() == 0.0 {
                out.push_str(&format!("{f:.1}"));
            } else {
                out.push_str(&f.to_string());
            }
        }
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Str(s) => write_json_str(s, out),
        Value::Unit => out.push_str("null"),
        Value::Qty { raw, label, .. } => {
            if !raw.is_finite() {
                return Err(LangError::RuntimeError(
                    "Cannot encode non-finite quantity to JSON".into(),
                ));
            }
            out.push_str("{\"value\":");
            if raw.fract() == 0.0 {
                out.push_str(&format!("{raw:.1}"));
            } else {
                out.push_str(&raw.to_string());
            }
            out.push_str(",\"unit\":");
            write_json_str(label, out);
            out.push('}');
        }
        Value::List(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_json_value(item, out)?;
            }
            out.push(']');
        }
        Value::Map(map) => {
            out.push('{');
            for (i, (k, v)) in map.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_json_str(k, out);
                out.push(':');
                write_json_value(v, out)?;
            }
            out.push('}');
        }
        Value::Model { fields, .. } => {
            out.push('{');
            for (i, (k, v)) in fields.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_json_str(k, out);
                out.push(':');
                write_json_value(v, out)?;
            }
            out.push('}');
        }
        Value::Secret(_) => {
            return Err(LangError::SecretLeak(
                "Cannot encode secret value to JSON".into(),
            ));
        }
    }
    Ok(())
}

fn write_json_str(s: &str, out: &mut String) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\x08' => out.push_str("\\b"),
            '\x0c' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn json_decode_str(src: &str) -> Result<Value, LangError> {
    let mut parser = JsonParser {
        bytes: src.as_bytes(),
        pos: 0,
    };
    let val = parser.parse_value(0)?;
    parser.skip_ws();
    if parser.pos < parser.bytes.len() {
        return Err(LangError::RuntimeError(format!(
            "Unexpected trailing characters in JSON at byte {}",
            parser.pos
        )));
    }
    Ok(val)
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() {
            match self.bytes[self.pos] {
                b' ' | b'\t' | b'\n' | b'\r' => self.pos += 1,
                _ => break,
            }
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn parse_value(&mut self, depth: usize) -> Result<Value, LangError> {
        if depth >= MAX_JSON_DEPTH {
            return Err(LangError::RuntimeError(
                "JSON nesting depth limit exceeded".into(),
            ));
        }
        self.skip_ws();
        match self.peek() {
            Some(b'n') => self.parse_literal(b"null", Value::Unit),
            Some(b't') => self.parse_literal(b"true", Value::Bool(true)),
            Some(b'f') => self.parse_literal(b"false", Value::Bool(false)),
            Some(b'"') => Ok(Value::Str(self.parse_string()?)),
            Some(b'[') => self.parse_array(depth),
            Some(b'{') => self.parse_object(depth),
            Some(b'-' | b'0'..=b'9') => self.parse_number(),
            Some(other) => Err(LangError::RuntimeError(format!(
                "Invalid JSON token `{}` at byte {}",
                other as char, self.pos
            ))),
            None => Err(LangError::RuntimeError("Unexpected end of JSON input".into())),
        }
    }

    fn parse_literal(&mut self, expected: &[u8], val: Value) -> Result<Value, LangError> {
        if self.bytes[self.pos..].starts_with(expected) {
            self.pos += expected.len();
            Ok(val)
        } else {
            Err(LangError::RuntimeError(format!(
                "Invalid JSON literal at byte {}",
                self.pos
            )))
        }
    }

    fn parse_string(&mut self) -> Result<String, LangError> {
        self.pos += 1; // skip opening '"'
        let mut out = String::new();
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            match b {
                b'"' => {
                    self.pos += 1;
                    return Ok(out);
                }
                b'\\' => {
                    self.pos += 1;
                    if self.pos >= self.bytes.len() {
                        return Err(LangError::RuntimeError(
                            "Unterminated escape in JSON string".into(),
                        ));
                    }
                    let esc = self.bytes[self.pos];
                    self.pos += 1;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\x08'),
                        b'f' => out.push('\x0c'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let cp = self.parse_hex4()?;
                            if (0xD800..=0xDBFF).contains(&cp) {
                                if !self.bytes[self.pos..].starts_with(b"\\u") {
                                    return Err(LangError::RuntimeError(
                                        "Unpaired UTF-16 high surrogate in JSON string".into(),
                                    ));
                                }
                                self.pos += 2;
                                let low = self.parse_hex4()?;
                                if !(0xDC00..=0xDFFF).contains(&low) {
                                    return Err(LangError::RuntimeError(
                                        "Invalid UTF-16 low surrogate in JSON string".into(),
                                    ));
                                }
                                let combined = 0x10000
                                    + (((cp as u32 - 0xD800) << 10) | (low as u32 - 0xDC00));
                                let ch = char::from_u32(combined).ok_or_else(|| {
                                    LangError::RuntimeError("Invalid Unicode codepoint".into())
                                })?;
                                out.push(ch);
                            } else {
                                let ch = char::from_u32(cp as u32).ok_or_else(|| {
                                    LangError::RuntimeError("Invalid Unicode codepoint".into())
                                })?;
                                out.push(ch);
                            }
                        }
                        other => {
                            return Err(LangError::RuntimeError(format!(
                                "Invalid JSON escape `\\{}`",
                                other as char
                            )));
                        }
                    }
                }
                0x00..=0x1F => {
                    return Err(LangError::RuntimeError(
                        "Unescaped control character in JSON string".into(),
                    ));
                }
                _ => {
                    let rest = std::str::from_utf8(&self.bytes[self.pos..]).map_err(|e| {
                        LangError::RuntimeError(format!("Invalid UTF-8 in JSON string: {e}"))
                    })?;
                    let ch = rest.chars().next().unwrap();
                    out.push(ch);
                    self.pos += ch.len_utf8();
                }
            }
        }
        Err(LangError::RuntimeError("Unterminated JSON string".into()))
    }

    fn parse_hex4(&mut self) -> Result<u16, LangError> {
        if self.pos + 4 > self.bytes.len() {
            return Err(LangError::RuntimeError("Truncated \\uXXXX escape in JSON".into()));
        }
        let s = std::str::from_utf8(&self.bytes[self.pos..self.pos + 4])
            .map_err(|_| LangError::RuntimeError("Invalid \\uXXXX escape in JSON".into()))?;
        let val = u16::from_str_radix(s, 16)
            .map_err(|_| LangError::RuntimeError("Invalid hex in \\uXXXX escape".into()))?;
        self.pos += 4;
        Ok(val)
    }

    fn parse_number(&mut self) -> Result<Value, LangError> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => self.pos += 1,
            Some(b'1'..=b'9') => {
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => {
                return Err(LangError::RuntimeError(format!(
                    "Invalid JSON number at byte {start}"
                )));
            }
        }
        let mut is_float = false;
        if self.peek() == Some(b'.') {
            is_float = true;
            self.pos += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(LangError::RuntimeError(format!(
                    "Invalid JSON fraction at byte {}",
                    self.pos
                )));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            is_float = true;
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(LangError::RuntimeError(format!(
                    "Invalid JSON exponent at byte {}",
                    self.pos
                )));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }

        let num_str = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| LangError::RuntimeError("Invalid UTF-8 in JSON number".into()))?;
        if !is_float {
            if let Ok(i) = num_str.parse::<i64>() {
                return Ok(Value::Int(i));
            }
        }
        let f = num_str.parse::<f64>().map_err(|e| {
            LangError::RuntimeError(format!("Invalid JSON number `{num_str}`: {e}"))
        })?;
        Ok(Value::Float(f))
    }

    fn parse_array(&mut self, depth: usize) -> Result<Value, LangError> {
        self.pos += 1; // skip '['
        self.skip_ws();
        let mut items = Vec::new();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(Value::List(items));
        }
        loop {
            items.push(self.parse_value(depth + 1)?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Ok(Value::List(items));
                }
                _ => {
                    return Err(LangError::RuntimeError(format!(
                        "Expected `,` or `]` in JSON array at byte {}",
                        self.pos
                    )));
                }
            }
        }
    }

    fn parse_object(&mut self, depth: usize) -> Result<Value, LangError> {
        self.pos += 1; // skip '{'
        self.skip_ws();
        let mut map = BTreeMap::new();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(Value::Map(map));
        }
        loop {
            self.skip_ws();
            if self.peek() != Some(b'"') {
                return Err(LangError::RuntimeError(format!(
                    "Expected string key in JSON object at byte {}",
                    self.pos
                )));
            }
            let key = self.parse_string()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err(LangError::RuntimeError(format!(
                    "Expected `:` in JSON object at byte {}",
                    self.pos
                )));
            }
            self.pos += 1;
            let val = self.parse_value(depth + 1)?;
            map.insert(key, val);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(Value::Map(map));
                }
                _ => {
                    return Err(LangError::RuntimeError(format!(
                        "Expected `,` or `}}` in JSON object at byte {}",
                        self.pos
                    )));
                }
            }
        }
    }
}
