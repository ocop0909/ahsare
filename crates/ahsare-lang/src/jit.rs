//! In-process Cranelift JIT for integer/boolean Ahsare programs (`ahsare run --jit`).
//!
//! The JIT compiles the integer/bool subset (the programs the statically typed C99 backend
//! accepts, plus a few more that it hands to the dynamic runtime) straight to machine code in
//! memory and runs it. It reproduces the *interpreter's* observable behaviour exactly:
//!
//! * `print` output, `Return value` of the entry function, error message text, exit status;
//! * checked 64-bit arithmetic (`Integer overflow`, `Division by zero`, `Modulo by zero`);
//! * the shared resource limits of `limits.rs`: call depth 64, 100 000 iterations per loop
//!   execution and the evaluation-nesting limit of 400 (see "Bail-out" below).
//!
//! # Subset
//!
//! `Int` (i64) and `Bool` values; globals, locals, `if`/`elif`/`else`, `while`, `for i in a..b`,
//! `return`, implicit return of a trailing expression, user functions (any arity),
//! `abs`/`min`/`max` on integers, and `print` of integers, booleans and string literals /
//! interpolations of those. Floats, quantities, strings as values, lists, maps, models,
//! views, routes, `try`/`raise`, secrets and standard-library calls are not in the subset:
//! [`jit_run`] reports [`JitOutcome::Unsupported`] and the caller runs the interpreter.
//!
//! # Error protocol
//!
//! Generated code never unwinds. A failing operation stores an error code in the runtime
//! context and returns; every call site checks the flag after the call and returns at once, so
//! the error propagates to the host as a plain return value. Output is buffered in the
//! runtime context and handed back to the caller, exactly like the interpreter's log.
//!
//! # Bail-out
//!
//! The interpreter bounds expression nesting (400 active evaluations across calls). Instead of
//! counting evaluations at run time, every function checks once on entry whether
//! `base + deepest_node_in_body` can exceed the limit, where `base` is the nesting depth at
//! the call site. If it can, the JIT abandons the run (discarding its buffered output) and
//! reports [`JitOutcome::Unsupported`]; the caller then re-runs the program on the
//! interpreter, which produces the exact result. Programs that never get that deep never pay
//! more than one compare per call.

use crate::ast::*;
use crate::checker::check_program;
use crate::lexer::lex;
use crate::parser::parse;
use crate::LangError;
use ahsare_ast::CapabilityMask;
use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{
    types, AbiParam, Block, FuncRef, InstBuilder, MemFlagsData, SigRef, Signature, Value as CValue,
};
use cranelift_codegen::settings::{self, Configurable};
use cranelift_codegen::Context;
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Variable};
use cranelift_jit::{JITBuilder, JITModule};
use cranelift_module::{default_libcall_names, FuncId, Linkage, Module};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::mem::ManuallyDrop;
use std::time::{Duration, Instant};

/// Maximum function-call nesting (the shared profile, `limits.rs`).
const MAX_CALL_DEPTH: i64 = crate::limits::MAX_CALL_DEPTH as i64;
/// Maximum iterations of one loop execution (the shared profile).
const MAX_LOOP_ITERATIONS: i64 = crate::limits::MAX_LOOP_ITERATIONS as i64;
/// Maximum simultaneously active evaluations (the shared profile).
const MAX_EVAL_DEPTH: i64 = crate::limits::MAX_EVAL_DEPTH as i64;
/// Error code used by generated code to abandon the run (see the module docs).
const BAIL_CODE: u64 = u64::MAX;
/// An error code holds the message number in its low half and the source line of the
/// failing statement in its high half (0: not known yet).
const LINE_SHIFT: u8 = 32;
const MSG_MASK: u64 = (1 << LINE_SHIFT) - 1;

/// Result of a completed JIT run.
#[derive(Debug, Clone)]
pub struct JitRun {
    /// Source name the program was compiled from.
    pub filename: String,
    /// Everything the program printed (each `print` ends with a newline).
    pub output: String,
    /// Runtime error that stopped the program, if any. `output` holds what was printed first.
    pub error: Option<LangError>,
    /// Source line of the statement the error came from, as the interpreter reports it.
    pub error_line: Option<usize>,
    /// Rendered non-Unit value returned by the entry function (`ahsare run` prints it as
    /// `Return value: ...`).
    pub return_value: Option<String>,
    /// Time spent analysing the program and generating machine code.
    pub compile_time: Duration,
    /// Time spent running the generated code.
    pub run_time: Duration,
}

/// What [`jit_run`] did with a program.
#[derive(Debug, Clone)]
pub enum JitOutcome {
    /// The program was compiled to machine code and run.
    Executed(JitRun),
    /// The program was not (or could not be completely) run by the JIT; run it on the
    /// interpreter. The text says why.
    Unsupported(String),
}

/// Compiles `source` with Cranelift and runs it in-process.
///
/// Lexing, parsing and the static checks are the interpreter's own, so they fail with the same
/// [`LangError`]. A program outside the JIT subset yields [`JitOutcome::Unsupported`].
pub fn jit_run(source: &str, filename: &str) -> Result<JitOutcome, LangError> {
    crate::error::clear_fault();
    let tokens = lex(source)?;
    let program = parse(&tokens)?;
    check_program(&program).inspect_err(|_| {
        crate::error::note_fault(crate::checker::last_checked_line());
    })?;
    let started = Instant::now();
    let compiled =
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| compile(&program))) {
            Ok(Ok(compiled)) => compiled,
            Ok(Err(Unsup(reason))) => return Ok(JitOutcome::Unsupported(reason)),
            Err(_) => {
                return Ok(JitOutcome::Unsupported(
                    "the JIT compiler failed internally".into(),
                ))
            }
        };
    Ok(compiled.run(filename, started.elapsed()))
}

// ---------------------------------------------------------------------------------------------
// Unsupported-program signalling and the type lattice
// ---------------------------------------------------------------------------------------------

/// Reason a program is outside the JIT subset.
struct Unsup(String);
type R<T> = Result<T, Unsup>;

fn unsup<T>(msg: impl Into<String>) -> R<T> {
    Err(Unsup(msg.into()))
}

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
enum Ty {
    Int,
    Bool,
    Unit,
}

/// Union-find over type variables with `Ty` as the only concrete types.
#[derive(Default)]
struct Tvs {
    parent: Vec<usize>,
    ty: Vec<Option<Ty>>,
}

impl Tvs {
    fn fresh(&mut self) -> usize {
        self.parent.push(self.parent.len());
        self.ty.push(None);
        self.parent.len() - 1
    }

    fn known(&mut self, t: Ty) -> usize {
        let id = self.fresh();
        self.ty[id] = Some(t);
        id
    }

    fn find(&mut self, mut x: usize) -> usize {
        while self.parent[x] != x {
            self.parent[x] = self.parent[self.parent[x]];
            x = self.parent[x];
        }
        x
    }

    fn unify(&mut self, a: usize, b: usize) -> R<()> {
        let (ra, rb) = (self.find(a), self.find(b));
        if ra == rb {
            return Ok(());
        }
        match (self.ty[ra], self.ty[rb]) {
            (Some(x), Some(y)) if x != y => {
                unsup(format!("mixed value types ({x:?} and {y:?}) at one place"))
            }
            (Some(x), _) => {
                self.parent[rb] = ra;
                self.ty[ra] = Some(x);
                Ok(())
            }
            (None, y) => {
                self.parent[ra] = rb;
                self.ty[rb] = y;
                Ok(())
            }
        }
    }

    fn require(&mut self, a: usize, t: Ty) -> R<()> {
        let k = self.known(t);
        self.unify(a, k)
    }

    fn resolve(&mut self, a: usize) -> Option<Ty> {
        let r = self.find(a);
        self.ty[r]
    }
}

// ---------------------------------------------------------------------------------------------
// Phase A: scope resolution and type inference
// ---------------------------------------------------------------------------------------------

struct FnSig {
    params: Vec<usize>,
    ret: usize,
}

/// Types after inference; unconstrained variables default to `Int`.
struct Resolved {
    params: Vec<Vec<Ty>>,
    ret: Vec<Ty>,
    globals: Vec<Ty>,
}

/// Everything code generation needs from inference.
struct Analysis<'p> {
    res: Resolved,
    fn_index: HashMap<&'p str, usize>,
    global_index: HashMap<&'p str, usize>,
}

struct Env {
    scopes: Vec<HashMap<String, usize>>,
    ret: usize,
    caps: CapabilityMask,
    /// Evaluating global initializers: only already initialized globals are visible.
    init: bool,
}

struct Infer<'p> {
    prog: &'p Program,
    tvs: Tvs,
    fn_index: HashMap<&'p str, usize>,
    sigs: Vec<FnSig>,
    global_index: HashMap<&'p str, usize>,
    global_tvs: Vec<usize>,
    initialized: HashSet<&'p str>,
    /// Type variables of variables and parameters (must not be `Unit`).
    value_tvs: Vec<usize>,
    /// Operand types of `==` / `!=` (must not be `Unit`).
    eq_tvs: Vec<usize>,
}

