//! `defaultdict` and `Counter` (docs/DESIGN_V30.md), read as plain maps.
//!
//! `d = defaultdict(list)` is `d = {}`, and the default comes in where the program reaches
//! for a key: before a line that changes `d[k]` (`d[k] += 1`, `d[k].append(x)`) or reads it,
//! `if not d.contains(k): d[k] = []` puts the default in, as Python does. Where the key
//! belongs to a comprehension, a read is `d.get(k, [])`. A `Counter` is a map of counts:
//! `Counter(xs)` counts, a read of a missing key is `0` and puts nothing in, `most_common`,
//! `update`, `total` and `elements` are helpers.

use crate::ast::*;
use std::collections::{BTreeMap, BTreeSet};

/// What each name or field given a `defaultdict` or a `Counter` defaults to.
#[derive(Default)]
struct Kinds {
    defaults: BTreeMap<String, Expr>,
    counters: BTreeSet<String>,
}

pub(crate) fn default_maps(program: &mut Program, own: &BTreeSet<String>) {
    let mut kinds = Kinds::default();
    let mut found = false;
    crate::desugar::walk_program_exprs(program, &mut |e| match e {
        Expr::Call { name, .. } => {
            found |= (name == "defaultdict" || name == "Counter") && !own.contains(name);
        }
        Expr::ModelInit { name, .. } => found |= name == "defaultdict" && !own.contains(name),
        _ => {}
    });
    if !found {
        return;
    }
    // The names and fields first, then the calls themselves.
    crate::desugar::walk_program_stmts(program, &mut |s| {
        let (place, value) = match s {
            Stmt::Let { name, value, .. } | Stmt::Assign { name, value, .. } => {
                (name.clone(), value)
            }
            Stmt::FieldAssign {
                field,
                value,
                op: None,
                ..
            } => (format!(".{field}"), value),
            _ => return,
        };
        match value {
            Expr::Call { name, args, line } if name == "defaultdict" && !own.contains(name) => {
                if let Some(d) = args.first().and_then(|f| default_of(f, *line)) {
                    kinds.defaults.insert(place, d);
                }
            }
            // `defaultdict(lambda: x)` reads as a record with the field `lambda`.
            Expr::ModelInit { name, fields, .. }
                if name == "defaultdict" && !own.contains(name) =>
            {
                if let [(field, body)] = fields.as_slice() {
                    if field == "lambda" {
                        kinds.defaults.insert(place, body.clone());
                    }
                }
            }
            Expr::Call { name, .. } if name == "Counter" && !own.contains(name) => {
                kinds.counters.insert(place.clone());
                kinds.defaults.insert(place, Expr::IntLit(0, 0));
            }
            _ => {}
        }
    });
    crate::desugar::walk_program_exprs(program, &mut |e| {
        if let Expr::ModelInit { name, line, .. } = e {
            if name == "defaultdict" && !own.contains(name.as_str()) {
                *e = Expr::MapLit(Vec::new(), *line);
            }
            return;
        }
        let Expr::Call { name, args, line } = e else {
            return;
        };
        if own.contains(name.as_str()) {
            return;
        }
        let line = *line;
        if name == "defaultdict" {
            // `defaultdict(int, {"a": 1})` starts from the map given.
            *e = match args.get(1) {
                Some(start) => start.clone(),
                None => Expr::MapLit(Vec::new(), line),
            };
        } else if name == "Counter" {
            *e = match args.first() {
                Some(xs) => Expr::Call {
                    name: "__py_counter".into(),
                    args: vec![xs.clone()],
                    line,
                },
                None => Expr::MapLit(Vec::new(), line),
            };
        }
    });
    if kinds.defaults.is_empty() {
        return;
    }
    // The methods of a `Counter`.
    crate::desugar::walk_program_exprs(program, &mut |e| {
        let Expr::MethodCall {
            target,
            method,
            args,
            line,
        } = e
        else {
            return;
        };
        let Some(place) = place_of(target) else {
            return;
        };
        if !kinds.counters.contains(&place) {
            return;
        }
        let helper = match method.as_str() {
            "most_common" => "__py_most_common",
            "update" => "__py_counter_update",
            "subtract" => "__py_counter_subtract",
            "total" => "__py_counter_total",
            "elements" => "__py_counter_elements",
            _ => return,
        };
        let mut all = vec![(**target).clone()];
        all.append(args);
        if helper == "__py_most_common" && all.len() == 1 {
            all.push(Expr::UnitLit(*line));
        }
        *e = Expr::Call {
            name: helper.into(),
            args: all,
            line: *line,
        };
    });
    for f in &mut program.functions {
        fill(&mut f.body, &kinds);
    }
    fill(&mut program.top_stmts, &kinds);
}

