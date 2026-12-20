//! Every core, with no change to the program (docs/DESIGN_V36.md).
//!
//! A list comprehension `[f(x) for x in xs]` whose item and condition change nothing outside
//! themselves (no print, no file, no change to a name or a list that lives on after the
//! item) gives the same list whichever order its items are worked out in. Such a
//! comprehension becomes a call of [`PAR_MAP`] with two functions written here, one for the
//! item and one for the condition; the interpreter works the items out on several threads
//! when the list is long enough and each item takes long enough to pay for them
//! (`AhsareInterpreter::par_map`), and puts them in their places, so the list, every value
//! in it and every error are the ones the program gives on one thread.
//!
//! Which functions change nothing is worked out for the whole program first: a function
//! is safe when it prints nothing, reads and writes no file, sets no name of the script and
//! changes no list, map or record it is given, and calls only safe functions and the pure
//! library. Recursion is allowed.

use crate::ast::{Expr, FnDecl, InterpPart, ParamDecl, Program, Stmt};
use ahsare_ast::CapabilityMask;
use std::collections::{BTreeSet, HashMap, HashSet};

/// `__par_map(items, "item function", "condition function" or "", [captured values])`.
pub(crate) const PAR_MAP: &str = "__par_map";

/// Methods that change the value they are called on.
fn changes_target(method: &str) -> bool {
    matches!(
        method,
        "push"
            | "append"
            | "pop"
            | "insert"
            | "remove"
            | "remove_at"
            | "sort"
            | "extend"
            | "clear"
            | "update"
            | "add"
            | "discard"
            | "setdefault"
            | "reverse"
            | "appendleft"
            | "popleft"
            | "set"
    )
}

/// Built-ins that reach outside the program or change its state.
fn has_effect(name: &str) -> bool {
    use crate::pyrt::*;
    matches!(
        name,
        "print"
            | "log"
            | "file_read"
            | "file_write"
            | "tool"
            | "table_insert"
            | "table_all"
            | "table_count"
            | OUT_FN
            | ERR_FN
            | EXIT_FN
            | STDIN_FN
            | NOW_FN
            | APPEND_FN
            | EXISTS_FN
            | ORDER_FN
    ) || name.starts_with("__show")
}

/// The name a place starts from: `xs` for `xs[0].count`.
fn root(e: &Expr) -> Option<&str> {
    match e {
        Expr::Var(n, _) => Some(n),
        Expr::Index { target, .. } | Expr::FieldAccess { target, .. } => root(target),
        _ => None,
    }
}

struct Effects<'a> {
    /// The functions of the program by name.
    fns: HashMap<&'a str, &'a FnDecl>,
    /// Names the program declares as globals (`var`, Python's `global`).
    globals: HashSet<&'a str>,
    /// Functions found to change something.
    unsafe_fns: HashSet<&'a str>,
}

impl<'a> Effects<'a> {
    fn new(program: &'a Program) -> Self {
        let mut fns = HashMap::new();
        for f in &program.functions {
            fns.insert(f.name.as_str(), f);
        }
        let globals = program.globals.iter().map(|g| g.name.as_str()).collect();
        let mut e = Effects {
            fns,
            globals,
            unsafe_fns: HashSet::new(),
        };
        // A function of two declarations is never taken.
        let mut seen = HashSet::new();
        for f in &program.functions {
            if !seen.insert(f.name.as_str()) {
                e.unsafe_fns.insert(f.name.as_str());
            }
        }
        loop {
            let mut grew = false;
            for f in &program.functions {
                if e.unsafe_fns.contains(f.name.as_str()) {
                    continue;
                }
                if !e.fn_is_safe(f) {
                    e.unsafe_fns.insert(f.name.as_str());
                    grew = true;
                }
            }
            if !grew {
                break;
            }
        }
        e
    }

    fn fn_is_safe(&self, f: &FnDecl) -> bool {
        // Files, the network, tools: whatever the function is allowed to reach.
        if f.capabilities != CapabilityMask::PURE {
            return false;
        }
        let params: HashSet<&str> = f.params.iter().map(|p| p.name.as_str()).collect();
        let mut locals: HashSet<&str> = HashSet::new();
        assigned(&f.body, &mut locals);
        let locals: HashSet<&str> = locals
            .into_iter()
            .filter(|n| !params.contains(n) && !self.globals.contains(n))
            .collect();
        self.stmts_safe(&f.body, &params, &locals)
    }