fn ann_type(ann: &TypeAnn) -> R<Ty> {
    match ann {
        TypeAnn::Int64 => Ok(Ty::Int),
        TypeAnn::Bool => Ok(Ty::Bool),
        TypeAnn::Unit => Ok(Ty::Unit),
        other => unsup(format!("type annotation {other:?}")),
    }
}

fn is_builtin_name(name: &str) -> bool {
    matches!(
        name,
        "abs"
            | "min"
            | "max"
            | "even"
            | "odd"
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

impl<'p> Infer<'p> {
    fn new(prog: &'p Program) -> R<Self> {
        let mut tvs = Tvs::default();
        let mut fn_index = HashMap::new();
        let mut sigs = Vec::new();
        for (i, f) in prog.functions.iter().enumerate() {
            if is_builtin_name(&f.name) {
                return unsup(format!("function `{}` shadows a built-in", f.name));
            }
            fn_index.entry(f.name.as_str()).or_insert(i);
            let mut params = Vec::new();
            for p in &f.params {
                let tv = tvs.fresh();
                if let Some(ann) = &p.ty {
                    tvs.require(tv, ann_type(ann)?)?;
                }
                params.push(tv);
            }
            let ret = tvs.fresh();
            if let Some(ann) = &f.return_type {
                tvs.require(ret, ann_type(ann)?)?;
            }
            sigs.push(FnSig { params, ret });
        }
        let mut global_index = HashMap::new();
        let mut global_tvs = Vec::new();
        for g in &prog.globals {
            if !global_index.contains_key(g.name.as_str()) {
                global_index.insert(g.name.as_str(), global_tvs.len());
                global_tvs.push(tvs.fresh());
            }
        }
        Ok(Self {
            prog,
            tvs,
            fn_index,
            sigs,
            global_index,
            global_tvs,
            initialized: HashSet::new(),
            value_tvs: Vec::new(),
            eq_tvs: Vec::new(),
        })
    }

    fn run(mut self) -> R<Analysis<'p>> {
        let prog = self.prog;
        if !prog.views.is_empty() || !prog.routes.is_empty() {
            return unsup("`view` / `route` declarations");
        }
        if !prog.models.is_empty() {
            return unsup("`model` declarations");
        }
        // Global initializers run in source order; only earlier globals are visible.
        for g in &prog.globals {
            let mut env = Env {
                scopes: Vec::new(),
                ret: self.tvs.fresh(),
                caps: CapabilityMask(!0),
                init: true,
            };
            let tv = self.expr(&g.init, &mut env)?;
            if let Some(ann) = &g.ty {
                let t = ann_type(ann)?;
                self.tvs.require(tv, t)?;
            }
            let gi = self.global_index[g.name.as_str()];
            let gtv = self.global_tvs[gi];
            self.tvs.unify(gtv, tv)?;
            self.initialized.insert(g.name.as_str());
        }
        for &tv in &self.global_tvs.clone() {
            self.value_tvs.push(tv);
        }
        for (i, f) in prog.functions.iter().enumerate() {
            let sig_params = self.sigs[i].params.clone();
            let ret = self.sigs[i].ret;
            let mut frame = HashMap::new();
            for (p, &tv) in f.params.iter().zip(&sig_params) {
                frame.insert(p.name.clone(), tv);
                self.value_tvs.push(tv);
            }
            let mut env = Env {
                scopes: vec![frame],
                ret,
                caps: f.capabilities,
                init: false,
            };
            self.stmts(&f.body, &mut env, true)?;
        }
        let top_ret = self.tvs.fresh();
        let mut env = Env {
            scopes: vec![HashMap::new()],
            ret: top_ret,
            caps: CapabilityMask(!0),
            init: false,
        };
        self.stmts(&prog.top_stmts, &mut env, false)?;

        for tv in self
            .value_tvs
            .clone()
            .into_iter()
            .chain(self.eq_tvs.clone())
        {
            if self.tvs.resolve(tv) == Some(Ty::Unit) {
                return unsup("a Unit value stored in a variable, parameter or compared");
            }
        }
        let resolve = |tvs: &mut Tvs, tv: usize| tvs.resolve(tv).unwrap_or(Ty::Int);
        let mut params = Vec::new();
        let mut ret = Vec::new();
        for sig in &self.sigs {
            params.push(
                sig.params
                    .iter()
                    .map(|&p| resolve(&mut self.tvs, p))
                    .collect(),
            );
            ret.push(resolve(&mut self.tvs, sig.ret));
        }
        let globals = self
            .global_tvs
            .iter()
            .map(|&g| resolve(&mut self.tvs, g))
            .collect();
        Ok(Analysis {
            res: Resolved {
                params,
                ret,
                globals,
            },
            fn_index: self.fn_index,
            global_index: self.global_index,
        })
    }

    fn lookup(&self, env: &Env, name: &str) -> R<usize> {
        for scope in env.scopes.iter().rev() {
            if let Some(&tv) = scope.get(name) {
                return Ok(tv);
            }
        }
        if let Some(&gi) = self.global_index.get(name) {
            if !env.init || self.initialized.contains(name) {
                return Ok(self.global_tvs[gi]);
            }
        }
        unsup(format!("name `{name}` is not a known variable here"))
    }

    fn stmts(&mut self, list: &'p [Stmt], env: &mut Env, tail: bool) -> R<()> {
        if list.is_empty() && tail {
            return self.tvs.require(env.ret, Ty::Unit);
        }
        for (i, s) in list.iter().enumerate() {
            let last = tail && i + 1 == list.len();
            self.stmt(s, env, last)?;
        }
        Ok(())
    }

    fn scoped(&mut self, list: &'p [Stmt], env: &mut Env, tail: bool) -> R<()> {
        env.scopes.push(HashMap::new());
        let r = self.stmts(list, env, tail);
        env.scopes.pop();
        r
    }

    fn stmt(&mut self, s: &'p Stmt, env: &mut Env, last: bool) -> R<()> {
        match s {
            Stmt::Let {
                name, ty, value, ..
            } => {
                let tv = self.expr(value, env)?;
                if let Some(ann) = ty {
                    self.tvs.require(tv, ann_type(ann)?)?;
                }
                self.value_tvs.push(tv);
                if let Some(scope) = env.scopes.last_mut() {
                    scope.insert(name.clone(), tv);
                } else {
                    return unsup("`let` outside any scope");
                }
            }
            Stmt::Assign { name, value, .. } => {
                let tv = self.expr(value, env)?;
                let target = self.lookup(env, name)?;
                self.tvs.unify(target, tv)?;
            }
            Stmt::CompoundAssign { name, value, .. } => {
                let tv = self.expr(value, env)?;
                self.tvs.require(tv, Ty::Int)?;
                let target = self.lookup(env, name)?;
                self.tvs.require(target, Ty::Int)?;
            }
            Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                let c = self.expr(cond, env)?;
                self.tvs.require(c, Ty::Bool)?;
                self.scoped(then_body, env, last)?;
                self.scoped(else_body, env, last)?;
                return Ok(());
            }
            Stmt::While { cond, body, .. } => {
                let c = self.expr(cond, env)?;
                self.tvs.require(c, Ty::Bool)?;
                self.scoped(body, env, false)?;
            }
            Stmt::For {
                var, iter, body, ..
            } => {
                let Expr::Range { start, end, .. } = iter else {
                    return unsup("`for` over something other than an integer range");
                };
                for e in [start, end] {
                    let t = self.expr(e, env)?;
                    self.tvs.require(t, Ty::Int)?;
                }
                let int = self.tvs.known(Ty::Int);
                let mut frame = HashMap::new();
                frame.insert(var.clone(), int);
                env.scopes.push(frame);
                let r = self.stmts(body, env, false);
                env.scopes.pop();
                r?;
            }
            Stmt::Return { value, .. } => {
                let tv = match value {
                    Some(e) => self.expr(e, env)?,
                    None => self.tvs.known(Ty::Unit),
                };
                self.tvs.unify(env.ret, tv)?;
                return Ok(());
            }
            Stmt::Expr { expr, .. } => {
                let tv = if let Expr::Print { args, .. } = expr {
                    self.print(args, env)?
                } else {
                    self.expr(expr, env)?
                };
                if last {
                    self.tvs.unify(env.ret, tv)?;
                }
                return Ok(());
            }
            Stmt::IndexAssign { .. } | Stmt::FieldAssign { .. } => {
                return unsup("list, map or model mutation");
            }
            Stmt::Break { .. } | Stmt::Continue { .. } => return Ok(()),
            Stmt::Try { .. } | Stmt::Raise { .. } => return unsup("`try` / `raise`"),
        }
        if last {
            self.tvs.require(env.ret, Ty::Unit)?;
        }
        Ok(())
    }

    fn print(&mut self, args: &'p [Expr], env: &mut Env) -> R<usize> {
        for a in args {
            match a {
                Expr::StrLit(..) => {}
                Expr::StrInterp(parts, _) => {
                    for p in parts {
                        if let InterpPart::Expr(e) = p {
                            self.expr(e, env)?;
                        }
                    }
                }
                other => {
                    self.expr(other, env)?;
                }
            }
        }
        Ok(self.tvs.known(Ty::Unit))
    }

    fn expr(&mut self, e: &'p Expr, env: &mut Env) -> R<usize> {
        match e {
            Expr::IntLit(..) => Ok(self.tvs.known(Ty::Int)),
            Expr::BoolLit(..) => Ok(self.tvs.known(Ty::Bool)),
            Expr::Var(name, _) => self.lookup(env, name),
            Expr::Unary { op, expr, .. } => {
                let t = self.expr(expr, env)?;
                let want = match op {
                    UnaryOp::Neg => Ty::Int,
                    UnaryOp::Not => Ty::Bool,
                };
                self.tvs.require(t, want)?;
                Ok(t)
            }
            Expr::Binary {
                op, left, right, ..
            } => {
                let l = self.expr(left, env)?;
                let r = self.expr(right, env)?;
                match op {
                    BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem => {
                        self.tvs.require(l, Ty::Int)?;
                        self.tvs.require(r, Ty::Int)?;
                        Ok(self.tvs.known(Ty::Int))
                    }
                    BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                        self.tvs.require(l, Ty::Int)?;
                        self.tvs.require(r, Ty::Int)?;
                        Ok(self.tvs.known(Ty::Bool))
                    }
                    BinOp::Eq | BinOp::Ne => {
                        self.tvs.unify(l, r)?;
                        self.eq_tvs.push(l);
                        Ok(self.tvs.known(Ty::Bool))
                    }
                    BinOp::And | BinOp::Or => {
                        self.tvs.require(l, Ty::Bool)?;
                        self.tvs.require(r, Ty::Bool)?;
                        Ok(self.tvs.known(Ty::Bool))
                    }
                }
            }
            Expr::Cond {
                cond,
                then_expr,
                else_expr,
                ..
            } => {
                let c = self.expr(cond, env)?;
                self.tvs.require(c, Ty::Bool)?;
                let t = self.expr(then_expr, env)?;
                let f = self.expr(else_expr, env)?;
                self.tvs.unify(t, f)?;
                Ok(t)
            }
            Expr::Call { name, args, .. } => self.call(name, args, env),
            Expr::StrLit(..) | Expr::StrInterp(..) => {
                unsup("a string used as a value (only `print` arguments may be strings)")
            }
            Expr::Print { .. } => unsup("`print` used inside an expression"),
            Expr::FloatLit(..) | Expr::QtyLit { .. } => unsup("floating-point or quantity values"),
            Expr::Secret { .. } => unsup("`secret` values"),
            Expr::UnitLit(_) => unsup("the unit literal `()`"),
            Expr::ListLit(..) | Expr::ListComp { .. } | Expr::Index { .. } => {
                unsup("lists and indexing")
            }
            Expr::MapLit(..) => unsup("maps"),
            Expr::Range { .. } => unsup("range values outside `for` loops"),
            Expr::FieldAccess { .. } | Expr::ModelInit { .. } => unsup("`model` structs"),
            Expr::MethodCall { method, .. } => unsup(format!("method call `.{method}()`")),
        }
    }

    fn call(&mut self, name: &'p str, args: &'p [Expr], env: &mut Env) -> R<usize> {
        let mut arg_tvs = Vec::with_capacity(args.len());
        for a in args {
            arg_tvs.push(self.expr(a, env)?);
        }
        match name {
            "abs" if args.len() == 1 => {
                self.tvs.require(arg_tvs[0], Ty::Int)?;
                return Ok(self.tvs.known(Ty::Int));
            }
            "min" | "max" if args.len() == 2 => {
                for &a in &arg_tvs {
                    self.tvs.require(a, Ty::Int)?;
                }
                return Ok(self.tvs.known(Ty::Int));
            }
            "even" | "odd" if args.len() == 1 => {
                self.tvs.require(arg_tvs[0], Ty::Int)?;
                return Ok(self.tvs.known(Ty::Bool));
            }
            _ => {}
        }
        let Some(&fi) = self.fn_index.get(name) else {
            return unsup(format!("call to `{name}`, which is not a user function"));
        };
        if env.init {
            return unsup("a function call in a global initializer");
        }
        let callee = &self.prog.functions[fi];
        if args.len() != callee.params.len() {
            return unsup(format!(
                "call to `{name}` with the wrong number of arguments"
            ));
        }
        if !callee.capabilities.missing_from(env.caps).is_pure() {
            return unsup(format!(
                "call to `{name}` needs capabilities the caller lacks"
            ));
        }
        let params = self.sigs[fi].params.clone();
        for (&a, &p) in arg_tvs.iter().zip(&params) {
            self.tvs.unify(a, p)?;
        }
        Ok(self.sigs[fi].ret)
    }
}

