//! Two names for one object, in a program read by Python's rules (docs/DESIGN_V28.md).
//!
//! In Python `h = heaps[k]` names the list that stays in `heaps`, so `h.append(x)` changes
//! `heaps[k]` too. In Ahsare a value is copied when it is changed, so the change stays with
//! `h`. This pass finds the names given an element of a container (`h = d[k]`, `h = d.get(k)`,
//! `h = obj.items`, `h = d[k] = []`) and, after every line that changes such a name in place,
//! puts the element back: `d[k] = h`. It stops following a name when the name, the
//! container or the key is given another value, or when the container is changed some other
//! way, so a write-back never brings back an older element.

use crate::ast::*;
use std::collections::{BTreeSet, HashSet};

/// A name that holds an element of a container.
#[derive(Clone)]
struct Alias {
    name: String,
    /// The container: a name, or a field or element of one.
    place: Expr,
    slot: Slot,
    /// Read with `.get`: the element may not have been there, so it is put back only when
    /// its key is there (Python keeps a default it handed out to itself).
    by_get: bool,
}

#[derive(Clone)]
enum Slot {
    Key(Expr),
    Field(String),
    /// `a = b`: the other name itself.
    Whole,
}

pub(crate) fn share_elements(program: &mut Program, own: &HashSet<String>) {
    for f in &mut program.functions {
        let params: BTreeSet<String> = f.params.iter().map(|p| p.name.clone()).collect();
        flow(&mut f.body, Vec::new(), own, &params);
    }
    flow(&mut program.top_stmts, Vec::new(), own, &BTreeSet::new());
}

fn root(e: &Expr) -> Option<&str> {
    match e {
        Expr::Var(name, _) => Some(name),
        Expr::FieldAccess { target, .. } => root(target),
        Expr::Index { target, index, .. } if pure(index) => root(target),
        _ => None,
    }
}

fn pure(e: &Expr) -> bool {
    matches!(e, Expr::Var(..) | Expr::IntLit(..) | Expr::StrLit(..))
}

/// A key that reads names and constants only, so that it names the same element again as
/// long as those names keep their values: `k`, `word[0]`, `i + 1`, `p.name`.
fn steady(e: &Expr) -> bool {
    match e {
        Expr::Var(..) | Expr::IntLit(..) | Expr::StrLit(..) | Expr::BoolLit(..) => true,
        Expr::Index { target, index, .. } => steady(target) && steady(index),
        Expr::FieldAccess { target, .. } => steady(target),
        Expr::Binary { left, right, .. } => steady(left) && steady(right),
        Expr::Unary { expr, .. } => steady(expr),
        _ => false,
    }
}

fn names_of(e: &Expr, out: &mut Vec<String>) {
    match e {
        Expr::Var(n, _) => out.push(n.clone()),
        Expr::Index { target, index, .. } => {
            names_of(target, out);
            names_of(index, out);
        }
        Expr::FieldAccess { target, .. } => names_of(target, out),
        Expr::Binary { left, right, .. } => {
            names_of(left, out);
            names_of(right, out);
        }
        Expr::Unary { expr, .. } => names_of(expr, out),
        _ => {}
    }
}

/// The names a place and its key read.
fn reads(a: &Alias) -> Vec<String> {
    let mut out = Vec::new();
    let mut e = &a.place;
    loop {
        match e {
            Expr::Var(name, _) => {
                out.push(name.clone());
                break;
            }
            Expr::FieldAccess { target, .. } => e = target,
            Expr::Index { target, index, .. } => {
                if let Expr::Var(name, _) = &**index {
                    out.push(name.clone());
                }
                e = target;
            }
            _ => break,
        }
    }
    if let Slot::Key(key) = &a.slot {
        names_of(key, &mut out);
    }
    out
}

/// `name = value` makes `name` an alias when `value` reads an element in place.
fn alias_of(name: &str, value: &Expr) -> Option<Alias> {
    if name.starts_with("__") {
        return None;
    }
    let make = |place: &Expr, slot: Slot, by_get: bool| {
        root(place)?;
        Some(Alias {
            name: name.to_string(),
            place: place.clone(),
            slot,
            by_get,
        })
    };
    match value {
        Expr::Index { target, index, .. } if steady(index) => {
            make(target, Slot::Key((**index).clone()), false)
        }
        Expr::FieldAccess { target, field, .. } => make(target, Slot::Field(field.clone()), false),
        Expr::MethodCall {
            target,
            method,
            args,
            ..
        } if method == "get" && !args.is_empty() && steady(&args[0]) => {
            make(target, Slot::Key(args[0].clone()), true)
        }
        _ => None,
    }
}