    fn stmts_safe(&self, body: &[Stmt], params: &HashSet<&str>, locals: &HashSet<&str>) -> bool {
        let own = |n: &str| locals.contains(n);
        body.iter().all(|s| match s {
            Stmt::Let { name, value, .. } | Stmt::Assign { name, value, .. } => {
                (own(name) || params.contains(name.as_str()))
                    && self.expr_safe(value, locals)
            }
            Stmt::CompoundAssign { name, value, .. } => {
                (own(name) || params.contains(name.as_str())) && self.expr_safe(value, locals)
            }
            Stmt::IndexAssign {
                target,
                index,
                value,
                ..
            } => {
                root(target).is_some_and(own)
                    && self.expr_safe(target, locals)
                    && self.expr_safe(index, locals)
                    && self.expr_safe(value, locals)
            }
            Stmt::FieldAssign { target, value, .. } => {
                root(target).is_some_and(own)
                    && self.expr_safe(target, locals)
                    && self.expr_safe(value, locals)
            }
            Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                self.expr_safe(cond, locals)
                    && self.stmts_safe(then_body, params, locals)
                    && self.stmts_safe(else_body, params, locals)
            }
            Stmt::While { cond, body, .. } => {
                self.expr_safe(cond, locals) && self.stmts_safe(body, params, locals)
            }
            Stmt::For { iter, body, .. } => {
                self.expr_safe(iter, locals) && self.stmts_safe(body, params, locals)
            }
            Stmt::Try { body, handler, .. } => {
                self.stmts_safe(body, params, locals) && self.stmts_safe(handler, params, locals)
            }
            Stmt::Return { value, .. } => value.as_ref().is_none_or(|v| self.expr_safe(v, locals)),
            Stmt::Expr { expr, .. } | Stmt::Raise { value: expr, .. } => {
                self.expr_safe(expr, locals)
            }
            Stmt::Break { .. } | Stmt::Continue { .. } => true,
        })
    }

    /// Whether working out `e` changes nothing but the names in `locals`.
    fn expr_safe(&self, e: &Expr, locals: &HashSet<&str>) -> bool {
        let all = |xs: &[Expr]| xs.iter().all(|x| self.expr_safe(x, locals));
        match e {
            Expr::IntLit(..)
            | Expr::FloatLit(..)
            | Expr::BoolLit(..)
            | Expr::StrLit(..)
            | Expr::UnitLit(..)
            | Expr::QtyLit { .. }
            | Expr::Var(..) => true,
            Expr::StrInterp(parts, _) => parts.iter().all(|p| match p {
                InterpPart::Expr(x) => self.expr_safe(x, locals),
                _ => true,
            }),
            Expr::Unary { expr, .. } => self.expr_safe(expr, locals),
            Expr::Binary { left, right, .. } => {
                self.expr_safe(left, locals) && self.expr_safe(right, locals)
            }
            Expr::Call { name, args, .. } => self.call_safe(name) && all(args),
            Expr::Secret { .. } | Expr::Print { .. } => false,
            Expr::ListLit(items, _) => all(items),
            Expr::Cond {
                cond,
                then_expr,
                else_expr,
                ..
            } => {
                self.expr_safe(cond, locals)
                    && self.expr_safe(then_expr, locals)
                    && self.expr_safe(else_expr, locals)
            }
            Expr::ListComp {
                item, iter, cond, ..
            } => {
                self.expr_safe(item, locals)
                    && self.expr_safe(iter, locals)
                    && cond.as_ref().is_none_or(|c| self.expr_safe(c, locals))
            }
            Expr::MapLit(pairs, _) => pairs
                .iter()
                .all(|(k, v)| self.expr_safe(k, locals) && self.expr_safe(v, locals)),
            Expr::Range { .. } | Expr::Index { .. } | Expr::FieldAccess { .. } => {
                let mut ok = true;
                for_children(e, &mut |x| ok &= self.expr_safe(x, locals));
                ok
            }
            Expr::MethodCall {
                target,
                method,
                args,
                ..
            } => {
                (!changes_target(method) || root(target).is_some_and(|r| locals.contains(r)))
                    && self.expr_safe(target, locals)
                    && all(args)
            }
            Expr::ModelInit { fields, .. } => fields.iter().all(|(_, v)| self.expr_safe(v, locals)),
        }
    }

    fn call_safe(&self, name: &str) -> bool {
        if name == PAR_MAP {
            return true;
        }
        if let Some(_f) = self.fns.get(name) {
            return !self.unsafe_fns.contains(name);
        }
        if has_effect(name) {
            return false;
        }
        crate::stdlib::is_stdlib_function(name)
            || crate::resolve::is_interp_builtin(name)
            || crate::pyrt::is_builtin(name)
            || matches!(name, "fmt" | "type" | "matmul")
    }

    /// Whether `e` calls a function of the program: work worth a thread.
    fn calls_program(&self, e: &Expr) -> bool {
        let mut found = false;
        visit(e, &mut |x| {
            if let Expr::Call { name, .. } = x {
                found |= self.fns.contains_key(name.as_str()) || name == PAR_MAP;
            }
        });
        found
    }
}