// ---------------------------------------------------------------------------------------------
// Evaluation-nesting bound (mirrors the interpreter's `enter_eval` accounting)
// ---------------------------------------------------------------------------------------------

/// Deepest active-evaluation count reachable in `stmts` evaluated below `rel` active nodes.
fn depth_stmts(stmts: &[Stmt], rel: i64) -> i64 {
    stmts
        .iter()
        .map(|s| depth_stmt(s, rel + 1))
        .max()
        .unwrap_or(rel)
}

/// `rel` is the depth of the statement node itself.
fn depth_stmt(s: &Stmt, rel: i64) -> i64 {
    let child = rel + 1;
    match s {
        Stmt::Let { value, .. }
        | Stmt::Assign { value, .. }
        | Stmt::CompoundAssign { value, .. } => depth_expr(value, child),
        Stmt::If {
            cond,
            then_body,
            else_body,
            ..
        } => depth_expr(cond, child)
            .max(depth_stmts(then_body, rel))
            .max(depth_stmts(else_body, rel)),
        Stmt::While { cond, body, .. } => depth_expr(cond, child).max(depth_stmts(body, rel)),
        Stmt::For { iter, body, .. } => {
            let bounds = match iter {
                Expr::Range { start, end, .. } => {
                    depth_expr(start, child).max(depth_expr(end, child))
                }
                other => depth_expr(other, child),
            };
            bounds.max(depth_stmts(body, rel))
        }
        Stmt::Return { value, .. } => value.as_ref().map_or(rel, |v| depth_expr(v, child)),
        Stmt::Expr { expr, .. } => depth_expr(expr, child),
        _ => rel,
    }
}

/// `rel` is the depth of the expression node itself.
fn depth_expr(e: &Expr, rel: i64) -> i64 {
    let child = rel + 1;
    match e {
        Expr::Unary { expr, .. } | Expr::Secret { expr, .. } => depth_expr(expr, child),
        Expr::Binary { left, right, .. } => depth_expr(left, child).max(depth_expr(right, child)),
        Expr::Call { args, .. } | Expr::Print { args, .. } => args
            .iter()
            .map(|a| depth_expr(a, child))
            .max()
            .unwrap_or(rel),
        Expr::Cond {
            cond,
            then_expr,
            else_expr,
            ..
        } => depth_expr(cond, child)
            .max(depth_expr(then_expr, child))
            .max(depth_expr(else_expr, child)),
        Expr::StrInterp(parts, _) => parts
            .iter()
            .filter_map(|p| match p {
                InterpPart::Expr(inner) => Some(depth_expr(inner, child)),
                InterpPart::Lit(_) => None,
            })
            .max()
            .unwrap_or(rel),
        _ => rel,
    }
}

// ---------------------------------------------------------------------------------------------
// Runtime context and host callbacks
// ---------------------------------------------------------------------------------------------

/// State shared between generated code and the host. `err` must stay the first field: generated
/// code stores error codes at offset 0.
#[repr(C)]
struct RtCtx {
    err: u64,
    out: Vec<u8>,
}

extern "C" fn rt_write_str(ctx: *mut RtCtx, ptr: *const u8, len: usize) {
    // SAFETY: `ctx` is the live context created by `Compiled::run`; `ptr`/`len` describe a
    // literal owned by the `Compiled` program.
    unsafe {
        let ctx = &mut *ctx;
        ctx.out
            .extend_from_slice(std::slice::from_raw_parts(ptr, len));
    }
}

extern "C" fn rt_write_int(ctx: *mut RtCtx, value: i64) {
    // SAFETY: see `rt_write_str`.
    unsafe {
        let ctx = &mut *ctx;
        ctx.out.extend_from_slice(value.to_string().as_bytes());
    }
}

extern "C" fn rt_write_bool(ctx: *mut RtCtx, value: i64) {
    // SAFETY: see `rt_write_str`.
    unsafe {
        let ctx = &mut *ctx;
        ctx.out
            .extend_from_slice(if value != 0 { b"true" } else { b"false" });
    }
}

// ---------------------------------------------------------------------------------------------
// Phase B: code generation
// ---------------------------------------------------------------------------------------------