/// Whether the expressions of one statement (not of the blocks under it) may change what
/// `root` names, in place.
fn changes_in_place(s: &mut Stmt, name: &str, own: &HashSet<String>) -> bool {
    let mut hit = match s {
        Stmt::IndexAssign { target, .. } | Stmt::FieldAssign { target, .. } => {
            root(target) == Some(name)
        }
        _ => false,
    };
    head_exprs(s, &mut |e| {
        crate::desugar::walk_expr(e, &mut |e| match e {
            Expr::MethodCall { target, method, .. }
                if crate::stdlib::is_mutating_list_method(method)
                    || matches!(
                        method.as_str(),
                        "append"
                            | "extend"
                            | "insert"
                            | "remove"
                            | "clear"
                            | "update"
                            | "add"
                            | "discard"
                            | "setdefault"
                            | "sort"
                            | "reverse"
                            | "pop"
                            | "appendleft"
                            | "popleft"
                    ) =>
            {
                hit |= root(target) == Some(name);
            }
            Expr::Call { name: f, args, .. }
                if f.starts_with("__py_")
                    || own.contains(f.as_str())
                    || matches!(f.as_str(), "insort" | "insort_left") =>
            {
                // `__py_call1(f, x)` calls the function `f` holds; `f` stays as it is.
                let skip = usize::from(f.starts_with("__py_call"));
                hit |= args.iter().skip(skip).any(|a| root(a) == Some(name));
            }
            _ => {}
        })
    });
    hit
}

/// The expressions a statement holds itself; the blocks under it are left out.
fn head_exprs(s: &mut Stmt, f: &mut dyn FnMut(&mut Expr)) {
    match s {
        Stmt::Let { value, .. }
        | Stmt::Assign { value, .. }
        | Stmt::CompoundAssign { value, .. }
        | Stmt::Raise { value, .. } => f(value),
        Stmt::IndexAssign {
            target,
            index,
            value,
            ..
        } => {
            f(target);
            f(index);
            f(value);
        }
        Stmt::FieldAssign { target, value, .. } => {
            f(target);
            f(value);
        }
        Stmt::Expr { expr, .. } => f(expr),
        Stmt::Return { value: Some(v), .. } => f(v),
        Stmt::If { cond, .. } | Stmt::While { cond, .. } => f(cond),
        Stmt::For { iter, .. } => f(iter),
        _ => {}
    }
}

fn put_back(a: &Alias, line: usize) -> Stmt {
    let value = Expr::Var(a.name.clone(), line);
    let store = match &a.slot {
        Slot::Key(key) => Stmt::IndexAssign {
            target: a.place.clone(),
            index: key.clone(),
            op: None,
            value,
            line,
        },
        Slot::Field(field) => Stmt::FieldAssign {
            target: a.place.clone(),
            field: field.clone(),
            op: None,
            value,
            line,
        },
        Slot::Whole => Stmt::Assign {
            name: root(&a.place).unwrap_or_default().to_string(),
            value,
            line,
        },
    };
    match (&a.slot, a.by_get) {
        (Slot::Key(key), true) => Stmt::If {
            cond: Expr::MethodCall {
                target: Box::new(a.place.clone()),
                method: "contains".into(),
                args: vec![key.clone()],
                line,
            },
            then_body: vec![store],
            else_body: Vec::new(),
            line,
        },
        _ => store,
    }
}