/// `int` is `0`, `list` is `[]`, `lambda: x` is `x`, a function of the program is its call.
fn default_of(factory: &Expr, line: usize) -> Option<Expr> {
    if let Some((params, body)) = crate::habit_calls::lambda_parts(factory) {
        return params.is_empty().then_some(body);
    }
    let name = match factory {
        Expr::Var(n, _) => n.as_str(),
        Expr::Call { name, args, .. } if args.is_empty() => name.as_str(),
        _ => return None,
    };
    Some(match name {
        "int" => Expr::IntLit(0, line),
        "float" => Expr::FloatLit(0.0, line),
        "str" => Expr::StrLit(String::new(), line),
        "bool" => Expr::BoolLit(false, line),
        "list" | "set" | "deque" => Expr::ListLit(Vec::new(), line),
        "dict" => Expr::MapLit(Vec::new(), line),
        other => Expr::Call {
            name: other.to_string(),
            args: Vec::new(),
            line,
        },
    })
}

/// `d` or `self.d`, as the table above keeps it.
fn place_of(e: &Expr) -> Option<String> {
    match e {
        Expr::Var(n, _) => Some(n.clone()),
        Expr::FieldAccess { field, .. } => Some(format!(".{field}")),
        _ => None,
    }
}

fn steady(e: &Expr) -> bool {
    match e {
        Expr::Var(..) | Expr::IntLit(..) | Expr::StrLit(..) | Expr::BoolLit(..) => true,
        Expr::Index { target, index, .. } => steady(target) && steady(index),
        Expr::FieldAccess { target, .. } => steady(target),
        Expr::Binary { left, right, .. } => steady(left) && steady(right),
        Expr::Unary { expr, .. } => steady(expr),
        Expr::ListLit(items, _) => items.iter().all(steady),
        _ => false,
    }
}

fn vars_in(e: &Expr, out: &mut BTreeSet<String>) {
    let mut e = e.clone();
    crate::desugar::walk_expr(&mut e, &mut |x| {
        if let Expr::Var(n, _) = x {
            out.insert(n.clone());
        }
    });
}