#[derive(Copy, Clone)]
struct Val {
    v: CValue,
    ty: Ty,
    /// Compile-time constant value, when known.
    k: Option<i64>,
}

#[derive(Copy, Clone)]
enum Slot {
    Local(Variable, Ty),
    Global(usize, Ty),
}

/// Data shared by all function bodies of one program.
struct Shared<'p> {
    prog: &'p Program,
    res: Resolved,
    fn_index: HashMap<&'p str, usize>,
    global_index: HashMap<&'p str, usize>,
    ctx_addr: i64,
    globals_addr: i64,
    write_str: i64,
    write_int: i64,
    write_bool: i64,
    msgs: RefCell<Vec<String>>,
    lits: RefCell<Vec<Box<[u8]>>>,
}

impl Shared<'_> {
    fn msg(&self, text: &str) -> u64 {
        let mut msgs = self.msgs.borrow_mut();
        if let Some(i) = msgs.iter().position(|m| m == text) {
            return i as u64 + 1;
        }
        msgs.push(text.to_string());
        msgs.len() as u64
    }
}

enum Piece {
    Lit(Vec<u8>),
    Int(CValue),
    Bool(CValue),
}

/// Which body a [`Gen`] is generating.
#[derive(Copy, Clone)]
enum Body {
    /// Global initializers followed by the top-level statements.
    Init,
    /// The user function with this index.
    User(usize),
}

struct Gen<'a, 'p, 'f> {
    sh: &'a Shared<'p>,
    b: FunctionBuilder<'f>,
    frontend: cranelift_codegen::isa::TargetFrontendConfig,
    func_refs: Vec<FuncRef>,
    sig_str: SigRef,
    sig_int: SigRef,
    scopes: Vec<HashMap<String, Slot>>,
    next_var: usize,
    rel: i64,
    max_rel: i64,
    /// Return type of the function being generated (`None` for the init body).
    ret: Option<Ty>,
    base: CValue,
    depth: CValue,
    fail_blocks: Vec<(u64, Block)>,
    /// Blocks that hand a callee's error to the caller, one per source line with a call.
    prop_blocks: Vec<(usize, Block)>,
    /// Source line of the statement being generated (0 before the first one).
    line: usize,
    /// The current block already ends in a terminator.
    terminated: bool,
    /// Enclosing loops, innermost last: the blocks `continue` and `break` jump to.
    loops: Vec<(Block, Block)>,
}

impl<'a, 'p, 'f> Gen<'a, 'p, 'f> {
    // ----- small helpers -----

    fn iconst(&mut self, n: i64) -> CValue {
        self.b.ins().iconst(types::I64, n)
    }

    fn new_var(&mut self) -> Variable {
        self.next_var += 1;
        self.b.declare_var(types::I64)
    }

    fn enter(&mut self) {
        self.rel += 1;
        self.max_rel = self.max_rel.max(self.rel);
    }

    fn leave(&mut self) {
        self.rel -= 1;
    }

    fn fail_block(&mut self, msg: u64) -> Block {
        if let Some(&(_, b)) = self.fail_blocks.iter().find(|(m, _)| *m == msg) {
            return b;
        }
        let b = self.b.create_block();
        self.b.set_cold_block(b);
        self.fail_blocks.push((msg, b));
        b
    }

    fn prop_block(&mut self) -> Block {
        let line = self.line;
        if let Some(&(_, b)) = self.prop_blocks.iter().find(|(l, _)| *l == line) {
            return b;
        }
        let b = self.b.create_block();
        self.b.set_cold_block(b);
        self.prop_blocks.push((line, b));
        b
    }

    /// Continues in a fresh block unless `fail_cond` (non-zero) holds, in which case the run
    /// stops with message `msg`.
    fn fail_if(&mut self, fail_cond: CValue, msg: u64) {
        let fail = self.fail_block(msg);
        let ok = self.b.create_block();
        self.b.ins().brif(fail_cond, fail, &[], ok, &[]);
        self.b.switch_to_block(ok);
    }

    /// Stops with `text`, reported at the statement being generated.
    fn fail_if_msg(&mut self, fail_cond: CValue, text: &str) {
        let msg = self.sh.msg(text) | ((self.line as u64) << LINE_SHIFT);
        self.fail_if(fail_cond, msg);
    }

    /// After a call: propagate a pending error to the caller.
    fn check_err(&mut self) {
        let addr = self.iconst(self.sh.ctx_addr);
        let err = self.b.ins().load(types::I64, trusted(), addr, 0);
        let prop = self.prop_block();
        let ok = self.b.create_block();
        self.b.ins().brif(err, prop, &[], ok, &[]);
        self.b.switch_to_block(ok);
    }

    fn read_slot(&mut self, slot: Slot) -> Val {
        match slot {
            Slot::Local(var, ty) => Val {
                v: self.b.use_var(var),
                ty,
                k: None,
            },
            Slot::Global(gi, ty) => {
                let addr = self.iconst(self.sh.globals_addr + 8 * gi as i64);
                let v = self.b.ins().load(types::I64, trusted(), addr, 0);
                Val { v, ty, k: None }
            }
        }
    }

    fn write_slot(&mut self, slot: Slot, v: CValue) {
        match slot {
            Slot::Local(var, _) => self.b.def_var(var, v),
            Slot::Global(gi, _) => {
                let addr = self.iconst(self.sh.globals_addr + 8 * gi as i64);
                self.b.ins().store(trusted(), v, addr, 0);
            }
        }
    }

    fn lookup(&self, name: &str) -> R<Slot> {
        for scope in self.scopes.iter().rev() {
            if let Some(&slot) = scope.get(name) {
                return Ok(slot);
            }
        }
        if let Some(&gi) = self.sh.global_index.get(name) {
            return Ok(Slot::Global(gi, self.sh.res.globals[gi]));
        }
        unsup(format!("name `{name}` is not a known variable"))
    }

    // ----- function frame -----

    fn finish(mut self, mf: i64) {
        // The body fell off its end: return Unit (zero).
        if !self.terminated {
            let zero = self.iconst(0);
            self.b.ins().return_(&[zero]);
        }
        for (msg, block) in std::mem::take(&mut self.fail_blocks) {
            self.b.switch_to_block(block);
            let addr = self.iconst(self.sh.ctx_addr);
            let code = self.iconst(msg as i64);
            self.b.ins().store(trusted(), code, addr, 0);
            let zero = self.iconst(0);
            self.b.ins().return_(&[zero]);
        }
        for (line, block) in std::mem::take(&mut self.prop_blocks) {
            // An error raised before the callee's first statement (the call-depth check)
            // has no line yet: it belongs to the statement that made the call.
            self.b.switch_to_block(block);
            let addr = self.iconst(self.sh.ctx_addr);
            let err = self.b.ins().load(types::I64, trusted(), addr, 0);
            let known = self.b.ins().ushr_imm_s(err, i64::from(LINE_SHIFT));
            let here = self.b.ins().bor_imm_s(err, (line as i64) << LINE_SHIFT);
            let code = self.b.ins().select(known, err, here);
            self.b.ins().store(trusted(), code, addr, 0);
            let zero = self.iconst(0);
            self.b.ins().return_(&[zero]);
        }
        debug_assert!(
            self.max_rel <= mf,
            "evaluation-depth bound {mf} below generated depth {}",
            self.max_rel
        );
        self.b.seal_all_blocks();
        self.b.finalize(self.frontend);
    }

    // ----- statements -----

    fn stmts(&mut self, list: &'p [Stmt], tail: bool) -> R<()> {
        for (i, s) in list.iter().enumerate() {
            if self.terminated {
                break;
            }
            self.stmt(s, tail && i + 1 == list.len())?;
        }
        Ok(())
    }

    fn scoped(&mut self, list: &'p [Stmt], tail: bool, frame: HashMap<String, Slot>) -> R<()> {
        self.scopes.push(frame);
        let r = self.stmts(list, tail);
        self.scopes.pop();
        r
    }

    fn stmt(&mut self, s: &'p Stmt, last: bool) -> R<()> {
        self.enter();
        // Code generated for a statement after its nested statements (a loop's step and
        // limit check) belongs to the statement itself again.
        let outer = std::mem::replace(&mut self.line, s.line());
        let r = self.stmt_inner(s, last);
        self.line = outer;
        self.leave();
        r
    }

