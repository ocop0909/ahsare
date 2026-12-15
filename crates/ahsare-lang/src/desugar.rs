//! Passes that run on a parsed [`Program`] once the whole file is known: model methods,
//! first-assignment declarations, `a else b` fallbacks, dot calls (`xs.len`, `n.factorial`,
//! `a.gcd(b)`) and value lines that show.

use crate::ast::*;
use crate::stdlib;
use crate::LangError;
use ahsare_ast::CapabilityMask;
use std::collections::{BTreeSet, HashMap, HashSet};

/// Name the parser wraps around a value line; [`resolve_shows`] removes it.
pub(crate) const SHOW_MARK: &str = "__show";

/// Name the parser gives `a else b` (`Call{ELSE_MARK, [a, b]}`); [`lift_fallbacks`] turns it
/// into a call of a generated function.
pub(crate) const ELSE_MARK: &str = "__else";

/// Prefix of the functions generated for `a else b`.
const FALLBACK_FN_PREFIX: &str = "__else_";

/// A method declared inside a `model` block, before it becomes a function.
pub(crate) struct MethodDecl {
    /// The model that declares it.
    pub model: String,
    /// The method as parsed (its parameters exclude the receiver).
    pub decl: FnDecl,
    /// `fn name(...) = value`: returns a value and leaves the record unchanged. Otherwise the
    /// method is a block that updates the record.
    pub is_value: bool,
}

/// Runs every pass, in order.
pub(crate) fn run(program: &mut Program, methods: Vec<MethodDecl>) -> Result<(), LangError> {
    let value_dispatchers = resolve_methods(program, methods)?;
    declare_on_first_assign(program);
    lift_fallbacks(program);
    resolve_properties(program);
    resolve_shows(program, &value_dispatchers);
    Ok(())
}

/// Built-in functions whose result a call line shows (pure library functions). Effects are not
/// here: reading a file and printing it are separate decisions (`print(file_read(p))`).
const SHOWN_BUILTINS: &[&str] = &[
    "abs",
    "min",
    "max",
    "json_encode",
    "json_decode",
    "json_decode_exact",
];

/// Whether `stmts` contain a `return <value>` anywhere (nested blocks included).
fn returns_a_value(stmts: &[Stmt]) -> bool {
    stmts.iter().any(|s| match s {
        Stmt::Return { value, .. } => value.is_some(),
        Stmt::If {
            then_body,
            else_body,
            ..
        } => returns_a_value(then_body) || returns_a_value(else_body),
        Stmt::While { body, .. } | Stmt::For { body, .. } => returns_a_value(body),
        Stmt::Try { body, handler, .. } => returns_a_value(body) || returns_a_value(handler),
        _ => false,
    })
}

/// Functions whose run writes to standard output, directly (a `print` or a value line that
/// prints) or through a function they call. `returns` are the functions that return a value:
/// a value line calling one of them prints its result.
fn output_writers(program: &Program, returns: &HashSet<String>) -> HashSet<String> {
    struct Facts {
        direct: bool,
        callees: HashSet<String>,
        shown_calls: HashSet<String>,
    }
    let mut facts: HashMap<String, Facts> = HashMap::new();
    for func in &program.functions {
        let mut body = func.body.clone();
        let mut direct = false;
        let mut callees = HashSet::new();
        let mut shown_calls = HashSet::new();
        walk_stmts(&mut body, &mut |e| match e {
            Expr::Print { .. } => direct = true,
            Expr::Call { name, args, .. } if name == SHOW_MARK => match args.first() {
                Some(Expr::Call { name: inner, .. }) => {
                    shown_calls.insert(inner.clone());
                    if stdlib::is_stdlib_function(inner) || SHOWN_BUILTINS.contains(&inner.as_str())
                    {
                        direct = true;
                    }
                }
                Some(Expr::MethodCall { method, .. }) => {
                    if !stdlib::is_mutating_list_method(method) {
                        direct = true;
                    }
                }
                Some(_) => direct = true,
                None => {}
            },
            Expr::Call { name, .. } => {
                if matches!(name.as_str(), "print" | "yaz") {
                    direct = true;
                }
                callees.insert(name.clone());
            }
            _ => {}
        });
        facts.insert(
            func.name.clone(),
            Facts {
                direct,
                callees,
                shown_calls,
            },
        );
    }
    let mut writers: HashSet<String> = facts
        .iter()
        .filter(|(_, f)| f.direct)
        .map(|(n, _)| n.clone())
        .collect();
    loop {
        let more: Vec<String> = facts
            .iter()
            .filter(|(n, _)| !writers.contains(*n))
            .filter(|(_, f)| {
                f.callees.iter().any(|c| writers.contains(c))
                    || f.shown_calls.iter().any(|c| returns.contains(c))
            })
            .map(|(n, _)| n.clone())
            .collect();
        if more.is_empty() {
            return writers;
        }
        writers.extend(more);
    }
}

/// Decides for every value line whether it prints. Anything but a call does. So does a call of
/// a pure built-in function or method, or of a value function: one that returns a value
/// (`f(x) = value`, or a block with `return value`) and writes no output of its own. The
/// decision depends on the function's contract, not on the shape of its body, so a
/// behaviour-preserving refactor of the body (adding a local, splitting a line, an early
/// return) never changes what the calling line prints. A call of a procedure (no
/// `return value`, or one that prints), `print`, an effect (files, network, tables) or a list
/// mutation (`push`, `pop`, ...) runs without printing its result.
fn resolve_shows(program: &mut Program, value_dispatchers: &HashSet<String>) {
    let user_fns: HashSet<String> = program.functions.iter().map(|f| f.name.clone()).collect();
    let returns: HashSet<String> = program
        .functions
        .iter()
        .filter(|f| {
            if f.name.starts_with("__m_") {
                // Methods: value methods (`name(..) = value`) compute a value; block methods
                // return the updated record and their calls are assignments.
                matches!(f.body.as_slice(), [Stmt::Return { value: Some(_), .. }])
            } else {
                returns_a_value(&f.body)
            }
        })
        .map(|f| f.name.clone())
        .chain(value_dispatchers.iter().cloned())
        .collect();
    let writers = output_writers(program, &returns);
    let value_fns: HashSet<String> = returns.difference(&writers).cloned().collect();
    let decide = |stmt: &mut Stmt| {
        let Stmt::Expr { expr, line } = stmt else {
            return;
        };
        let Expr::Call { name, args, .. } = expr else {
            return;
        };
        if name != SHOW_MARK || args.len() != 1 {
            return;
        }
        let inner = args.pop().unwrap_or(Expr::UnitLit(*line));
        let shown = match &inner {
            Expr::Call { name, .. } if user_fns.contains(name) => value_fns.contains(name),
            Expr::Call { name, .. } => {
                name != stdlib::UNPACK_FN
                    && (stdlib::is_stdlib_function(name) || SHOWN_BUILTINS.contains(&name.as_str()))
            }
            Expr::MethodCall { method, .. } => !stdlib::is_mutating_list_method(method),
            _ => true,
        };
        *expr = if shown {
            Expr::Print {
                args: vec![inner],
                line: *line,
            }
        } else {
            inner
        };
    };
    walk_program_stmts(program, &mut { decide });
}