/// Before a line that only adds to an alias (`h.append(x)`, `heappush(h, x)`), the
/// container lets go of the element, so the alias is its only holder and grows in place;
/// the line after puts it back. Without this every change would copy the element whole.
/// Left out where the line could fail (an error would leave the container without its
/// element) or reads the container itself.
fn release(s: &mut Stmt, a: &Alias, line: usize) -> Option<Stmt> {
    let Stmt::Expr { expr, .. } = s else {
        return None;
    };
    let mut inner: &Expr = expr;
    if let Expr::Call { name, args, .. } = inner {
        if name == crate::desugar::SHOW_MARK && args.len() == 1 {
            inner = &args[0];
        }
    }
    let adds = match inner {
        Expr::MethodCall { target, method, .. } => {
            matches!(&**target, Expr::Var(n, _) if *n == a.name)
                && matches!(
                    method.as_str(),
                    "append" | "push" | "extend" | "add" | "appendleft"
                )
        }
        Expr::Call { name, args, .. } => {
            matches!(name.as_str(), "__py_heappush" | "insort" | "insort_left")
                && matches!(args.first(), Some(Expr::Var(n, _)) if *n == a.name)
        }
        _ => false,
    };
    if !adds {
        return None;
    }
    let holder = root(&a.place)?.to_string();
    let mut reads_holder = false;
    crate::desugar::walk_stmts(std::slice::from_mut(s), &mut |e| {
        if matches!(e, Expr::Var(n, _) if *n == holder) {
            reads_holder = true;
        }
    });
    if reads_holder {
        return None;
    }
    let mut back = put_back(a, line);
    let empty = Expr::UnitLit(line);
    match &mut back {
        Stmt::IndexAssign { value, .. }
        | Stmt::FieldAssign { value, .. }
        | Stmt::Assign { value, .. } => *value = empty,
        Stmt::If { then_body, .. } => match then_body.first_mut() {
            Some(Stmt::IndexAssign { value, .. }) => *value = empty,
            _ => return None,
        },
        _ => return None,
    }
    Some(back)
}

/// What a block, run any number of times, may give another value or change: the names it
/// assigns and the roots it changes in place.
fn touched(stmts: &mut [Stmt], own: &HashSet<String>) -> (BTreeSet<String>, Vec<String>) {
    let mut names = BTreeSet::new();
    let mut roots: Vec<String> = Vec::new();
    crate::habit_lift::assigned_names(stmts, &mut names);
    let mut candidates: BTreeSet<String> = BTreeSet::new();
    crate::desugar::walk_stmts(stmts, &mut |e| {
        if let Expr::Var(n, _) = e {
            candidates.insert(n.clone());
        }
    });
    each_mut(stmts, &mut |s| {
        for c in &candidates {
            if changes_in_place(s, c, own) && !roots.contains(c) {
                roots.push(c.clone());
            }
        }
    });
    (names, roots)
}

fn each_mut(stmts: &mut [Stmt], f: &mut dyn FnMut(&mut Stmt)) {
    for s in stmts {
        f(s);
        match s {
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                each_mut(then_body, f);
                each_mut(else_body, f);
            }
            Stmt::While { body, .. } | Stmt::For { body, .. } => each_mut(body, f),
            Stmt::Try { body, handler, .. } => {
                each_mut(body, f);
                each_mut(handler, f);
            }
            _ => {}
        }
    }
}

/// Drops the aliases a block may break.
fn forget(active: &mut Vec<Alias>, names: &BTreeSet<String>, roots: &[String]) {
    active.retain(|a| {
        if names.contains(&a.name) {
            return false;
        }
        let read = reads(a);
        !read.iter().any(|r| names.contains(r))
            && !roots.iter().any(|r| root(&a.place) == Some(r.as_str()))
    });
}

/// A place written out without its line numbers.
fn shape(e: &Expr) -> String {
    match e {
        Expr::Var(n, _) => n.clone(),
        Expr::IntLit(v, _) => v.to_string(),
        Expr::StrLit(v, _) => format!("{v:?}"),
        Expr::FieldAccess { target, field, .. } => format!("{}.{field}", shape(target)),
        Expr::Index { target, index, .. } => format!("{}[{}]", shape(target), shape(index)),
        Expr::Binary {
            op, left, right, ..
        } => {
            format!("({} {op:?} {})", shape(left), shape(right))
        }
        Expr::Unary { op, expr, .. } => format!("({op:?} {})", shape(expr)),
        Expr::BoolLit(b, _) => b.to_string(),
        _ => format!("?{e:p}"),
    }
}

fn slot(s: &Slot) -> String {
    match s {
        Slot::Key(k) => format!("[{}]", shape(k)),
        Slot::Field(f) => format!(".{f}"),
        Slot::Whole => String::new(),
    }
}