    fn stmt_inner(&mut self, s: &'p Stmt, last: bool) -> R<()> {
        match s {
            Stmt::Let { name, value, .. } => {
                let v = self.expr(value)?;
                if v.ty == Ty::Unit {
                    return unsup("a Unit value stored in a variable");
                }
                let var = self.new_var();
                self.b.def_var(var, v.v);
                if let Some(scope) = self.scopes.last_mut() {
                    scope.insert(name.clone(), Slot::Local(var, v.ty));
                }
            }
            Stmt::Assign { name, value, .. } => {
                let v = self.expr(value)?;
                let slot = self.lookup(name)?;
                let ty = match slot {
                    Slot::Local(_, t) | Slot::Global(_, t) => t,
                };
                if ty != v.ty {
                    return unsup(format!("assignment to `{name}` changes its type"));
                }
                self.write_slot(slot, v.v);
            }
            Stmt::CompoundAssign {
                name, op, value, ..
            } => {
                let rhs = self.expr(value)?;
                let slot = self.lookup(name)?;
                let cur = self.read_slot(slot);
                if cur.ty != Ty::Int || rhs.ty != Ty::Int {
                    return unsup("compound assignment on a non-integer");
                }
                let bin = op.bin_op();
                let r = self.arith(bin, cur, rhs);
                self.write_slot(slot, r.v);
            }
            Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => self.if_stmt(cond, then_body, else_body, last)?,
            Stmt::While { cond, body, .. } => self.while_stmt(cond, body)?,
            Stmt::For {
                var, iter, body, ..
            } => self.for_stmt(var, iter, body)?,
            Stmt::Return { value, .. } => {
                let v = match value {
                    Some(e) => self.expr(e)?,
                    None => Val {
                        v: self.iconst(0),
                        ty: Ty::Unit,
                        k: None,
                    },
                };
                self.emit_return(v)?;
            }
            Stmt::Expr { expr, .. } => {
                let v = if let Expr::Print { args, .. } = expr {
                    self.enter();
                    let r = self.print(args);
                    self.leave();
                    r?
                } else {
                    self.expr(expr)?
                };
                if last && self.ret.is_some() {
                    self.emit_return(v)?;
                }
            }
            Stmt::IndexAssign { .. } | Stmt::FieldAssign { .. } => {
                return unsup("list, map or model mutation")
            }
            Stmt::Break { .. } | Stmt::Continue { .. } => {
                let Some(&(next, exit)) = self.loops.last() else {
                    return unsup("`break` / `continue` outside a loop");
                };
                let target = if matches!(s, Stmt::Break { .. }) {
                    exit
                } else {
                    next
                };
                self.b.ins().jump(target, &[]);
                self.terminated = true;
            }
            Stmt::Try { .. } | Stmt::Raise { .. } => return unsup("`try` / `raise`"),
        }
        Ok(())
    }

    fn emit_return(&mut self, v: Val) -> R<()> {
        if let Some(ret) = self.ret {
            if ret != v.ty {
                return unsup("a function returns values of different types");
            }
        }
        self.b.ins().return_(&[v.v]);
        self.terminated = true;
        Ok(())
    }

    fn if_stmt(
        &mut self,
        cond: &'p Expr,
        then_body: &'p [Stmt],
        else_body: &'p [Stmt],
        last: bool,
    ) -> R<()> {
        let c = self.cond(cond)?;
        let then_b = self.b.create_block();
        let else_b = self.b.create_block();
        self.b.ins().brif(c, then_b, &[], else_b, &[]);
        let mut merge: Option<Block> = None;
        for (blk, body) in [(then_b, then_body), (else_b, else_body)] {
            self.b.switch_to_block(blk);
            self.terminated = false;
            self.scoped(body, last, HashMap::new())?;
            if !self.terminated {
                let m = *merge.get_or_insert_with(|| self.b.create_block());
                self.b.ins().jump(m, &[]);
            }
        }
        match merge {
            Some(m) => {
                self.b.switch_to_block(m);
                self.terminated = false;
            }
            None => self.terminated = true,
        }
        Ok(())
    }

    /// Emits the per-iteration limit check shared by all loops.
    fn loop_limit_check(&mut self, count: Variable) {
        let c = self.b.use_var(count);
        let over = self
            .b
            .ins()
            .icmp_imm_s(IntCC::SignedGreaterThanOrEqual, c, MAX_LOOP_ITERATIONS);
        self.fail_if_msg(
            over,
            &format!("Loop iteration limit ({MAX_LOOP_ITERATIONS}) exceeded"),
        );
    }

    fn bump(&mut self, var: Variable) {
        let c = self.b.use_var(var);
        let n = self.b.ins().iadd_imm_s(c, 1);
        self.b.def_var(var, n);
    }

    fn while_stmt(&mut self, cond: &'p Expr, body: &'p [Stmt]) -> R<()> {
        let count = self.new_var();
        let zero = self.iconst(0);
        self.b.def_var(count, zero);
        let header = self.b.create_block();
        let body_b = self.b.create_block();
        let exit = self.b.create_block();
        self.b.ins().jump(header, &[]);
        self.b.switch_to_block(header);
        // As in the interpreter, only an iteration beyond the limit (condition true) fails.
        let c = self.cond(cond)?;
        self.b.ins().brif(c, body_b, &[], exit, &[]);
        self.b.switch_to_block(body_b);
        self.terminated = false;
        self.loop_limit_check(count);
        self.bump(count);
        self.loops.push((header, exit));
        let r = self.scoped(body, false, HashMap::new());
        self.loops.pop();
        r?;
        if !self.terminated {
            self.b.ins().jump(header, &[]);
        }
        self.b.switch_to_block(exit);
        self.terminated = false;
        Ok(())
    }

    fn for_stmt(&mut self, var: &str, iter: &'p Expr, body: &'p [Stmt]) -> R<()> {
        let Expr::Range { start, end, .. } = iter else {
            return unsup("`for` over something other than an integer range");
        };
        let s = self.expr(start)?;
        let e = self.expr(end)?;
        if s.ty != Ty::Int || e.ty != Ty::Int {
            return unsup("non-integer range bounds");
        }
        let curr = self.new_var();
        self.b.def_var(curr, s.v);
        let count = self.new_var();
        let zero = self.iconst(0);
        self.b.def_var(count, zero);
        let header = self.b.create_block();
        let body_b = self.b.create_block();
        let exit = self.b.create_block();
        self.b.ins().jump(header, &[]);
        self.b.switch_to_block(header);
        let c = self.b.use_var(curr);
        let more = self.b.ins().icmp(IntCC::SignedLessThan, c, e.v);
        let check = self.b.create_block();
        self.b.ins().brif(more, check, &[], exit, &[]);
        self.b.switch_to_block(check);
        self.loop_limit_check(count);
        self.b.ins().jump(body_b, &[]);
        self.b.switch_to_block(body_b);
        self.terminated = false;
        self.bump(count);
        let loop_var = self.new_var();
        let cur = self.b.use_var(curr);
        self.b.def_var(loop_var, cur);
        let mut frame = HashMap::new();
        frame.insert(var.to_string(), Slot::Local(loop_var, Ty::Int));
        // `continue` lands on the step, which is also where the body falls through to.
        let step = self.b.create_block();
        self.loops.push((step, exit));
        let r = self.scoped(body, false, frame);
        self.loops.pop();
        r?;
        if !self.terminated {
            self.b.ins().jump(step, &[]);
        }
        self.b.switch_to_block(step);
        self.bump(curr);
        self.b.ins().jump(header, &[]);
        self.b.switch_to_block(exit);
        self.terminated = false;
        Ok(())
    }

    // ----- print -----

    fn print(&mut self, args: &'p [Expr]) -> R<Val> {
        let mut pieces: Vec<Piece> = Vec::new();
        for (i, arg) in args.iter().enumerate() {
            if i > 0 {
                pieces.push(Piece::Lit(b" ".to_vec()));
            }
            self.print_arg(arg, &mut pieces)?;
        }
        pieces.push(Piece::Lit(b"\n".to_vec()));
        // Every argument has been evaluated (and may have failed) before anything is written.
        let mut pending: Vec<u8> = Vec::new();
        for piece in pieces {
            match piece {
                Piece::Lit(bytes) => pending.extend_from_slice(&bytes),
                Piece::Int(v) => {
                    self.flush_lit(&mut pending);
                    let ctx = self.iconst(self.sh.ctx_addr);
                    let f = self.iconst(self.sh.write_int);
                    self.b.ins().call_indirect(self.sig_int, f, &[ctx, v]);
                }
                Piece::Bool(v) => {
                    self.flush_lit(&mut pending);
                    let ctx = self.iconst(self.sh.ctx_addr);
                    let f = self.iconst(self.sh.write_bool);
                    self.b.ins().call_indirect(self.sig_int, f, &[ctx, v]);
                }
            }
        }
        self.flush_lit(&mut pending);
        Ok(Val {
            v: self.iconst(0),
            ty: Ty::Unit,
            k: None,
        })
    }

    fn flush_lit(&mut self, pending: &mut Vec<u8>) {
        if pending.is_empty() {
            return;
        }
        let boxed: Box<[u8]> = std::mem::take(pending).into_boxed_slice();
        let ptr = boxed.as_ptr() as usize as i64;
        let len = boxed.len() as i64;
        self.sh.lits.borrow_mut().push(boxed);
        let ctx = self.iconst(self.sh.ctx_addr);
        let p = self.iconst(ptr);
        let l = self.iconst(len);
        let f = self.iconst(self.sh.write_str);
        self.b.ins().call_indirect(self.sig_str, f, &[ctx, p, l]);
    }