/// Applies `f` to every statement of the program (functions, routes and the script), outer
/// statements before the blocks they contain.
fn walk_program_stmts(program: &mut Program, f: &mut dyn FnMut(&mut Stmt)) {
    fn walk(stmts: &mut [Stmt], f: &mut dyn FnMut(&mut Stmt)) {
        for s in stmts {
            f(s);
            match s {
                Stmt::If {
                    then_body,
                    else_body,
                    ..
                } => {
                    walk(then_body, f);
                    walk(else_body, f);
                }
                Stmt::While { body, .. } | Stmt::For { body, .. } => walk(body, f),
                Stmt::Try { body, handler, .. } => {
                    walk(body, f);
                    walk(handler, f);
                }
                _ => {}
            }
        }
    }
    for func in &mut program.functions {
        walk(&mut func.body, f);
    }
    for r in &mut program.routes {
        walk(&mut r.body, f);
    }
    walk(&mut program.top_stmts, f);
}

/// Built-in functions that `x.name` (no parentheses) calls as `name(x)`.
const PROPERTY_FUNCTIONS: &[&str] = &[
    "len",
    "sum",
    "sorted",
    "reversed",
    "int",
    "float",
    "str",
    "counts",
    "abs",
    "min",
    "max",
    "any",
    "all",
    "enumerate",
    "even",
    "odd",
    "digits",
    "csv",
];

/// Methods that `x.name` (no parentheses) calls as `x.name()`.
const PROPERTY_METHODS: &[&str] = &[
    "upper", "lower", "trim", "split", "lines", "chars", "keys", "values", "items",
];

/// Methods of the built-in types (lists, strings, maps). `x.name(...)` with one of these
/// names always calls the method, even when a function of that name exists.
const BUILTIN_METHODS: &[&str] = &[
    "append",
    "binary_search",
    "chars",
    "contains",
    "count",
    "ends_with",
    "endswith",
    "find",
    "get",
    "index",
    "insert",
    "items",
    "join",
    "keys",
    "len",
    "lines",
    "lower",
    "pop",
    "push",
    "remove",
    "repeat",
    "replace",
    "reverse",
    "slice",
    "sort",
    "split",
    "starts_with",
    "startswith",
    "trim",
    "upper",
    "values",
];

/// Rewrites dot calls into ordinary calls:
/// - `x.len`, `text.upper` and the other paren-less calls of [`PROPERTY_FUNCTIONS`] and
///   [`PROPERTY_METHODS`];
/// - `x.f` and `x.f(a, b)` for a function `f` of the program, and `x.f(a)` for a built-in
///   function `f` that is not a method, as `f(x)` / `f(x, a, b)`.
///
/// A model field of the same name wins: then `x.name` stays a field access everywhere in the
/// program.
fn resolve_properties(program: &mut Program) {
    let fields: HashSet<String> = program
        .models
        .iter()
        .flat_map(|m| m.fields.iter().map(|f| f.name.clone()))
        .collect();
    let user_fns: HashSet<String> = program
        .functions
        .iter()
        .map(|f| f.name.clone())
        .filter(|n| !n.starts_with("__"))
        .collect();
    let mut rewrite = |e: &mut Expr| {
        if let Expr::MethodCall {
            target,
            method,
            args,
            line,
        } = e
        {
            let name = method.as_str();
            let callable = user_fns.contains(name)
                || (stdlib::is_stdlib_function(name) && !name.starts_with("__"));
            if callable && !BUILTIN_METHODS.contains(&name) && !fields.contains(name) {
                let line = *line;
                let name = std::mem::take(method);
                let mut all = vec![std::mem::replace(target.as_mut(), Expr::UnitLit(line))];
                all.append(args);
                *e = Expr::Call {
                    name,
                    args: all,
                    line,
                };
            }
            return;
        }
        let Expr::FieldAccess {
            target,
            field,
            line,
        } = e
        else {
            return;
        };
        if fields.contains(field.as_str()) {
            return;
        }
        let line = *line;
        if PROPERTY_FUNCTIONS.contains(&field.as_str()) || user_fns.contains(field.as_str()) {
            let name = std::mem::take(field);
            let arg = std::mem::replace(target.as_mut(), Expr::UnitLit(line));
            *e = Expr::Call {
                name,
                args: vec![arg],
                line,
            };
        } else if PROPERTY_METHODS.contains(&field.as_str()) {
            let method = std::mem::take(field);
            let target = std::mem::replace(target, Box::new(Expr::UnitLit(line)));
            *e = Expr::MethodCall {
                target,
                method,
                args: Vec::new(),
                line,
            };
        }
    };
    walk_program_exprs(program, &mut rewrite);
}

/// Applies `f` to every expression of the program, children before parents.
fn walk_program_exprs(program: &mut Program, f: &mut dyn FnMut(&mut Expr)) {
    for m in &mut program.models {
        for field in &mut m.fields {
            if let Some(d) = &mut field.default {
                walk_expr(d, f);
            }
        }
    }
    for g in &mut program.globals {
        walk_expr(&mut g.init, f);
    }
    for func in &mut program.functions {
        walk_stmts(&mut func.body, f);
    }
    for v in &mut program.views {
        walk_ui(&mut v.body, f);
    }
    for r in &mut program.routes {
        walk_stmts(&mut r.body, f);
    }
    walk_stmts(&mut program.top_stmts, f);
}