/// Names a body gives a value: `x = ..`, `let x`, `x += ..`, `for x in ..`.
fn assigned<'a>(body: &'a [Stmt], out: &mut HashSet<&'a str>) {
    for s in body {
        match s {
            Stmt::Let { name, .. } | Stmt::Assign { name, .. } => {
                out.insert(name);
            }
            Stmt::For { var, body, .. } => {
                out.insert(var);
                assigned(body, out);
            }
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                assigned(then_body, out);
                assigned(else_body, out);
            }
            Stmt::While { body, .. } => assigned(body, out),
            Stmt::Try {
                body,
                handler,
                err_name,
                ..
            } => {
                if let Some(n) = err_name {
                    out.insert(n);
                }
                assigned(body, out);
                assigned(handler, out);
            }
            _ => {}
        }
    }
}

/// The direct sub-expressions of `e`.
fn for_children<'e>(e: &'e Expr, f: &mut dyn FnMut(&'e Expr)) {
    match e {
        Expr::StrInterp(parts, _) => {
            for p in parts {
                if let InterpPart::Expr(x) = p {
                    f(x);
                }
            }
        }
        Expr::Unary { expr, .. } | Expr::Secret { expr, .. } => f(expr),
        Expr::Binary { left, right, .. } => {
            f(left);
            f(right);
        }
        Expr::Call { args, .. } | Expr::Print { args, .. } | Expr::ListLit(args, _) => {
            args.iter().for_each(f)
        }
        Expr::Cond {
            cond,
            then_expr,
            else_expr,
            ..
        } => {
            f(cond);
            f(then_expr);
            f(else_expr);
        }
        Expr::ListComp {
            item, iter, cond, ..
        } => {
            f(item);
            f(iter);
            if let Some(c) = cond {
                f(c);
            }
        }
        Expr::MapLit(pairs, _) => {
            for (k, v) in pairs {
                f(k);
                f(v);
            }
        }
        Expr::Range { start, end, .. } => {
            f(start);
            f(end);
        }
        Expr::Index { target, index, .. } => {
            f(target);
            f(index);
        }
        Expr::FieldAccess { target, .. } => f(target),
        Expr::MethodCall { target, args, .. } => {
            f(target);
            args.iter().for_each(f);
        }
        Expr::ModelInit { fields, .. } => fields.iter().for_each(|(_, v)| f(v)),
        _ => {}
    }
}

fn visit<'e>(e: &'e Expr, f: &mut dyn FnMut(&'e Expr)) {
    f(e);
    for_children(e, &mut |x| visit(x, f));
}

/// The names `e` reads that it does not bind itself.
fn free_names(e: &Expr, bound: &BTreeSet<String>, out: &mut BTreeSet<String>) {
    match e {
        Expr::Var(n, _) => {
            if !bound.contains(n) {
                out.insert(n.clone());
            }
        }
        Expr::ListComp {
            item,
            vars,
            iter,
            cond,
            ..
        } => {
            free_names(iter, bound, out);
            let mut inner = bound.clone();
            inner.extend(vars.iter().cloned());
            free_names(item, &inner, out);
            if let Some(c) = cond {
                free_names(c, &inner, out);
            }
        }
        _ => for_children(e, &mut |x| free_names(x, bound, out)),
    }
}