    fn print_arg(&mut self, arg: &'p Expr, pieces: &mut Vec<Piece>) -> R<()> {
        match arg {
            Expr::StrLit(s, _) => {
                // A leaf evaluation still counts toward the nesting depth.
                self.enter();
                self.leave();
                pieces.push(Piece::Lit(s.as_bytes().to_vec()));
            }
            Expr::StrInterp(parts, _) => {
                self.enter();
                for part in parts {
                    match part {
                        InterpPart::Lit(s) => pieces.push(Piece::Lit(s.as_bytes().to_vec())),
                        InterpPart::Expr(inner) => {
                            let v = self.expr(inner)?;
                            pieces.push(Self::piece_of(v));
                        }
                    }
                }
                self.leave();
            }
            other => {
                let v = self.expr(other)?;
                pieces.push(Self::piece_of(v));
            }
        }
        Ok(())
    }

    fn piece_of(v: Val) -> Piece {
        match v.ty {
            Ty::Int => Piece::Int(v.v),
            Ty::Bool => Piece::Bool(v.v),
            Ty::Unit => Piece::Lit(b"()".to_vec()),
        }
    }

    // ----- expressions -----

    /// A condition usable directly as a branch operand (any non-zero value is true).
    fn cond(&mut self, e: &'p Expr) -> R<CValue> {
        if let Expr::Binary {
            op: op @ (BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge),
            left,
            right,
            ..
        } = e
        {
            self.enter();
            let r = self.compare(*op, left, right);
            self.leave();
            return r;
        }
        let v = self.expr(e)?;
        if v.ty != Ty::Bool {
            return unsup("a condition that is not a boolean");
        }
        Ok(v.v)
    }

    fn compare(&mut self, op: BinOp, left: &'p Expr, right: &'p Expr) -> R<CValue> {
        let l = self.expr(left)?;
        let r = self.expr(right)?;
        if l.ty != r.ty || l.ty == Ty::Unit {
            return unsup("comparison of mismatched or Unit values");
        }
        if l.ty == Ty::Bool && !matches!(op, BinOp::Eq | BinOp::Ne) {
            return unsup("ordering comparison of booleans");
        }
        let cc = match op {
            BinOp::Eq => IntCC::Equal,
            BinOp::Ne => IntCC::NotEqual,
            BinOp::Lt => IntCC::SignedLessThan,
            BinOp::Le => IntCC::SignedLessThanOrEqual,
            BinOp::Gt => IntCC::SignedGreaterThan,
            _ => IntCC::SignedGreaterThanOrEqual,
        };
        Ok(self.b.ins().icmp(cc, l.v, r.v))
    }

    fn expr(&mut self, e: &'p Expr) -> R<Val> {
        self.enter();
        let r = self.expr_inner(e);
        self.leave();
        r
    }

    fn expr_inner(&mut self, e: &'p Expr) -> R<Val> {
        match e {
            Expr::IntLit(n, _) => Ok(Val {
                v: self.iconst(*n),
                ty: Ty::Int,
                k: Some(*n),
            }),
            Expr::BoolLit(b, _) => Ok(Val {
                v: self.iconst(i64::from(*b)),
                ty: Ty::Bool,
                k: None,
            }),
            Expr::Var(name, _) => {
                let slot = self.lookup(name)?;
                Ok(self.read_slot(slot))
            }
            Expr::Unary { op, expr, .. } => {
                let v = self.expr(expr)?;
                match op {
                    UnaryOp::Neg => {
                        if v.ty != Ty::Int {
                            return unsup("negation of a non-integer");
                        }
                        Ok(self.negate(v))
                    }
                    UnaryOp::Not => {
                        if v.ty != Ty::Bool {
                            return unsup("`not` of a non-boolean");
                        }
                        let r = self.b.ins().bxor_imm_s(v.v, 1);
                        Ok(Val {
                            v: r,
                            ty: Ty::Bool,
                            k: None,
                        })
                    }
                }
            }
            Expr::Binary {
                op, left, right, ..
            } => self.binary(*op, left, right),
            Expr::Cond {
                cond,
                then_expr,
                else_expr,
                ..
            } => self.cond_expr(cond, then_expr, else_expr),
            Expr::Call { name, args, .. } => self.call(name, args),
            _ => unsup("expression outside the JIT subset"),
        }
    }

    fn binary(&mut self, op: BinOp, left: &'p Expr, right: &'p Expr) -> R<Val> {
        match op {
            BinOp::And | BinOp::Or => {
                let l = self.expr(left)?;
                if l.ty != Ty::Bool {
                    return unsup("`and`/`or` on a non-boolean");
                }
                let rhs_b = self.b.create_block();
                let merge = self.b.create_block();
                let merged = self.b.append_block_param(merge, types::I64);
                // `and` stops on false, `or` stops on true; the stopping value is `l` itself.
                if op == BinOp::And {
                    self.b.ins().brif(l.v, rhs_b, &[], merge, &[l.v.into()]);
                } else {
                    self.b.ins().brif(l.v, merge, &[l.v.into()], rhs_b, &[]);
                }
                self.b.switch_to_block(rhs_b);
                let r = self.expr(right)?;
                if r.ty != Ty::Bool {
                    return unsup("`and`/`or` on a non-boolean");
                }
                self.b.ins().jump(merge, &[r.v.into()]);
                self.b.switch_to_block(merge);
                Ok(Val {
                    v: merged,
                    ty: Ty::Bool,
                    k: None,
                })
            }
            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                let c = self.compare(op, left, right)?;
                let v = self.b.ins().uextend(types::I64, c);
                Ok(Val {
                    v,
                    ty: Ty::Bool,
                    k: None,
                })
            }
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem => {
                let l = self.expr(left)?;
                let r = self.expr(right)?;
                if l.ty != Ty::Int || r.ty != Ty::Int {
                    return unsup("arithmetic on a non-integer");
                }
                Ok(self.arith(op, l, r))
            }
        }
    }

    fn negate(&mut self, v: Val) -> Val {
        if let Some(k) = v.k {
            if let Some(n) = k.checked_neg() {
                return Val {
                    v: self.iconst(n),
                    ty: Ty::Int,
                    k: Some(n),
                };
            }
        }
        let zero = self.iconst(0);
        let (r, of) = self.b.ins().ssub_overflow(zero, v.v);
        self.fail_if_msg(of, "Integer overflow on negation");
        Val {
            v: r,
            ty: Ty::Int,
            k: None,
        }
    }

    fn arith(&mut self, op: BinOp, l: Val, r: Val) -> Val {
        let int = |v: CValue| Val {
            v,
            ty: Ty::Int,
            k: None,
        };
        match op {
            BinOp::Add | BinOp::Sub | BinOp::Mul => {
                let (v, of) = match op {
                    BinOp::Add => self.b.ins().sadd_overflow(l.v, r.v),
                    BinOp::Sub => self.b.ins().ssub_overflow(l.v, r.v),
                    _ => self.b.ins().smul_overflow(l.v, r.v),
                };
                self.fail_if_msg(of, "Integer overflow");
                int(v)
            }
            _ => int(self.div_rem(op == BinOp::Rem, l, r)),
        }
    }

    fn div_rem(&mut self, is_rem: bool, l: Val, r: Val) -> CValue {
        let op = |g: &mut Self, a: CValue, b: CValue| {
            if is_rem {
                g.b.ins().srem(a, b)
            } else {
                g.b.ins().sdiv(a, b)
            }
        };
        if let Some(k) = r.k {
            if k != 0 && k != -1 {
                return op(self, l.v, r.v);
            }
        }
        let by_zero = self.b.ins().icmp_imm_s(IntCC::Equal, r.v, 0);
        self.fail_if_msg(
            by_zero,
            if is_rem {
                "Modulo by zero"
            } else {
                "Division by zero"
            },
        );
        let minus_one = self.b.create_block();
        let normal = self.b.create_block();
        let merge = self.b.create_block();
        let result = self.b.append_block_param(merge, types::I64);
        let is_m1 = self.b.ins().icmp_imm_s(IntCC::Equal, r.v, -1);
        self.b.ins().brif(is_m1, minus_one, &[], normal, &[]);
        self.b.switch_to_block(normal);
        let q = op(self, l.v, r.v);
        self.b.ins().jump(merge, &[q.into()]);
        // Dividing by -1: only i64::MIN overflows; otherwise the result is -x (or 0).
        self.b.switch_to_block(minus_one);
        let is_min = self.b.ins().icmp_imm_s(IntCC::Equal, l.v, i64::MIN);
        self.fail_if_msg(is_min, "Integer overflow");
        let value = if is_rem {
            self.iconst(0)
        } else {
            self.b.ins().ineg(l.v)
        };
        self.b.ins().jump(merge, &[value.into()]);
        self.b.switch_to_block(merge);
        result
    }

    fn cond_expr(&mut self, cond: &'p Expr, then_expr: &'p Expr, else_expr: &'p Expr) -> R<Val> {
        let c = self.cond(cond)?;
        let then_b = self.b.create_block();
        let else_b = self.b.create_block();
        let merge = self.b.create_block();
        let merged = self.b.append_block_param(merge, types::I64);
        self.b.ins().brif(c, then_b, &[], else_b, &[]);
        self.b.switch_to_block(then_b);
        let t = self.expr(then_expr)?;
        self.b.ins().jump(merge, &[t.v.into()]);
        self.b.switch_to_block(else_b);
        let f = self.expr(else_expr)?;
        self.b.ins().jump(merge, &[f.v.into()]);
        self.b.switch_to_block(merge);
        if t.ty != f.ty {
            return unsup("conditional expression branches of different types");
        }
        Ok(Val {
            v: merged,
            ty: t.ty,
            k: None,
        })
    }

    fn call(&mut self, name: &'p str, args: &'p [Expr]) -> R<Val> {
        let mut vals = Vec::with_capacity(args.len());
        for a in args {
            vals.push(self.expr(a)?);
        }
        let int = |v: CValue| Val {
            v,
            ty: Ty::Int,
            k: None,
        };
        match (name, vals.as_slice()) {
            ("abs", [a]) if a.ty == Ty::Int => {
                let is_min = self.b.ins().icmp_imm_s(IntCC::Equal, a.v, i64::MIN);
                self.fail_if_msg(is_min, "Integer overflow in `abs`");
                let zero = self.iconst(0);
                let neg = self.b.ins().ineg(a.v);
                let is_neg = self.b.ins().icmp(IntCC::SignedLessThan, a.v, zero);
                return Ok(int(self.b.ins().select(is_neg, neg, a.v)));
            }
            ("min" | "max", [a, c]) if a.ty == Ty::Int && c.ty == Ty::Int => {
                // The interpreter returns `a` when `a < b` for `min`, and `b` otherwise;
                // `max` returns `a` unless `a < b`.
                let a_lt_b = self.b.ins().icmp(IntCC::SignedLessThan, a.v, c.v);
                let r = if name == "min" {
                    self.b.ins().select(a_lt_b, a.v, c.v)
                } else {
                    self.b.ins().select(a_lt_b, c.v, a.v)
                };
                return Ok(int(r));
            }
            ("even" | "odd", [a]) if a.ty == Ty::Int => {
                // `srem` keeps the sign of `a`, so an odd negative number leaves -1, not 0.
                let rem = self.b.ins().srem_imm_s(a.v, 2);
                let cc = if name == "even" {
                    IntCC::Equal
                } else {
                    IntCC::NotEqual
                };
                let c = self.b.ins().icmp_imm_s(cc, rem, 0);
                return Ok(Val {
                    v: self.b.ins().uextend(types::I64, c),
                    ty: Ty::Bool,
                    k: None,
                });
            }
            _ => {}
        }
        let Some(&fi) = self.sh.fn_index.get(name) else {
            return unsup(format!("call to `{name}`"));
        };
        let sh = self.sh;
        let res = &sh.res;
        if vals.len() != res.params[fi].len()
            || vals.iter().zip(&res.params[fi]).any(|(v, &t)| v.ty != t)
        {
            return unsup(format!("arguments of `{name}` do not match its parameters"));
        }
        let ret = res.ret[fi];
        // The callee starts below this call node (which is counted in `rel`).
        let base = self.b.ins().iadd_imm_s(self.base, self.rel);
        let depth = self.b.ins().iadd_imm_s(self.depth, 1);
        let mut call_args = vec![base, depth];
        call_args.extend(vals.iter().map(|v| v.v));
        let call = self.b.ins().call(self.func_refs[fi], &call_args);
        let v = self.b.inst_results(call)[0];
        self.check_err();
        Ok(Val {
            v,
            ty: ret,
            k: None,
        })
    }

    // ----- init body -----

    fn init_body(&mut self) -> R<()> {
        for g in &self.sh.prog.globals {
            self.rel = 0;
            let v = self.expr(&g.init)?;
            let gi = self.sh.global_index[g.name.as_str()];
            if v.ty != self.sh.res.globals[gi] {
                return unsup(format!(
                    "global `{}` is initialized with another type",
                    g.name
                ));
            }
            self.write_slot(Slot::Global(gi, v.ty), v.v);
        }
        self.rel = 0;
        self.scopes.push(HashMap::new());
        let r = self.stmts(&self.sh.prog.top_stmts, false);
        self.scopes.pop();
        r
    }
}