fn walk_ui(stmts: &mut [UiStmt], f: &mut dyn FnMut(&mut Expr)) {
    for s in stmts {
        match s {
            UiStmt::Title { expr, .. } | UiStmt::Text { expr, .. } | UiStmt::Badge { expr, .. } => {
                walk_expr(expr, f)
            }
            UiStmt::Button { label, action, .. } => {
                walk_expr(label, f);
                let ButtonAction::Stmts(stmts) = action;
                walk_stmts(stmts, f);
            }
            UiStmt::Slider {
                label, min, max, ..
            } => {
                walk_expr(label, f);
                walk_expr(min, f);
                walk_expr(max, f);
            }
            UiStmt::Progress {
                label, value, max, ..
            } => {
                walk_expr(label, f);
                walk_expr(value, f);
                walk_expr(max, f);
            }
            UiStmt::Container { children, .. } => walk_ui(children, f),
            UiStmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                walk_expr(cond, f);
                walk_ui(then_body, f);
                walk_ui(else_body, f);
            }
            UiStmt::Stmt(stmt) => walk_stmts(std::slice::from_mut(stmt), f),
        }
    }
}

pub(crate) fn walk_stmts(stmts: &mut [Stmt], f: &mut dyn FnMut(&mut Expr)) {
    for s in stmts {
        match s {
            Stmt::Let { value, .. }
            | Stmt::Assign { value, .. }
            | Stmt::CompoundAssign { value, .. } => walk_expr(value, f),
            Stmt::IndexAssign {
                target,
                index,
                value,
                ..
            } => {
                walk_expr(target, f);
                walk_expr(index, f);
                walk_expr(value, f);
            }
            Stmt::FieldAssign { target, value, .. } => {
                walk_expr(target, f);
                walk_expr(value, f);
            }
            Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                walk_expr(cond, f);
                walk_stmts(then_body, f);
                walk_stmts(else_body, f);
            }
            Stmt::While { cond, body, .. } => {
                walk_expr(cond, f);
                walk_stmts(body, f);
            }
            Stmt::For { iter, body, .. } => {
                walk_expr(iter, f);
                walk_stmts(body, f);
            }
            Stmt::Return { value, .. } => {
                if let Some(v) = value {
                    walk_expr(v, f);
                }
            }
            Stmt::Expr { expr, .. } | Stmt::Raise { value: expr, .. } => walk_expr(expr, f),
            Stmt::Try { body, handler, .. } => {
                walk_stmts(body, f);
                walk_stmts(handler, f);
            }
            Stmt::Break { .. } | Stmt::Continue { .. } => {}
        }
    }
}

pub(crate) fn walk_expr(e: &mut Expr, f: &mut dyn FnMut(&mut Expr)) {
    match e {
        Expr::IntLit(..)
        | Expr::FloatLit(..)
        | Expr::BoolLit(..)
        | Expr::StrLit(..)
        | Expr::UnitLit(..)
        | Expr::QtyLit { .. }
        | Expr::Var(..) => {}
        Expr::StrInterp(parts, _) => {
            for p in parts {
                if let InterpPart::Expr(x) = p {
                    walk_expr(x, f);
                }
            }
        }
        Expr::Unary { expr, .. } | Expr::Secret { expr, .. } => walk_expr(expr, f),
        Expr::Binary { left, right, .. } => {
            walk_expr(left, f);
            walk_expr(right, f);
        }
        Expr::Call { args, .. } | Expr::Print { args, .. } | Expr::ListLit(args, _) => {
            for a in args {
                walk_expr(a, f);
            }
        }
        Expr::Cond {
            cond,
            then_expr,
            else_expr,
            ..
        } => {
            walk_expr(cond, f);
            walk_expr(then_expr, f);
            walk_expr(else_expr, f);
        }
        Expr::ListComp {
            item, iter, cond, ..
        } => {
            walk_expr(item, f);
            walk_expr(iter, f);
            if let Some(c) = cond {
                walk_expr(c, f);
            }
        }
        Expr::MapLit(entries, _) => {
            for (k, v) in entries {
                walk_expr(k, f);
                walk_expr(v, f);
            }
        }
        Expr::Range { start, end, .. } => {
            walk_expr(start, f);
            walk_expr(end, f);
        }
        Expr::Index { target, index, .. } => {
            walk_expr(target, f);
            walk_expr(index, f);
        }
        Expr::FieldAccess { target, .. } => walk_expr(target, f),
        Expr::MethodCall { target, args, .. } => {
            walk_expr(target, f);
            for a in args {
                walk_expr(a, f);
            }
        }
        Expr::ModelInit { fields, .. } => {
            for (_, v) in fields {
                walk_expr(v, f);
            }
        }
    }
    f(e);
}

/// Turns every `a else b` into a call of a generated function
///
/// ```text
/// fn __else_N(v1, v2, ...):
///     try:
///         return a
///     except:
///         return b
/// ```
///
/// whose parameters are the variables `a` and `b` read, so every backend that runs `try`
/// runs it. Children are lifted before parents, so a fallback inside a fallback works.
fn lift_fallbacks(program: &mut Program) {
    let mut lifted: Vec<FnDecl> = Vec::new();
    let mut counter = program
        .functions
        .iter()
        .filter(|f| f.name.starts_with(FALLBACK_FN_PREFIX))
        .count();
    // A lifted function gets the capabilities of the function it came from; the script, routes
    // and views are not limited.
    let mut functions = std::mem::take(&mut program.functions);
    for f in &mut functions {
        let caps = f.capabilities;
        walk_stmts(&mut f.body, &mut |e| {
            lift_one(e, caps, &mut lifted, &mut counter)
        });
    }
    walk_program_exprs(program, &mut |e| {
        lift_one(e, CapabilityMask(!0), &mut lifted, &mut counter)
    });
    functions.extend(lifted);
    program.functions = functions;
}

