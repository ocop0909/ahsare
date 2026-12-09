//! Live state-preserving interpreter, UI renderer, and route dispatcher for Ahsare.

use crate::ast::*;
use crate::checker::check_program;
use crate::lexer::lex;
use crate::lower::{lower_to_binary_ast, program_semantic_hash};
use crate::parser::parse;
use crate::ui::UiNode;
use crate::value::{eval_arith, eval_cmp, eval_neg, eval_not, Value};
use crate::LangError;
use ahsare_ast::{AstModule, NodeHash};
use std::collections::{BTreeMap, HashMap};

const MAX_LOOP_ITERATIONS: usize = 100_000;
const MAX_CALL_DEPTH: usize = 512;

enum ControlFlow {
    Continue(Option<Value>),
    Return(Value),
}

/// Live state-preserving Ahsare interpreter supporting hot reload, interactive UI rendering,
/// route dispatch, and `.ahsr` binary AST lowering.
pub struct AhsareInterpreter {
    program: Program,
    vars: BTreeMap<String, Value>,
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
                globals: Vec::new(),
                functions: Vec::new(),
                views: Vec::new(),
                routes: Vec::new(),
            },
            vars: BTreeMap::new(),
            logs: Vec::new(),
            ui_actions: Vec::new(),
        };

        let mut init_vars = BTreeMap::new();
        for g in &program.globals {
            let mut empty_scopes = Vec::new();
            let val = interp.eval_expr_inner(&g.init, &mut empty_scopes, Some(&init_vars), 0)?;
            init_vars.insert(g.name.clone(), val);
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
        for g in &new_program.globals {
            if let Some(live_val) = self.vars.get(&g.name) {
                next_vars.insert(g.name.clone(), live_val.clone());
            } else {
                let mut empty_scopes = Vec::new();
                let val =
                    self.eval_expr_inner(&g.init, &mut empty_scopes, Some(&next_vars), 0)?;
                next_vars.insert(g.name.clone(), val);
            }
        }

        self.program = new_program;
        self.vars = next_vars;
        self.ui_actions.clear();
        Ok(())
    }

    /// Invokes a top-level Ahsare function by name with the supplied arguments.
    pub fn eval_fn(&mut self, name: &str, args: &[Value]) -> Result<Value, LangError> {
        self.eval_fn_depth(name, args, 0)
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
        let _ = self.exec_stmts(&stmts, &mut scopes, 0)?;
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
        let val = match self.exec_stmts(&route_body, &mut scopes, 0)? {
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

        match self.exec_stmts(&func.body, &mut scopes, depth)? {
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
                    let _ = self.exec_stmt(s, scopes, 0)?;
                }
            }
        }
        Ok(nodes)
    }

    fn exec_stmts(
        &mut self,
        stmts: &[Stmt],
        scopes: &mut Vec<HashMap<String, Value>>,
        depth: usize,
    ) -> Result<ControlFlow, LangError> {
        let mut last_val = None;
        for stmt in stmts {
            match self.exec_stmt(stmt, scopes, depth)? {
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
    ) -> Result<ControlFlow, LangError> {
        match stmt {
            Stmt::Let { name, value, .. } => {
                let val = self.eval_expr(value, scopes, depth)?;
                if let Some(frame) = scopes.last_mut() {
                    frame.insert(name.clone(), val);
                } else {
                    self.vars.insert(name.clone(), val);
                }
                Ok(ControlFlow::Continue(None))
            }
            Stmt::Assign { name, value, .. } => {
                let val = self.eval_expr(value, scopes, depth)?;
                self.assign_var(name, val, scopes)?;
                Ok(ControlFlow::Continue(None))
            }
            Stmt::CompoundAssign {
                name, op, value, ..
            } => {
                let rhs = self.eval_expr(value, scopes, depth)?;
                let lhs = self.lookup_var(name, scopes, None)?;
                let op_str = match op {
                    CompoundOp::AddAssign => "+",
                    CompoundOp::SubAssign => "-",
                };
                let updated = eval_arith(op_str, lhs, rhs)?;
                self.assign_var(name, updated, scopes)?;
                Ok(ControlFlow::Continue(None))
            }
            Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                let c = self.eval_expr(cond, scopes, depth)?.as_bool()?;
                scopes.push(HashMap::new());
                let res = if c {
                    self.exec_stmts(then_body, scopes, depth)?
                } else {
                    self.exec_stmts(else_body, scopes, depth)?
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
                    let c = self.eval_expr(cond, scopes, depth)?.as_bool()?;
                    if !c {
                        break;
                    }
                    iterations += 1;
                    scopes.push(HashMap::new());
                    let cf = self.exec_stmts(body, scopes, depth)?;
                    scopes.pop();
                    if let ControlFlow::Return(v) = cf {
                        return Ok(ControlFlow::Return(v));
                    }
                }
                Ok(ControlFlow::Continue(None))
            }
            Stmt::Return { value, .. } => {
                let val = match value {
                    Some(expr) => self.eval_expr(expr, scopes, depth)?,
                    None => Value::Unit,
                };
                Ok(ControlFlow::Return(val))
            }
            Stmt::Expr { expr, .. } => {
                let val = self.eval_expr(expr, scopes, depth)?;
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
        self.eval_expr_inner(expr, scopes, None, depth)
    }

    fn eval_expr_inner(
        &mut self,
        expr: &Expr,
        scopes: &mut Vec<HashMap<String, Value>>,
        globals_override: Option<&BTreeMap<String, Value>>,
        depth: usize,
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
                            let val =
                                self.eval_expr_inner(inner, scopes, globals_override, depth)?;
                            let s = val.to_observable_string("string interpolation")?;
                            out.push_str(&s);
                        }
                    }
                }
                Ok(Value::Str(out))
            }
            Expr::Var(name, _) => self.lookup_var(name, scopes, globals_override),
            Expr::Unary { op, expr, .. } => {
                let val = self.eval_expr_inner(expr, scopes, globals_override, depth)?;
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
                        .eval_expr_inner(left, scopes, globals_override, depth)?
                        .as_bool()?;
                    if !l {
                        return Ok(Value::Bool(false));
                    }
                    let r = self
                        .eval_expr_inner(right, scopes, globals_override, depth)?
                        .as_bool()?;
                    return Ok(Value::Bool(r));
                }
                if *op == BinOp::Or {
                    let l = self
                        .eval_expr_inner(left, scopes, globals_override, depth)?
                        .as_bool()?;
                    if l {
                        return Ok(Value::Bool(true));
                    }
                    let r = self
                        .eval_expr_inner(right, scopes, globals_override, depth)?
                        .as_bool()?;
                    return Ok(Value::Bool(r));
                }

                let l = self.eval_expr_inner(left, scopes, globals_override, depth)?;
                let r = self.eval_expr_inner(right, scopes, globals_override, depth)?;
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
                let inner = self.eval_expr_inner(expr, scopes, globals_override, depth)?;
                if inner.is_secret() {
                    Ok(inner)
                } else {
                    Ok(Value::Secret(Box::new(inner)))
                }
            }
            Expr::Print { args, .. } => {
                let mut rendered = Vec::with_capacity(args.len());
                for arg in args {
                    let val = self.eval_expr_inner(arg, scopes, globals_override, depth)?;
                    rendered.push(val.to_observable_string("print")?);
                }
                self.logs.push(rendered.join(" "));
                Ok(Value::Unit)
            }
            Expr::Call { name, args, .. } => {
                let mut eval_args = Vec::with_capacity(args.len());
                for arg in args {
                    eval_args.push(self.eval_expr_inner(arg, scopes, globals_override, depth)?);
                }
                self.eval_fn_depth(name, &eval_args, depth + 1)
            }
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