// ---------------------------------------------------------------------------------------------
// Driver: compile every function, then run
// ---------------------------------------------------------------------------------------------

/// Heap state generated code points into: the runtime context and the global variables.
struct Mem {
    ctx: *mut RtCtx,
    globals: *mut [i64],
}

impl Mem {
    fn new(globals: usize) -> Self {
        Self {
            ctx: Box::into_raw(Box::new(RtCtx {
                err: 0,
                out: Vec::new(),
            })),
            globals: Box::into_raw(vec![0i64; globals].into_boxed_slice()),
        }
    }
}

impl Drop for Mem {
    fn drop(&mut self) {
        // SAFETY: both pointers come from `Box::into_raw` in `Mem::new` and are freed once;
        // the generated code that referenced them has been released or never ran.
        unsafe {
            drop(Box::from_raw(self.ctx));
            drop(Box::from_raw(self.globals));
        }
    }
}

/// How the host picks the function to run after the top-level code.
struct Entry {
    /// Named entry: `ana` or `main`.
    named: Option<usize>,
    /// First declared function, run when nothing was printed and it takes no parameters.
    first: Option<usize>,
}

/// A fully compiled program, ready to run.
/// Machine code was just written at `code..code + len` and made runnable: the processor's
/// instruction cache must not keep what those bytes held before. Cranelift's JIT relies on
/// `mprotect` for this on Apple's ARM processors, which the system does not promise
/// (its icache support does nothing there); macOS's own call does it. Elsewhere Cranelift
/// already does what is needed (Linux and Windows on ARM; x86 keeps its caches coherent).
pub(crate) fn code_written(code: *const u8, len: usize) {
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        extern "C" {
            fn sys_icache_invalidate(start: *mut std::ffi::c_void, len: usize);
        }
        if !code.is_null() && len > 0 {
            // SAFETY: `code..code + len` is the function the JIT just finalized; the call
            // only drops cached instructions for those addresses.
            unsafe { sys_icache_invalidate(code as *mut std::ffi::c_void, len) };
        }
    }
    let _ = (code, len);
}

struct Compiled<'p> {
    module: ManuallyDrop<JITModule>,
    init: FuncId,
    ids: Vec<FuncId>,
    entry: Entry,
    sh: Shared<'p>,
    mem: Mem,
    /// The size of each function's machine code, for [`code_written`].
    sizes: Vec<(FuncId, usize)>,
}

fn signature(module: &JITModule, nparams: usize) -> Signature {
    let mut sig = module.make_signature();
    // Hidden leading parameters: evaluation-nesting base and call depth.
    for _ in 0..nparams + 2 {
        sig.params.push(AbiParam::new(types::I64));
    }
    sig.returns.push(AbiParam::new(types::I64));
    sig
}

fn compile(prog: &Program) -> R<Compiled<'_>> {
    let Analysis {
        res,
        fn_index,
        global_index,
    } = Infer::new(prog)?.run()?;

    let named = fn_index
        .get("ana")
        .copied()
        .or_else(|| fn_index.get("main").copied());
    if let Some(i) = named {
        if !prog.functions[i].params.is_empty() {
            return unsup("the entry function takes parameters");
        }
    }
    let first = prog
        .functions
        .first()
        .filter(|f| f.params.is_empty() && !crate::desugar::generated_fn(&f.name))
        .map(|_| 0);

    let mut flags = settings::builder();
    for (k, v) in [
        ("opt_level", "speed"),
        ("use_colocated_libcalls", "false"),
        // Host callbacks are called through constant pointers, so no PIC/PLT is needed;
        // cranelift-jit only implements the PLT on x86_64 (aarch64 macOS would panic).
        ("is_pic", "false"),
    ] {
        flags
            .set(k, v)
            .map_err(|e| Unsup(format!("JIT flag `{k}`: {e}")))?;
    }
    let isa = cranelift_native::builder()
        .map_err(|e| Unsup(format!("this host is not supported by the JIT: {e}")))?
        .finish(settings::Flags::new(flags))
        .map_err(|e| Unsup(format!("this host is not supported by the JIT: {e}")))?;
    if isa.pointer_bits() != 64 {
        return unsup("the JIT needs a 64-bit host");
    }
    let mut module = JITModule::new(JITBuilder::with_isa(isa, default_libcall_names()));

    let mem = Mem::new(res.globals.len());
    let init = module
        .declare_function("ahsare_init", Linkage::Local, &signature(&module, 0))
        .map_err(|e| Unsup(format!("declaring the init function: {e}")))?;
    let mut ids = Vec::with_capacity(prog.functions.len());
    for (i, f) in prog.functions.iter().enumerate() {
        let sig = signature(&module, f.params.len());
        let id = module
            .declare_function(&format!("ahsare_fn_{i}"), Linkage::Local, &sig)
            .map_err(|e| Unsup(format!("declaring `{}`: {e}", f.name)))?;
        ids.push(id);
    }
    let sh = Shared {
        prog,
        res,
        fn_index,
        global_index,
        ctx_addr: mem.ctx as usize as i64,
        globals_addr: mem.globals as *mut i64 as usize as i64,
        write_str: rt_write_str as *const () as usize as i64,
        write_int: rt_write_int as *const () as usize as i64,
        write_bool: rt_write_bool as *const () as usize as i64,
        msgs: RefCell::new(Vec::new()),
        lits: RefCell::new(Vec::new()),
    };
    let mut compiled = Compiled {
        module: ManuallyDrop::new(module),
        init,
        ids,
        entry: Entry { named, first },
        sh,
        mem,
        sizes: Vec::new(),
    };
    compiled.generate()?;
    Ok(compiled)
}