fn lift_one(e: &mut Expr, caps: CapabilityMask, lifted: &mut Vec<FnDecl>, counter: &mut usize) {
    let Expr::Call { name, args, line } = e else {
        return;
    };
    if name != ELSE_MARK || args.len() != 2 {
        return;
    }
    let line = *line;
    let fallback = args.pop().unwrap_or(Expr::UnitLit(line));
    let value = args.pop().unwrap_or(Expr::UnitLit(line));
    let mut free = BTreeSet::new();
    let bound = HashSet::new();
    collect_free_vars(&value, &bound, &mut free);
    collect_free_vars(&fallback, &bound, &mut free);
    *counter += 1;
    let fn_name = format!("{FALLBACK_FN_PREFIX}{counter}");
    lifted.push(FnDecl {
        name: fn_name.clone(),
        params: free
            .iter()
            .map(|n| ParamDecl {
                name: n.clone(),
                ty: None,
            })
            .collect(),
        return_type: None,
        capabilities: caps,
        // Only recoverable errors reach the handler; overflow, limits and file errors pass
        // through with their own kind, so nested fallbacks cannot recover them either.
        body: vec![Stmt::Try {
            body: vec![Stmt::Return {
                value: Some(value),
                line,
            }],
            err_name: None,
            handler: vec![Stmt::Return {
                value: Some(fallback),
                line,
            }],
            recover_only: true,
            line,
        }],
        line,
    });
    *e = Expr::Call {
        name: fn_name,
        args: free.into_iter().map(|n| Expr::Var(n, line)).collect(),
        line,
    };
}

/// Adds to `out` the variables `e` reads that `bound` (the names of enclosing
/// comprehensions) does not bind.
pub(crate) fn collect_free_vars(e: &Expr, bound: &HashSet<String>, out: &mut BTreeSet<String>) {
    let mut go = |x: &Expr| collect_free_vars(x, bound, out);
    match e {
        Expr::Var(name, _) => {
            if !bound.contains(name) {
                out.insert(name.clone());
            }
        }
        Expr::IntLit(..)
        | Expr::FloatLit(..)
        | Expr::BoolLit(..)
        | Expr::StrLit(..)
        | Expr::UnitLit(..)
        | Expr::QtyLit { .. } => {}
        Expr::StrInterp(parts, _) => {
            for p in parts {
                if let InterpPart::Expr(x) = p {
                    go(x);
                }
            }
        }
        Expr::Unary { expr, .. } | Expr::Secret { expr, .. } => go(expr),
        Expr::Binary { left, right, .. } => {
            go(left);
            go(right);
        }
        Expr::Call { args, .. } | Expr::Print { args, .. } | Expr::ListLit(args, _) => {
            args.iter().for_each(go)
        }
        Expr::Cond {
            cond,
            then_expr,
            else_expr,
            ..
        } => {
            go(cond);
            go(then_expr);
            go(else_expr);
        }
        Expr::ListComp {
            item,
            vars,
            iter,
            cond,
            ..
        } => {
            go(iter);
            let mut inner = bound.clone();
            inner.extend(vars.iter().cloned());
            collect_free_vars(item, &inner, out);
            if let Some(c) = cond {
                collect_free_vars(c, &inner, out);
            }
        }
        Expr::MapLit(entries, _) => {
            for (k, v) in entries {
                go(k);
                go(v);
            }
        }
        Expr::Range { start, end, .. } => {
            go(start);
            go(end);
        }
        Expr::Index { target, index, .. } => {
            go(target);
            go(index);
        }
        Expr::FieldAccess { target, .. } => go(target),
        Expr::MethodCall { target, args, .. } => {
            go(target);
            args.iter().for_each(go);
        }
        Expr::ModelInit { fields, .. } => fields.iter().for_each(|(_, v)| go(v)),
    }
}

/// Names the script's statements bind outside any block, other than the declared globals.
pub(crate) fn script_level_names(program: &Program) -> HashSet<String> {
    let declared: HashSet<&String> = program.globals.iter().map(|g| &g.name).collect();
    program
        .top_stmts
        .iter()
        .filter_map(|s| match s {
            Stmt::Let { name, .. } if !declared.contains(name) => Some(name.clone()),
            _ => None,
        })
        .collect()
}

/// `true` when a function reads or updates one of the `script` names (a name that is not one
/// of its parameters or a local in scope at that point). The engines that compile functions
/// on their own (JIT, typed C) leave such programs to the others.
pub(crate) fn functions_use_script_names(program: &Program, script: &HashSet<String>) -> bool {
    if script.is_empty() {
        return false;
    }
    program.functions.iter().any(|f| {
        let mut scopes = vec![f.params.iter().map(|p| p.name.clone()).collect()];
        block_uses_script_names(&f.body, script, &mut scopes)
    })
}

fn block_uses_script_names(
    stmts: &[Stmt],
    script: &HashSet<String>,
    scopes: &mut Vec<HashSet<String>>,
) -> bool {
    fn free(name: &str, script: &HashSet<String>, scopes: &[HashSet<String>]) -> bool {
        script.contains(name) && !scopes.iter().any(|s| s.contains(name))
    }
    fn expr(e: &Expr, script: &HashSet<String>, scopes: &[HashSet<String>]) -> bool {
        let mut reads = BTreeSet::new();
        collect_free_vars(e, &HashSet::new(), &mut reads);
        reads.iter().any(|n| free(n, script, scopes))
    }
    fn nested(
        body: &[Stmt],
        bound: Option<&String>,
        script: &HashSet<String>,
        scopes: &mut Vec<HashSet<String>>,
    ) -> bool {
        scopes.push(bound.into_iter().cloned().collect());
        let used = block_uses_script_names(body, script, scopes);
        scopes.pop();
        used
    }
    for stmt in stmts {
        let used = match stmt {
            Stmt::Let { name, value, .. } => {
                let used = expr(value, script, scopes);
                if let Some(scope) = scopes.last_mut() {
                    scope.insert(name.clone());
                }
                used
            }
            Stmt::Assign { name, value, .. } | Stmt::CompoundAssign { name, value, .. } => {
                expr(value, script, scopes) || free(name, script, scopes)
            }
            Stmt::IndexAssign {
                target,
                index,
                value,
                ..
            } => [target, index, value]
                .iter()
                .any(|e| expr(e, script, scopes)),
            Stmt::FieldAssign { target, value, .. } => {
                expr(target, script, scopes) || expr(value, script, scopes)
            }
            Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                expr(cond, script, scopes)
                    || nested(then_body, None, script, scopes)
                    || nested(else_body, None, script, scopes)
            }
            Stmt::While { cond, body, .. } => {
                expr(cond, script, scopes) || nested(body, None, script, scopes)
            }
            Stmt::For {
                var, iter, body, ..
            } => expr(iter, script, scopes) || nested(body, Some(var), script, scopes),
            Stmt::Return { value, .. } => value.as_ref().is_some_and(|v| expr(v, script, scopes)),
            Stmt::Expr { expr: e, .. } | Stmt::Raise { value: e, .. } => expr(e, script, scopes),
            Stmt::Try {
                body,
                err_name,
                handler,
                ..
            } => {
                nested(body, None, script, scopes)
                    || nested(handler, err_name.as_ref(), script, scopes)
            }
            Stmt::Break { .. } | Stmt::Continue { .. } => false,
        };
        if used {
            return true;
        }
    }
    false
}