/// Puts the defaults in before each line that reaches for a key of such a map.
fn fill(stmts: &mut Vec<Stmt>, kinds: &Kinds) {
    let mut i = 0;
    while i < stmts.len() {
        match &mut stmts[i] {
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                fill(then_body, kinds);
                fill(else_body, kinds);
            }
            Stmt::While { body, .. } | Stmt::For { body, .. } => fill(body, kinds),
            Stmt::Try { body, handler, .. } => {
                fill(body, kinds);
                fill(handler, kinds);
            }
            _ => {}
        }
        let line = stmts[i].line();
        // A key worked out by a call (`d[len(w)].append(w)`) is worked out once, before the
        // line, so that the default can be put in under it.
        let hoisted = hoist_keys(&mut stmts[i], kinds, line);
        let h = hoisted.len();
        for (k, s) in hoisted.into_iter().enumerate() {
            stmts.insert(i + k, s);
        }
        i += h;
        let in_loop_head = matches!(stmts[i], Stmt::While { .. });
        let mut ensure: Vec<(Expr, Expr, Expr)> = Vec::new();
        head(&mut stmts[i], &mut |e| {
            // Names a comprehension binds in this line: a key that reads one cannot be put in
            // before the line.
            let mut bound = BTreeSet::new();
            let mut probe = e.clone();
            crate::desugar::walk_expr(&mut probe, &mut |x| {
                if let Expr::ListComp { vars, .. } = x {
                    bound.extend(vars.iter().cloned());
                }
            });
            crate::desugar::walk_expr(e, &mut |x| {
                let Expr::Index {
                    target,
                    index,
                    line,
                } = x
                else {
                    return;
                };
                let Some(place) = place_of(target) else {
                    return;
                };
                let Some(default) = kinds.defaults.get(&place) else {
                    return;
                };
                let mut names = BTreeSet::new();
                vars_in(index, &mut names);
                let local = names.iter().any(|n| bound.contains(n));
                let counter = kinds.counters.contains(&place);
                // Python puts the default in on any read; a key worked out inside a
                // comprehension or a loop's condition only gets it.
                if counter || local || in_loop_head || !steady(index) || !steady(target) {
                    // A read: the default, and nothing put in.
                    *x = Expr::MethodCall {
                        target: target.clone(),
                        method: "get".into(),
                        args: vec![(**index).clone(), default.clone()],
                        line: *line,
                    };
                } else if !ensure
                    .iter()
                    .any(|(t, k, _)| same(t, target) && same(k, index))
                {
                    ensure.push(((**target).clone(), (**index).clone(), default.clone()));
                }
            });
        });
        // The place a line changes: `d[k] += 1`, `d[k] = d[k] + 1`, `d[k].append(x)`.
        for (target, index) in changed_key(&stmts[i]) {
            if let Some(place) = place_of(&target) {
                if let Some(default) = kinds.defaults.get(&place) {
                    if steady(&index)
                        && steady(&target)
                        && !ensure
                            .iter()
                            .any(|(t, k, _)| same(t, &target) && same(k, &index))
                    {
                        ensure.push((target, index, default.clone()));
                    }
                }
            }
        }
        let n = ensure.len();
        for (k, (target, index, default)) in ensure.into_iter().enumerate() {
            stmts.insert(
                i + k,
                Stmt::If {
                    cond: Expr::Unary {
                        op: UnaryOp::Not,
                        expr: Box::new(Expr::MethodCall {
                            target: Box::new(target.clone()),
                            method: "contains".into(),
                            args: vec![index.clone()],
                            line,
                        }),
                        line,
                    },
                    then_body: vec![Stmt::IndexAssign {
                        target,
                        index,
                        op: None,
                        value: default,
                        line,
                    }],
                    else_body: Vec::new(),
                    line,
                },
            );
        }
        i += 1 + n;
    }
}

fn hoist_keys(s: &mut Stmt, kinds: &Kinds, line: usize) -> Vec<Stmt> {
    let mut out: Vec<Stmt> = Vec::new();
    if matches!(s, Stmt::While { .. }) {
        return out;
    }
    let take = |index: &mut Expr, out: &mut Vec<Stmt>| {
        let name = format!("__dk_{line}_{}", out.len());
        let value = std::mem::replace(index, Expr::Var(name.clone(), line));
        out.push(Stmt::Let {
            name,
            ty: None,
            value,
            line,
        });
    };
    let wanted = |target: &Expr, index: &Expr| {
        place_of(target)
            .is_some_and(|p| kinds.defaults.contains_key(&p) && !kinds.counters.contains(&p))
            && !steady(index)
            && steady(target)
            && !has_comprehension(index)
    };
    match s {
        Stmt::IndexAssign {
            target,
            index,
            op: Some(_),
            ..
        } if wanted(target, index)
            || (place_of(target).is_some_and(|p| kinds.counters.contains(&p))
                && !steady(index)
                && steady(target)
                && !has_comprehension(index)) =>
        {
            take(index, &mut out)
        }
        Stmt::IndexAssign { target, .. } | Stmt::FieldAssign { target, .. } => {
            if let Expr::Index {
                target: t,
                index: k,
                ..
            } = target
            {
                if wanted(t, k) {
                    take(k, &mut out);
                }
            }
        }
        _ => {}
    }
    head(s, &mut |e| {
        if has_comprehension(e) {
            return;
        }
        crate::desugar::walk_expr(e, &mut |x| {
            if let Expr::MethodCall { target, .. } = x {
                if let Expr::Index {
                    target: t,
                    index: k,
                    ..
                } = &mut **target
                {
                    if wanted(t, k) {
                        take(k, &mut out);
                    }
                }
            }
        })
    });
    out
}

