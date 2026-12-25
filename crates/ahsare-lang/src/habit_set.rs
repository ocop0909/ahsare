//! Sets kept as maps, in a program read by Python's rules (docs/DESIGN_V59.md).
//!
//! A set is a list of distinct values, so `v in seen` walks the whole list and `seen.add(v)`
//! walks it again before adding: a loop that fills a set of 150,000 values took ten seconds
//! where Python takes forty milliseconds. Most sets in programs a model writes are used in a
//! few ways only: made empty or from values, given values with `add`, asked `v in s`, counted
//! with `len`, walked with `for`. A name used in no other way anywhere in the program is kept
//! as a map from each value to `true`: a map answers `in` by its hash index, walks its keys
//! in insertion order in a `.py` file, and counts them, so the program prints what it
//! printed before. A name used any other way (printed, passed, returned, combined with `|`)
//! stays a list.

use crate::ast::*;
use std::collections::BTreeSet;

pub(crate) fn sets_as_maps(program: &mut Program, own: &BTreeSet<String>) {
    // `set` of the program's own is left alone.
    if own.contains("set") {
        return;
    }
    let mut names: BTreeSet<String> = BTreeSet::new();
    crate::desugar::walk_program_stmts(program, &mut |s| {
        if let Stmt::Let { name, value, .. } | Stmt::Assign { name, value, .. } = s {
            if constructor(value).is_some() {
                names.insert(name.clone());
            }
        }
    });
    if names.is_empty() {
        return;
    }
    for name in names {
        if qualifies(program, &name) {
            rewrite(program, &name);
        }
    }
}

/// What `set()`, `{a, b}` and `set(xs)` hold: `Some(None)` for an empty set, the written-out
/// values, or the values of one expression.
enum Made<'a> {
    Empty,
    Values(&'a [Expr]),
    From(&'a Expr),
}

fn constructor(e: &Expr) -> Option<Made<'_>> {
    match e {
        Expr::Call { name, args, .. } if name == "set" => match args.as_slice() {
            [] => Some(Made::Empty),
            [x] if !is_named(x) => Some(Made::From(x)),
            _ => None,
        },
        Expr::ModelInit { name, fields, .. } if name == "set" && fields.is_empty() => {
            Some(Made::Empty)
        }
        Expr::Call { name, args, .. } if name == crate::habit_calls::UNIQUE_FN => {
            match args.as_slice() {
                [Expr::ListLit(items, _)] => Some(Made::Values(items)),
                // `{f(x) for x in xs}`.
                [x] => Some(Made::From(x)),
                _ => None,
            }
        }
        _ => None,
    }
}

/// The members of `{1, 2, 3}`. CPython keeps three constants or more as a frozenset and
/// makes the set from that one, which shows in the order it walks the numbers.
pub(crate) fn written_out(items: Vec<Expr>, line: usize) -> Expr {
    let constant = |e: &Expr| match e {
        Expr::IntLit(..) | Expr::FloatLit(..) | Expr::BoolLit(..) | Expr::StrLit(..) => true,
        Expr::Unary {
            op: UnaryOp::Neg,
            expr,
            ..
        } => matches!(**expr, Expr::IntLit(..) | Expr::FloatLit(..)),
        _ => false,
    };
    let kept = items.len() > 2 && items.iter().all(constant);
    let list = Expr::ListLit(items, line);
    if !kept {
        return list;
    }
    // The compiler keeps that frozenset as one made again from its own members in the order
    // it walks them; the set is then a copy of it (docs/DESIGN_V134.md).
    let set = |arg: Expr| Expr::Call {
        name: crate::pyrt::SET_FN.to_string(),
        args: vec![arg],
        line,
    };
    set(Expr::MethodCall {
        target: Box::new(set(list)),
        method: "keys".to_string(),
        args: Vec::new(),
        line,
    })
}

fn is_named(e: &Expr) -> bool {
    matches!(e, Expr::Call { name, .. } if name == crate::habit_calls::NAMED)
}