/// Turns `name = value` into a declaration when no enclosing scope declares `name`, so a
/// first assignment introduces the variable (in the block where it happens).
///
/// For a function the enclosing scopes are its parameters and the names the script declares
/// with `let` / `var` (wherever the declaration stands): assigning one of those inside a
/// function updates it. A name the script merely assigns (`total = 0`) is readable inside
/// functions, but `total = ...` there makes a local, as in Python.
fn declare_on_first_assign(program: &mut Program) {
    let mut globals: HashSet<String> = program.globals.iter().map(|g| g.name.clone()).collect();
    let mut scopes = vec![globals.clone()];
    // Still only the explicit declarations: plain assignments become `Let` just below.
    globals.extend(program.top_stmts.iter().filter_map(|s| match s {
        Stmt::Let { name, .. } => Some(name.clone()),
        _ => None,
    }));
    declare_in_block(&mut program.top_stmts, &mut scopes);
    for f in &mut program.functions {
        let params = f.params.iter().map(|p| p.name.clone()).collect();
        let mut scopes = vec![globals.clone(), params];
        declare_in_block(&mut f.body, &mut scopes);
    }
    for r in &mut program.routes {
        let mut scopes = vec![globals.clone(), Default::default()];
        declare_in_block(&mut r.body, &mut scopes);
    }
}

/// Names a block has assigned whenever control reaches its end, or `None` when control
/// never reaches its end (the block always returns, raises, or leaves its loop).
///
/// Only assignments on every path count: those at the block's own level and those every
/// branch of an `if`/`else` or `try`/`except` at that level makes. A loop body may not run,
/// so it contributes nothing. A name the block declares itself with `let`/`var` stays its own.
fn assigned_at_end(stmts: &[Stmt]) -> Option<BTreeSet<String>> {
    let mut names = BTreeSet::new();
    let mut own = BTreeSet::new();
    for stmt in stmts {
        match stmt {
            Stmt::Assign { name, .. } => {
                names.insert(name.clone());
            }
            Stmt::Let { name, .. } => {
                own.insert(name.clone());
            }
            Stmt::Return { .. }
            | Stmt::Raise { .. }
            | Stmt::Break { .. }
            | Stmt::Continue { .. } => return None,
            Stmt::If {
                then_body,
                else_body,
                ..
            } => match joined_names(then_body, else_body) {
                Some(joined) => names.extend(joined),
                None => return None,
            },
            Stmt::Try { body, handler, .. } => match joined_names(body, handler) {
                Some(joined) => names.extend(joined),
                None => return None,
            },
            _ => {}
        }
    }
    Some(names.difference(&own).cloned().collect())
}

/// Names assigned after a two-way statement whichever way ran; `None` when neither way
/// reaches the end.
fn joined_names(first: &[Stmt], second: &[Stmt]) -> Option<BTreeSet<String>> {
    match (assigned_at_end(first), assigned_at_end(second)) {
        (Some(a), Some(b)) => Some(a.intersection(&b).cloned().collect()),
        (Some(a), None) | (None, Some(a)) => Some(a),
        (None, None) => None,
    }
}

/// Declares, just before the two-way statement at `stmts[at]`, the names both of its ways
/// assign and no enclosing scope has, so they stay visible after it:
///
/// ```text
/// if n > 3: size = "big"
/// else: size = "small"
/// print(size)
/// ```
///
/// Returns how many declarations were inserted.
fn declare_joined(stmts: &mut Vec<Stmt>, at: usize, scopes: &mut [HashSet<String>]) -> usize {
    let (joined, line) = match &stmts[at] {
        Stmt::If {
            then_body,
            else_body,
            line,
            ..
        } if !else_body.is_empty() => (joined_names(then_body, else_body), *line),
        Stmt::Try {
            body,
            handler,
            recover_only: false,
            line,
            ..
        } => (joined_names(body, handler), *line),
        _ => return 0,
    };
    let fresh: Vec<String> = joined
        .unwrap_or_default()
        .into_iter()
        .filter(|name| !scopes.iter().any(|s| s.contains(name.as_str())))
        .collect();
    for (k, name) in fresh.iter().enumerate() {
        if let Some(scope) = scopes.last_mut() {
            scope.insert(name.clone());
        }
        stmts.insert(
            at + k,
            Stmt::Let {
                name: name.clone(),
                ty: None,
                value: Expr::UnitLit(line),
                line,
            },
        );
    }
    fresh.len()
}