impl Compiled<'_> {
    fn generate(&mut self) -> R<()> {
        let mut fctx = FunctionBuilderContext::new();
        let mut cctx = Context::new();
        self.define(Body::Init, self.init, &mut fctx, &mut cctx)?;
        for (i, id) in self.ids.clone().into_iter().enumerate() {
            self.define(Body::User(i), id, &mut fctx, &mut cctx)?;
        }
        self.module
            .finalize_definitions()
            .map_err(|e| Unsup(format!("finalizing machine code: {e}")))?;
        for (id, len) in std::mem::take(&mut self.sizes) {
            code_written(self.module.get_finalized_function(id), len);
        }
        Ok(())
    }

    fn define(
        &mut self,
        body: Body,
        id: FuncId,
        fctx: &mut FunctionBuilderContext,
        cctx: &mut Context,
    ) -> R<()> {
        let prog = self.sh.prog;
        let nparams = match body {
            Body::Init => 0,
            Body::User(i) => prog.functions[i].params.len(),
        };
        cctx.func.signature = signature(&self.module, nparams);
        // On ARM, calls between the program's functions go by the callee's whole address. A
        // call by offset reaches 128 MiB there, and cranelift-jit 0.116 lets an offset of up
        // to 256 MiB through without a word: the call then lands elsewhere. Each function's
        // code is a block of its own memory, and blocks can lie that far apart. (On x86 an
        // offset out of reach stops the compile, and the interpreter runs the program.)
        let func_refs: Vec<FuncRef> = self
            .ids
            .iter()
            .map(|&fid| {
                let fref = self.module.declare_func_in_func(fid, &mut cctx.func);
                if cfg!(target_arch = "aarch64") {
                    cctx.func.dfg.ext_funcs[fref].colocated = false;
                }
                fref
            })
            .collect();
        let mut helper_sig = self.module.make_signature();
        helper_sig.params.push(AbiParam::new(types::I64));
        helper_sig.params.push(AbiParam::new(types::I64));
        let sig_int = cctx.func.import_signature(helper_sig.clone());
        helper_sig.params.push(AbiParam::new(types::I64));
        let sig_str = cctx.func.import_signature(helper_sig);

        let mut b = FunctionBuilder::new(&mut cctx.func, fctx);
        let entry = b.create_block();
        b.append_block_params_for_function_params(entry);
        b.switch_to_block(entry);
        let params: Vec<CValue> = b.block_params(entry).to_vec();
        let (base, depth) = (params[0], params[1]);
        let sh = &self.sh;
        let frontend = self.module.target_config();
        let mut gen = Gen {
            sh,
            b,
            frontend,
            func_refs,
            sig_str,
            sig_int,
            scopes: Vec::new(),
            next_var: 0,
            rel: 0,
            max_rel: 0,
            ret: None,
            base,
            depth,
            fail_blocks: Vec::new(),
            prop_blocks: Vec::new(),
            line: 0,
            terminated: false,
            loops: Vec::new(),
        };
        let mf = match body {
            Body::Init => prog
                .globals
                .iter()
                .map(|g| depth_expr(&g.init, 1))
                .fold(depth_stmts(&prog.top_stmts, 0), i64::max),
            Body::User(i) => {
                let f = &prog.functions[i];
                gen.ret = Some(sh.res.ret[i]);
                let mut frame = HashMap::new();
                for (k, p) in f.params.iter().enumerate() {
                    let var = gen.new_var();
                    gen.b.def_var(var, params[k + 2]);
                    frame.insert(p.name.clone(), Slot::Local(var, sh.res.params[i][k]));
                }
                gen.scopes.push(frame);
                // The interpreter checks the call depth before anything else.
                let msg = sh.msg(&format!(
                    "Maximum call depth ({MAX_CALL_DEPTH}) exceeded calling `{}`",
                    f.name
                ));
                let too_deep =
                    gen.b
                        .ins()
                        .icmp_imm_s(IntCC::SignedGreaterThanOrEqual, depth, MAX_CALL_DEPTH);
                gen.fail_if(too_deep, msg);
                depth_stmts(&f.body, 0)
            }
        };
        // Evaluation nesting that could pass the limit: abandon the run (see module docs).
        let over = gen
            .b
            .ins()
            .icmp_imm_s(IntCC::SignedGreaterThan, base, MAX_EVAL_DEPTH - mf);
        gen.fail_if(over, BAIL_CODE);

        match body {
            Body::Init => gen.init_body()?,
            Body::User(i) => gen.stmts(&prog.functions[i].body, true)?,
        }
        gen.finish(mf);
        crate::stack::define_in_room(&mut self.module, id, cctx)
            .map_err(|e| Unsup(format!("code generation failed: {e}")))?;
        let len = cctx.compiled_code().map_or(0, |c| c.code_buffer().len());
        self.sizes.push((id, len));
        self.module.clear_context(cctx);
        Ok(())
    }

    /// Error code left by generated code (0 when none). Read through the raw pointer each
    /// time: generated code writes it behind the compiler's back.
    fn error_code(&self) -> u64 {
        // SAFETY: `ctx` is a live allocation owned by `self.mem`.
        unsafe { std::ptr::read_volatile(std::ptr::addr_of!((*self.mem.ctx).err)) }
    }

    fn run(&self, filename: &str, compile_time: Duration) -> JitOutcome {
        let started = Instant::now();
        let call = |id: FuncId| -> i64 {
            let ptr = self.module.get_finalized_function(id);
            // SAFETY: the function was generated with the signature `(i64, i64) -> i64`
            // (no user parameters) and the host's default calling convention. It only
            // touches the runtime context and globals owned by `self.mem`.
            let f: extern "C" fn(i64, i64) -> i64 = unsafe { std::mem::transmute(ptr) };
            f(0, 0)
        };
        call(self.init);
        let mut return_value = None;
        if self.error_code() == 0 {
            // Like `ahsare run`: `ana`, else `main`, else the first function when the
            // top-level code printed nothing.
            // SAFETY: no generated code is running; `ctx` is live.
            let printed = unsafe { !(*self.mem.ctx).out.is_empty() };
            let entry = self
                .entry
                .named
                .or_else(|| (!printed).then_some(self.entry.first).flatten());
            if let Some(fi) = entry {
                let raw = call(self.ids[fi]);
                if self.error_code() == 0 {
                    return_value = match self.sh.res.ret[fi] {
                        Ty::Int => Some(raw.to_string()),
                        Ty::Bool => Some(if raw != 0 { "true" } else { "false" }.to_string()),
                        Ty::Unit => None,
                    };
                }
            }
        }
        let run_time = started.elapsed();
        let code = self.error_code();
        if code == BAIL_CODE {
            return JitOutcome::Unsupported(
                "evaluation nesting may exceed the interpreter's limit of 400; \
                 the interpreter decides this program"
                    .into(),
            );
        }
        let error = match code & MSG_MASK {
            0 => None,
            msg => {
                let msgs = self.sh.msgs.borrow();
                let text = usize::try_from(msg - 1)
                    .ok()
                    .and_then(|i| msgs.get(i).cloned())
                    .unwrap_or_else(|| "internal JIT error".to_string());
                Some(LangError::RuntimeError(text))
            }
        };
        let error_line = usize::try_from(code >> LINE_SHIFT)
            .ok()
            .filter(|line| error.is_some() && *line > 0);
        // SAFETY: no generated code is running; `ctx` is live and not otherwise borrowed.
        let output = unsafe { String::from_utf8_lossy(&(*self.mem.ctx).out).into_owned() };
        JitOutcome::Executed(JitRun {
            filename: filename.to_string(),
            output,
            error,
            error_line,
            return_value,
            compile_time,
            run_time,
        })
    }
}

impl Drop for Compiled<'_> {
    fn drop(&mut self) {
        // SAFETY: the module is taken exactly once, and nothing runs its code afterwards.
        unsafe { ManuallyDrop::take(&mut self.module).free_memory() }
    }
}

/// The flags of every load and store: trusted memory.
fn trusted() -> MemFlagsData {
    MemFlagsData::trusted()
}