fn has_comprehension(e: &Expr) -> bool {
    let mut found = false;
    let mut probe = e.clone();
    crate::desugar::walk_expr(&mut probe, &mut |x| {
        found |= matches!(x, Expr::ListComp { .. });
    });
    found
}

/// The element a line changes with `op=`, or whose own element or field it sets.
fn changed_key(s: &Stmt) -> Vec<(Expr, Expr)> {
    let mut out = Vec::new();
    match s {
        Stmt::IndexAssign {
            target, index, op, ..
        } => {
            if let Expr::Index {
                target: t,
                index: k,
                ..
            } = target
            {
                out.push(((**t).clone(), (**k).clone()));
            }
            if op.is_some() {
                out.push((target.clone(), index.clone()));
            }
        }
        Stmt::FieldAssign {
            target:
                Expr::Index {
                    target: t,
                    index: k,
                    ..
                },
            ..
        } => out.push(((**t).clone(), (**k).clone())),
        _ => {}
    }
    out
}

fn same(a: &Expr, b: &Expr) -> bool {
    shape(a) == shape(b)
}

/// A key or place written out without its line numbers.
fn shape(e: &Expr) -> String {
    match e {
        Expr::Var(n, _) => n.clone(),
        Expr::IntLit(v, _) => v.to_string(),
        Expr::StrLit(v, _) => format!("{v:?}"),
        Expr::BoolLit(b, _) => b.to_string(),
        Expr::FieldAccess { target, field, .. } => format!("{}.{field}", shape(target)),
        Expr::Index { target, index, .. } => format!("{}[{}]", shape(target), shape(index)),
        Expr::Binary {
            op, left, right, ..
        } => format!("({} {op:?} {})", shape(left), shape(right)),
        Expr::Unary { op, expr, .. } => format!("({op:?} {})", shape(expr)),
        Expr::ListLit(items, _) => {
            format!(
                "[{}]",
                items.iter().map(shape).collect::<Vec<_>>().join(",")
            )
        }
        _ => format!("?{e:p}"),
    }
}

/// The expressions a statement holds itself; the blocks under it are left out.
fn head(s: &mut Stmt, f: &mut dyn FnMut(&mut Expr)) {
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
            // The element being set is no read; what it is set in, and the value, are.
            if let Expr::Index {
                target: t,
                index: k,
                ..
            } = target
            {
                f(t);
                f(k);
            } else {
                f(target);
            }
            f(index);
            f(value);
        }
        Stmt::FieldAssign { target, value, .. } => {
            if let Expr::Index {
                target: t,
                index: k,
                ..
            } = target
            {
                f(t);
                f(k);
            } else {
                f(target);
            }
            f(value);
        }
        Stmt::Expr { expr, .. } => f(expr),
        Stmt::Return { value: Some(v), .. } => f(v),
        Stmt::If { cond, .. } | Stmt::While { cond, .. } => f(cond),
        Stmt::For { iter, .. } => f(iter),
        _ => {}
    }
}