fn declare_in_block(stmts: &mut Vec<Stmt>, scopes: &mut Vec<HashSet<String>>) {
    let mut at = 0;
    while at < stmts.len() {
        at += declare_joined(stmts, at, scopes);
        match &mut stmts[at] {
            Stmt::Let { name, .. } => {
                if let Some(scope) = scopes.last_mut() {
                    scope.insert(name.clone());
                }
            }
            Stmt::Assign { name, value, line } => {
                if !scopes.iter().any(|s| s.contains(name.as_str())) {
                    let name = name.clone();
                    let line = *line;
                    if let Some(scope) = scopes.last_mut() {
                        scope.insert(name.clone());
                    }
                    let value = std::mem::replace(value, Expr::UnitLit(line));
                    stmts[at] = Stmt::Let {
                        name,
                        ty: None,
                        value,
                        line,
                    };
                }
            }
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                for body in [then_body, else_body] {
                    scopes.push(Default::default());
                    declare_in_block(body, scopes);
                    scopes.pop();
                }
            }
            Stmt::While { body, .. } => {
                scopes.push(Default::default());
                declare_in_block(body, scopes);
                scopes.pop();
            }
            Stmt::For { var, body, .. } => {
                scopes.push([var.clone()].into_iter().collect());
                declare_in_block(body, scopes);
                scopes.pop();
            }
            Stmt::Try {
                body,
                err_name,
                handler,
                ..
            } => {
                scopes.push(Default::default());
                declare_in_block(body, scopes);
                scopes.pop();
                scopes.push(err_name.iter().cloned().collect());
                declare_in_block(handler, scopes);
                scopes.pop();
            }
            _ => {}
        }
        at += 1;
    }
}

/// Name of the function a method of `model` becomes.
fn method_fn_name(model: &str, method: &str) -> String {
    format!("__m_{model}_{method}")
}

/// Where a call of a method name goes.
struct MethodInfo {
    /// The function to call (the method itself, or a dispatcher on `type(self)` when several
    /// models declare the method).
    target_fn: String,
    /// Value method (`= value`) rather than a block that updates the record.
    is_value: bool,
    /// Parameters besides the receiver.
    arity: usize,
}

fn parse_err(line: usize, msg: impl Into<String>) -> LangError {
    LangError::ParseError {
        line,
        msg: msg.into(),
    }
}

/// Turns the methods declared in `model` blocks into functions that take the record as
/// `self`, and every `x.method(...)` call into a call of that function. A block method returns
/// the updated record, so `acc.deposit(50)` becomes `acc = __m_Account_deposit(acc, 50)`.
///
/// Returns the dispatchers of value methods (they compute a value, so a line calling one shows
/// it, like a call of any `fn f(x) = value`).
fn resolve_methods(
    program: &mut Program,
    methods: Vec<MethodDecl>,
) -> Result<HashSet<String>, LangError> {
    let mut value_dispatchers = HashSet::new();
    if methods.is_empty() {
        return Ok(value_dispatchers);
    }
    let fields_of: HashMap<String, Vec<String>> = program
        .models
        .iter()
        .map(|m| {
            (
                m.name.clone(),
                m.fields.iter().map(|f| f.name.clone()).collect(),
            )
        })
        .collect();
    let mut by_name: std::collections::BTreeMap<String, Vec<&MethodDecl>> = Default::default();
    let mut own: HashMap<String, HashSet<String>> = HashMap::new();
    for m in &methods {
        let name = &m.decl.name;
        if !own.entry(m.model.clone()).or_default().insert(name.clone()) {
            return Err(parse_err(
                m.decl.line,
                format!("Model `{}` declares method `{name}` twice", m.model),
            ));
        }
        if fields_of
            .get(&m.model)
            .is_some_and(|f| f.iter().any(|f| f == name))
        {
            return Err(parse_err(
                m.decl.line,
                format!(
                    "Model `{}` has both a field and a method named `{name}`",
                    m.model
                ),
            ));
        }
        if m.decl.params.iter().any(|p| p.name == "self") {
            return Err(parse_err(
                m.decl.line,
                format!("Method `{name}` cannot name a parameter `self`: the record is `self`"),
            ));
        }
        by_name.entry(name.clone()).or_default().push(m);
    }
    let mut table: HashMap<String, MethodInfo> = HashMap::new();
    let mut dispatchers = Vec::new();
    for (name, decls) in &by_name {
        let first = decls[0];
        let arity = first.decl.params.len();
        if decls
            .iter()
            .any(|d| d.decl.params.len() != arity || d.is_value != first.is_value)
        {
            return Err(parse_err(
                first.decl.line,
                format!(
                    "Method `{name}` must take the same number of parameters and be of the same \
                     kind (`= value` or a block) in every model that declares it"
                ),
            ));
        }
        let target_fn = if decls.len() == 1 {
            method_fn_name(&first.model, name)
        } else {
            let fn_name = format!("__m_{name}");
            dispatchers.push(dispatcher(&fn_name, name, decls));
            if first.is_value {
                value_dispatchers.insert(fn_name.clone());
            }
            fn_name
        };
        table.insert(
            name.clone(),
            MethodInfo {
                target_fn,
                is_value: first.is_value,
                arity,
            },
        );
    }
    for m in methods {
        let fields: HashSet<String> = fields_of
            .get(&m.model)
            .map(|f| f.iter().cloned().collect())
            .unwrap_or_default();
        let mut f = m.decl;
        let line = f.line;
        let mut shadow: HashSet<String> = f.params.iter().map(|p| p.name.clone()).collect();
        collect_bound_names(&f.body, &mut shadow);
        let fields: HashSet<String> = fields.difference(&shadow).cloned().collect();
        let siblings: HashSet<String> = own
            .get(&m.model)
            .map(|s| s.difference(&shadow).cloned().collect())
            .unwrap_or_default();
        rewrite_self_refs(&mut f.body, &fields, &siblings);
        if !m.is_value {
            seal_block_method(&mut f.body, &m.model, &f.name)?;
            f.body.push(Stmt::Return {
                value: Some(Expr::Var("self".into(), line)),
                line,
            });
        }
        f.params.insert(
            0,
            ParamDecl {
                name: "self".into(),
                ty: Some(TypeAnn::Model(m.model.clone())),
            },
        );
        f.name = method_fn_name(&m.model, &f.name);
        program.functions.push(f);
    }
    program.functions.extend(dispatchers);
    for f in &mut program.functions {
        rewrite_method_calls(&mut f.body, &table)?;
    }
    for r in &mut program.routes {
        rewrite_method_calls(&mut r.body, &table)?;
    }
    rewrite_method_calls(&mut program.top_stmts, &table)?;
    Ok(value_dispatchers)
}