/// Rewrites every comprehension that can run on every core, and adds the functions for it.
pub(crate) fn parallelize(program: &mut Program) {
    if std::env::var_os("AHSARE_THREADS").is_some_and(|v| v == "1") {
        return;
    }
    let made = {
        let effects = Effects::new(program);
        let mut made: Vec<FnDecl> = Vec::new();
        let mut plan: Vec<(usize, Vec<Stmt>)> = Vec::new();
        let mut count = 0usize;
        // The bodies are rewritten on copies, then put back: the analysis borrows the
        // program while it runs.
        for (k, f) in program.functions.iter().enumerate() {
            let mut body = f.body.clone();
            if rewrite_stmts(&mut body, &effects, &mut made, &mut count) {
                plan.push((k, body));
            }
        }
        let mut top = program.top_stmts.clone();
        let top_changed = rewrite_stmts(&mut top, &effects, &mut made, &mut count);
        (made, plan, top_changed.then_some(top))
    };
    let (made, plan, top) = made;
    for (k, body) in plan {
        program.functions[k].body = body;
    }
    if let Some(top) = top {
        program.top_stmts = top;
    }
    if std::env::var_os("AHSARE_PAR_DEBUG").is_some() {
        for f in &made {
            eprintln!("{f:#?}");
        }
    }
    program.functions.extend(made);
}

fn rewrite_stmts(
    body: &mut [Stmt],
    effects: &Effects<'_>,
    made: &mut Vec<FnDecl>,
    count: &mut usize,
) -> bool {
    let mut changed = false;
    crate::desugar::walk_stmts(body, &mut |e| {
        if let Some(new) = rewrite_comp(e, effects, made, count) {
            *e = new;
            changed = true;
        }
    });
    changed
}

/// `[item for vars in iter if cond]` as a call of [`PAR_MAP`], when it may run in parallel.
fn rewrite_comp(
    e: &Expr,
    effects: &Effects<'_>,
    made: &mut Vec<FnDecl>,
    count: &mut usize,
) -> Option<Expr> {
    let Expr::ListComp {
        item,
        vars,
        iter,
        cond,
        line,
    } = e
    else {
        return None;
    };
    let line = *line;
    let none = HashSet::new();
    if !effects.expr_safe(item, &none) || !cond.as_ref().is_none_or(|c| effects.expr_safe(c, &none))
    {
        return None;
    }
    if !effects.calls_program(item) && !cond.as_ref().is_some_and(|c| effects.calls_program(c)) {
        return None;
    }
    let bound: BTreeSet<String> = vars.iter().cloned().collect();
    let mut free = BTreeSet::new();
    free_names(item, &bound, &mut free);
    if let Some(c) = cond {
        free_names(c, &bound, &mut free);
    }
    let captured: Vec<String> = free.into_iter().collect();
    *count += 1;
    let element = "__par_e";
    let mut params = vec![ParamDecl {
        name: element.to_string(),
        ty: None,
    }];
    params.extend(captured.iter().map(|n| ParamDecl {
        name: n.clone(),
        ty: None,
    }));
    // The loop's names from the element, as the comprehension binds them.
    let unpack: Vec<Stmt> = if vars.len() == 1 {
        vec![Stmt::Let {
            name: vars[0].clone(),
            ty: None,
            value: Expr::Var(element.into(), line),
            line,
        }]
    } else {
        vars.iter()
            .enumerate()
            .map(|(k, v)| Stmt::Let {
                name: v.clone(),
                ty: None,
                value: Expr::Index {
                    target: Box::new(Expr::Var(element.into(), line)),
                    index: Box::new(Expr::IntLit(k as i64, line)),
                    line,
                },
                line,
            })
            .collect()
    };
    let function = |name: String, value: &Expr| {
        let mut body = unpack.clone();
        body.push(Stmt::Return {
            value: Some(value.clone()),
            line,
        });
        FnDecl {
            name,
            params: params.clone(),
            return_type: None,
            capabilities: CapabilityMask::PURE,
            body,
            line,
        }
    };
    let item_name = format!("__par_item_{count}");
    made.push(function(item_name.clone(), item));
    let cond_name = match cond {
        Some(c) => {
            let n = format!("__par_cond_{count}");
            made.push(function(n.clone(), c));
            n
        }
        None => String::new(),
    };
    Some(Expr::Call {
        name: PAR_MAP.to_string(),
        args: vec![
            (**iter).clone(),
            Expr::StrLit(item_name, line),
            Expr::StrLit(cond_name, line),
            Expr::ListLit(
                captured.iter().map(|n| Expr::Var(n.clone(), line)).collect(),
                line,
            ),
        ],
        line,
    })
}