/// Whether every use of `name` in the program is one a map answers as the set did.
fn qualifies(program: &mut Program, name: &str) -> bool {
    if program.globals.iter().any(|g| g.name == name)
        || program.models.iter().any(|m| m.name == name)
        || program.functions.iter().any(|f| f.name == name)
        || program
            .functions
            .iter()
            .any(|f| f.params.iter().any(|p| p.name == name))
    {
        return false;
    }
    let mut ok = true;
    // Every Var of the name, and the ones in a use that is allowed.
    let mut seen = 0usize;
    let mut allowed = 0usize;
    crate::desugar::walk_program_exprs(program, &mut |e| match e {
        Expr::Var(n, _) if n == name => seen += 1,
        Expr::MethodCall {
            target,
            method,
            args,
            ..
        } if is_var(target, name) => {
            // `v in s` is read as `s.contains(v)`; `s.discard(v)` works on a map's keys.
            if ((method == "contains" || method == "discard") && args.len() == 1)
                || (method == "len" && args.is_empty())
            {
                allowed += 1;
            }
        }
        Expr::Call { name: f, args, .. } if f == "len" && args.len() == 1 => {
            if is_var(&args[0], name) {
                allowed += 1;
            }
        }
        Expr::ListComp { vars, iter, .. } => {
            if vars.iter().any(|v| v == name) {
                ok = false;
            }
            // `[x for x in s]` walks the keys.
            if is_var(iter, name) {
                allowed += 1;
            }
        }
        _ => {}
    });
    crate::desugar::walk_program_stmts(program, &mut |s| match s {
        Stmt::Let { name: n, value, .. } | Stmt::Assign { name: n, value, .. } if n == name => {
            match constructor(value) {
                // The values of `set(xs)` are read once more by the map.
                Some(_) => {}
                None => ok = false,
            }
        }
        Stmt::CompoundAssign { name: n, .. } if n == name => ok = false,
        Stmt::For { var, iter, .. } => {
            if var == name {
                ok = false;
            }
            if is_var(iter, name) {
                allowed += 1;
            }
        }
        Stmt::Try {
            err_name: Some(e), ..
        } if e == name => ok = false,
        Stmt::Expr { expr, .. } if added(expr, name).is_some() => allowed += 1,
        _ => {}
    });
    // Whatever else is done with the name, what it holds is a set.
    let _ = (seen, allowed);
    ok
}

/// The value of a line that is only `s.add(v)` (a line's value is shown: `__show(..)`).
fn added<'a>(e: &'a Expr, name: &str) -> Option<&'a Expr> {
    match e {
        Expr::Call { name: f, args, .. } if f == "__show" && args.len() == 1 => {
            added(&args[0], name)
        }
        Expr::MethodCall {
            target,
            method,
            args,
            ..
        } if is_var(target, name) && method == "add" && args.len() == 1 => Some(&args[0]),
        _ => None,
    }
}

fn is_var(e: &Expr, name: &str) -> bool {
    matches!(e, Expr::Var(n, _) if n == name)
}

fn rewrite(program: &mut Program, name: &str) {
    crate::desugar::walk_program_stmts(program, &mut |s| {
        let line = s.line();
        match s {
            Stmt::Let { name: n, value, .. } | Stmt::Assign { name: n, value, .. } if n == name => {
                let made = match constructor(value) {
                    Some(Made::Empty) => Expr::ListLit(Vec::new(), line),
                    Some(Made::Values(items)) => written_out(items.to_vec(), line),
                    Some(Made::From(x)) => x.clone(),
                    None => return,
                };
                let new = Expr::Call {
                    name: crate::pyrt::SET_FN.to_string(),
                    args: vec![made],
                    line,
                };
                *value = new;
            }
            Stmt::Expr { expr, .. } if added(expr, name).is_some() => {
                let value = added(expr, name).cloned().unwrap_or(Expr::UnitLit(line));
                *s = Stmt::IndexAssign {
                    target: Expr::Var(name.to_string(), line),
                    index: value,
                    op: None,
                    value: Expr::BoolLit(true, line),
                    line,
                };
            }
            _ => {}
        }
    });
}