/// `fn __m_name(self, a0, ...)` that calls the method of the model `type(self)` names.
fn dispatcher(fn_name: &str, method: &str, decls: &[&MethodDecl]) -> FnDecl {
    let line = decls[0].decl.line;
    let var = |n: &str| Expr::Var(n.to_string(), line);
    let arg_names: Vec<String> = (0..decls[0].decl.params.len())
        .map(|i| format!("__a{i}"))
        .collect();
    let type_of_self = Expr::Call {
        name: "type".into(),
        args: vec![var("self")],
        line,
    };
    let mut body: Vec<Stmt> = decls
        .iter()
        .map(|d| {
            let mut args = vec![var("self")];
            args.extend(arg_names.iter().map(|a| var(a)));
            Stmt::If {
                cond: Expr::Binary {
                    op: BinOp::Eq,
                    left: Box::new(type_of_self.clone()),
                    right: Box::new(Expr::StrLit(d.model.clone(), line)),
                    line,
                },
                then_body: vec![Stmt::Return {
                    value: Some(Expr::Call {
                        name: method_fn_name(&d.model, method),
                        args,
                        line,
                    }),
                    line,
                }],
                else_body: Vec::new(),
                line,
            }
        })
        .collect();
    body.push(Stmt::Raise {
        value: Expr::Binary {
            op: BinOp::Add,
            left: Box::new(Expr::StrLit(format!("No method `{method}` on "), line)),
            right: Box::new(type_of_self),
            line,
        },
        line,
    });
    let mut params = vec![ParamDecl {
        name: "self".into(),
        ty: None,
    }];
    params.extend(
        arg_names
            .into_iter()
            .map(|name| ParamDecl { name, ty: None }),
    );
    FnDecl {
        name: fn_name.to_string(),
        params,
        return_type: None,
        capabilities: decls
            .iter()
            .fold(ahsare_ast::CapabilityMask::PURE, |acc, d| {
                acc | d.decl.capabilities
            }),
        body,
        line,
    }
}

/// Names a method body binds itself (`let`, loop and comprehension variables, `except` names);
/// they shadow the record's fields.
fn collect_bound_names(stmts: &[Stmt], out: &mut HashSet<String>) {
    fn in_expr(e: &Expr, out: &mut HashSet<String>) {
        let mut probe = e.clone();
        walk_expr(&mut probe, &mut |x| {
            if let Expr::ListComp { vars, .. } = x {
                out.extend(vars.iter().cloned());
            }
        });
    }
    for s in stmts {
        match s {
            Stmt::Let { name, value, .. } => {
                out.insert(name.clone());
                in_expr(value, out);
            }
            Stmt::For {
                var, iter, body, ..
            } => {
                out.insert(var.clone());
                in_expr(iter, out);
                collect_bound_names(body, out);
            }
            Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                in_expr(cond, out);
                collect_bound_names(then_body, out);
                collect_bound_names(else_body, out);
            }
            Stmt::While { cond, body, .. } => {
                in_expr(cond, out);
                collect_bound_names(body, out);
            }
            Stmt::Try {
                body,
                err_name,
                handler,
                ..
            } => {
                out.extend(err_name.iter().cloned());
                collect_bound_names(body, out);
                collect_bound_names(handler, out);
            }
            Stmt::Assign { value, .. }
            | Stmt::CompoundAssign { value, .. }
            | Stmt::Expr { expr: value, .. }
            | Stmt::Raise { value, .. } => in_expr(value, out),
            Stmt::Return { value, .. } => {
                if let Some(v) = value {
                    in_expr(v, out);
                }
            }
            Stmt::IndexAssign {
                target,
                index,
                value,
                ..
            } => {
                in_expr(target, out);
                in_expr(index, out);
                in_expr(value, out);
            }
            Stmt::FieldAssign { target, value, .. } => {
                in_expr(target, out);
                in_expr(value, out);
            }
            Stmt::Break { .. } | Stmt::Continue { .. } => {}
        }
    }
}

/// Inside a method: a field name reads and writes `self.field`, and a bare call of a sibling
/// method becomes `self.method(...)`.
fn rewrite_self_refs(stmts: &mut [Stmt], fields: &HashSet<String>, siblings: &HashSet<String>) {
    let mut fix = |e: &mut Expr| match e {
        Expr::Var(name, line) if fields.contains(name.as_str()) => {
            let line = *line;
            *e = Expr::FieldAccess {
                target: Box::new(Expr::Var("self".into(), line)),
                field: std::mem::take(name),
                line,
            };
        }
        Expr::Call { name, args, line } if siblings.contains(name.as_str()) => {
            let line = *line;
            *e = Expr::MethodCall {
                target: Box::new(Expr::Var("self".into(), line)),
                method: std::mem::take(name),
                args: std::mem::take(args),
                line,
            };
        }
        _ => {}
    };
    walk_stmts(stmts, &mut fix);
    fn assigns(stmts: &mut [Stmt], fields: &HashSet<String>) {
        for s in stmts.iter_mut() {
            let replacement = match s {
                Stmt::Assign { name, value, line } if fields.contains(name.as_str()) => {
                    Some((std::mem::take(name), None, value, *line))
                }
                Stmt::CompoundAssign {
                    name,
                    op,
                    value,
                    line,
                } if fields.contains(name.as_str()) => {
                    Some((std::mem::take(name), Some(*op), value, *line))
                }
                _ => None,
            };
            if let Some((field, op, value, line)) = replacement {
                let value = std::mem::replace(value, Expr::UnitLit(line));
                *s = Stmt::FieldAssign {
                    target: Expr::Var("self".into(), line),
                    field,
                    op,
                    value,
                    line,
                };
                continue;
            }
            match s {
                Stmt::If {
                    then_body,
                    else_body,
                    ..
                } => {
                    assigns(then_body, fields);
                    assigns(else_body, fields);
                }
                Stmt::While { body, .. } | Stmt::For { body, .. } => assigns(body, fields),
                Stmt::Try { body, handler, .. } => {
                    assigns(body, fields);
                    assigns(handler, fields);
                }
                _ => {}
            }
        }
    }
    assigns(stmts, fields);
}