/// The aliases both ways of a branch leave.
fn meet(a: Vec<Alias>, b: Vec<Alias>) -> Vec<Alias> {
    a.into_iter()
        .filter_map(|x| {
            let y = b.iter().find(|y| {
                y.name == x.name
                    && shape(&y.place) == shape(&x.place)
                    && slot(&y.slot) == slot(&x.slot)
            })?;
            Some(Alias {
                by_get: x.by_get || y.by_get,
                ..x
            })
        })
        .collect()
}

/// Walks one block with the aliases that hold at its start; gives those that hold at its
/// end.
fn flow(
    stmts: &mut Vec<Stmt>,
    mut active: Vec<Alias>,
    own: &HashSet<String>,
    params: &BTreeSet<String>,
) -> Vec<Alias> {
    let mut i = 0;
    while i < stmts.len() {
        let line = stmt_line(&stmts[i]);
        // Blocks first, each with the aliases that hold before it.
        let loop_var = match &stmts[i] {
            Stmt::For { var, .. } => Some(Some(var.clone())),
            Stmt::While { .. } => Some(None),
            _ => None,
        };
        if let Some(var) = loop_var {
            let body = match &mut stmts[i] {
                Stmt::While { body, .. } | Stmt::For { body, .. } => body,
                _ => unreachable!(),
            };
            let (names, roots) = touched(body, own);
            let mut inside = active.clone();
            forget(&mut inside, &names, &roots);
            if let Some(var) = &var {
                inside.retain(|a| a.name != *var && !reads(a).contains(var));
                active.retain(|a| a.name != *var && !reads(a).contains(var));
            }
            flow(body, inside, own, params);
            forget(&mut active, &names, &roots);
            i += 1;
            continue;
        }
        match &mut stmts[i] {
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                let a = flow(then_body, active.clone(), own, params);
                let b = flow(else_body, active.clone(), own, params);
                active = meet(a, b);
                i += 1;
                continue;
            }
            Stmt::Try { body, handler, .. } => {
                let (names, roots) = touched(body, own);
                flow(body, active.clone(), own, params);
                let mut before = active.clone();
                forget(&mut before, &names, &roots);
                let after_handler = flow(handler, before.clone(), own, params);
                active = meet(before, after_handler);
                i += 1;
                continue;
            }
            _ => {}
        }
        // A plain statement: does it change an alias in place?
        let mut backs: Vec<Stmt> = Vec::new();
        let mut releases: Vec<Stmt> = Vec::new();
        let names: Vec<String> = active.iter().map(|a| a.name.clone()).collect();
        let mut changed: Vec<String> = Vec::new();
        let mut pending: Vec<String> = Vec::new();
        for (a, name) in active.iter().zip(&names) {
            if !matches!(stmts[i], Stmt::Return { .. } | Stmt::CompoundAssign { .. })
                && changes_in_place(&mut stmts[i], name, own)
            {
                backs.push(put_back(a, line));
                if !changed.contains(name) {
                    changed.push(name.clone());
                }
                pending.extend(root(&a.place).map(str::to_string));
                if let Some(release) = release(&mut stmts[i], a, line) {
                    releases.push(release);
                }
            }
        }
        // A write-back changes its container, which may itself be a name for an element
        // (`acc` of `accounts["ann"]`, and `same = acc`): that one goes back as well.
        while let Some(holder) = pending.pop() {
            if changed.contains(&holder) {
                continue;
            }
            for b in active.iter().filter(|b| b.name == holder) {
                if let Some(r) = root(&b.place) {
                    if !changed.iter().any(|c| c == r) && r != holder {
                        backs.push(put_back(b, line));
                        pending.push(r.to_string());
                    }
                }
            }
            changed.push(holder);
        }
        // What it gives another value or changes.
        let mut set: BTreeSet<String> = BTreeSet::new();
        match &stmts[i] {
            Stmt::Let { name, .. }
            | Stmt::Assign { name, .. }
            | Stmt::CompoundAssign { name, .. } => {
                set.insert(name.clone());
            }
            _ => {}
        }
        let mut changed_roots: Vec<String> = Vec::new();
        let mut candidates: BTreeSet<String> = BTreeSet::new();
        head_exprs(&mut stmts[i], &mut |e| {
            crate::desugar::walk_expr(e, &mut |e| {
                if let Expr::Var(n, _) = e {
                    candidates.insert(n.clone());
                }
            })
        });
        if let Stmt::IndexAssign { target, .. } | Stmt::FieldAssign { target, .. } = &stmts[i] {
            if let Some(r) = root(target) {
                candidates.insert(r.to_string());
            }
        }
        for c in &candidates {
            if !names.contains(c) && changes_in_place(&mut stmts[i], c, own) {
                changed_roots.push(c.clone());
            }
        }
        // `d[k] = x` followed by `h = x` (how `h = d[k] = []` is read) names `d[k]` again.
        let chained = match (&stmts[i], i.checked_sub(1).map(|p| &stmts[p])) {
            (
                Stmt::Assign {
                    name,
                    value: Expr::Var(same, _),
                    ..
                },
                Some(Stmt::IndexAssign {
                    target,
                    index,
                    op: None,
                    value: Expr::Var(stored, _),
                    ..
                }),
            ) if same == stored && same.starts_with("__same_") && steady(index) => alias_of(
                name,
                &Expr::Index {
                    target: Box::new(target.clone()),
                    index: Box::new(index.clone()),
                    line,
                },
            ),
            _ => None,
        };
        let new_alias = match &stmts[i] {
            Stmt::Let { name, value, .. } | Stmt::Assign { name, value, .. } => {
                chained.or_else(|| alias_of(name, value))
            }
            // `d[k] = b` and `obj.items = b`: from here `b` names what was stored.
            Stmt::IndexAssign {
                target,
                index,
                op: None,
                value: Expr::Var(name, _),
                ..
            } if steady(index) => alias_of(
                name,
                &Expr::Index {
                    target: Box::new(target.clone()),
                    index: Box::new(index.clone()),
                    line,
                },
            ),
            Stmt::FieldAssign {
                target,
                field,
                op: None,
                value: Expr::Var(name, _),
                ..
            } => alias_of(
                name,
                &Expr::FieldAccess {
                    target: Box::new(target.clone()),
                    field: field.clone(),
                    line,
                },
            ),
            _ => None,
        };
        // `a = b`: each name follows the other.
        let both = match &stmts[i] {
            Stmt::Let {
                name,
                value: Expr::Var(other, l),
                ..
            }
            | Stmt::Assign {
                name,
                value: Expr::Var(other, l),
                ..
            } if name != other
                && !name.starts_with("__")
                && !other.starts_with("__")
                && !own.contains(name.as_str())
                && !own.contains(other.as_str()) =>
            {
                Some((name.clone(), other.clone(), *l))
            }
            _ => None,
        };
        forget(&mut active, &set, &changed_roots);
        if let Some(a) = new_alias {
            if !reads(&a).contains(&a.name) {
                active.push(a);
            }
        }
        if let Some((name, other, l)) = both {
            for (x, y) in [(&name, &other), (&other, &name)] {
                // A parameter given a new value is no longer the caller's: it is left as
                // it is.
                if params.contains(y) {
                    continue;
                }
                active.push(Alias {
                    name: x.clone(),
                    place: Expr::Var(y.clone(), l),
                    slot: Slot::Whole,
                    by_get: false,
                });
            }
        }
        let n = backs.len();
        for (k, b) in backs.into_iter().enumerate() {
            stmts.insert(i + 1 + k, b);
        }
        let r = releases.len();
        for (k, b) in releases.into_iter().enumerate() {
            stmts.insert(i + k, b);
        }
        i += 1 + n + r;
    }
    active
}

fn stmt_line(s: &Stmt) -> usize {
    match s {
        Stmt::Let { line, .. }
        | Stmt::Assign { line, .. }
        | Stmt::CompoundAssign { line, .. }
        | Stmt::IndexAssign { line, .. }
        | Stmt::FieldAssign { line, .. }
        | Stmt::If { line, .. }
        | Stmt::While { line, .. }
        | Stmt::For { line, .. }
        | Stmt::Return { line, .. }
        | Stmt::Expr { line, .. }
        | Stmt::Try { line, .. }
        | Stmt::Raise { line, .. } => *line,
        _ => 0,
    }
}