/// A block method hands back the updated record: a bare `return` returns `self`, and
/// returning a value is refused (that is what `fn name(...) = value` is for).
fn seal_block_method(stmts: &mut [Stmt], model: &str, method: &str) -> Result<(), LangError> {
    for s in stmts.iter_mut() {
        match s {
            Stmt::Return { value: None, line } => {
                let line = *line;
                *s = Stmt::Return {
                    value: Some(Expr::Var("self".into(), line)),
                    line,
                };
            }
            Stmt::Return {
                value: Some(_),
                line,
            } => {
                return Err(parse_err(
                    *line,
                    format!(
                        "Method `{method}` of `{model}` updates the record and cannot return a \
                         value; declare `fn {method}(...) = value` for a method that computes one"
                    ),
                ))
            }
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                seal_block_method(then_body, model, method)?;
                seal_block_method(else_body, model, method)?;
            }
            Stmt::While { body, .. } | Stmt::For { body, .. } => {
                seal_block_method(body, model, method)?
            }
            Stmt::Try { body, handler, .. } => {
                seal_block_method(body, model, method)?;
                seal_block_method(handler, model, method)?;
            }
            _ => {}
        }
    }
    Ok(())
}

/// The record a block method updates must be a variable, field or element.
fn store_back(target: Expr, value: Expr, line: usize, method: &str) -> Result<Stmt, LangError> {
    match target {
        Expr::Var(name, _) => Ok(Stmt::Assign { name, value, line }),
        Expr::FieldAccess { target, field, .. } => Ok(Stmt::FieldAssign {
            target: *target,
            field,
            op: None,
            value,
            line,
        }),
        Expr::Index { target, index, .. } => Ok(Stmt::IndexAssign {
            target: *target,
            index: *index,
            op: None,
            value,
            line,
        }),
        _ => Err(parse_err(
            line,
            format!("`{method}` updates its record, so call it on a variable, field or element"),
        )),
    }
}

/// Rewrites method calls: a block method called on its own line updates its receiver; a value
/// method anywhere becomes a call; a block method inside an expression is refused.
fn rewrite_method_calls(
    stmts: &mut [Stmt],
    table: &HashMap<String, MethodInfo>,
) -> Result<(), LangError> {
    for s in stmts.iter_mut() {
        if let Stmt::Expr { expr, line } = s {
            let line = *line;
            let inner = match expr {
                Expr::Call { name, args, .. } if name == SHOW_MARK && args.len() == 1 => {
                    &mut args[0]
                }
                other => other,
            };
            if let Expr::MethodCall {
                target,
                method,
                args,
                ..
            } = inner
            {
                if let Some(info) = table.get(method.as_str()).filter(|i| !i.is_value) {
                    check_arity(method, info, args.len(), line)?;
                    let mut call_args = vec![(**target).clone()];
                    call_args.append(args);
                    let mut call = Expr::Call {
                        name: info.target_fn.clone(),
                        args: call_args,
                        line,
                    };
                    rewrite_method_exprs(&mut call, table)?;
                    let target = std::mem::replace(target.as_mut(), Expr::UnitLit(line));
                    *s = store_back(target, call, line, method)?;
                    continue;
                }
            }
        }
        match s {
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                rewrite_method_calls(then_body, table)?;
                rewrite_method_calls(else_body, table)?;
            }
            Stmt::While { body, .. } | Stmt::For { body, .. } => rewrite_method_calls(body, table)?,
            Stmt::Try { body, handler, .. } => {
                rewrite_method_calls(body, table)?;
                rewrite_method_calls(handler, table)?;
            }
            _ => {}
        }
        for e in own_exprs(s) {
            rewrite_method_exprs(e, table)?;
        }
    }
    Ok(())
}

fn check_arity(
    method: &str,
    info: &MethodInfo,
    given: usize,
    line: usize,
) -> Result<(), LangError> {
    if given != info.arity {
        return Err(parse_err(
            line,
            format!(
                "Method `{method}` takes {} argument(s), got {given}",
                info.arity
            ),
        ));
    }
    Ok(())
}

/// The expressions a statement holds directly (not those of the blocks it contains).
fn own_exprs(s: &mut Stmt) -> Vec<&mut Expr> {
    match s {
        Stmt::Let { value, .. }
        | Stmt::Assign { value, .. }
        | Stmt::CompoundAssign { value, .. }
        | Stmt::Expr { expr: value, .. }
        | Stmt::Raise { value, .. } => vec![value],
        Stmt::IndexAssign {
            target,
            index,
            value,
            ..
        } => vec![target, index, value],
        Stmt::FieldAssign { target, value, .. } => vec![target, value],
        Stmt::If { cond, .. } | Stmt::While { cond, .. } => vec![cond],
        Stmt::For { iter, .. } => vec![iter],
        Stmt::Return { value, .. } => value.iter_mut().collect(),
        Stmt::Try { .. } | Stmt::Break { .. } | Stmt::Continue { .. } => Vec::new(),
    }
}

/// Value-method calls (`x.total()` and paren-less `x.total`) inside an expression.
fn rewrite_method_exprs(
    e: &mut Expr,
    table: &HashMap<String, MethodInfo>,
) -> Result<(), LangError> {
    let mut failure = None;
    walk_expr(e, &mut |x| {
        if failure.is_some() {
            return;
        }
        let (target, method, args, line) = match x {
            Expr::MethodCall {
                target,
                method,
                args,
                line,
            } => (target, method.as_str(), std::mem::take(args), *line),
            Expr::FieldAccess {
                target,
                field,
                line,
            } if table.get(field.as_str()).is_some_and(|i| i.arity == 0) => {
                (target, field.as_str(), Vec::new(), *line)
            }
            _ => return,
        };
        let Some(info) = table.get(method) else {
            if let Expr::MethodCall { args: slot, .. } = x {
                *slot = args;
            }
            return;
        };
        if !info.is_value {
            failure = Some(parse_err(
                line,
                format!("`{method}` updates its record and has no value; call it on its own line"),
            ));
            return;
        }
        if let Err(e) = check_arity(method, info, args.len(), line) {
            failure = Some(e);
            return;
        }
        let mut call_args = vec![std::mem::replace(target.as_mut(), Expr::UnitLit(line))];
        call_args.extend(args);
        *x = Expr::Call {
            name: info.target_fn.clone(),
            args: call_args,
            line,
        };
    });
    failure.map_or(Ok(()), Err)
}
