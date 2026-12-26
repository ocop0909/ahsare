//! `any` and `all` of a generator stop at the first element that settles the answer, in a
//! program read by Python's rules (docs/DESIGN_V193.md).
//!
//! Python's `any(f(x) for x in xs)` takes the elements of the generator one by one and stops
//! at the first true one (`all` at the first false one): `f` is not called for the rest. The
//! parser reads a generator as the list of its elements, so every `f(x)` ran, and the work
//! grew with the whole list. Where such a call is worked out first in its statement (the
//! condition of an `if`, the value of `x = ...`, `return ...` or a statement of its own, or
//! what each of these works out first: the left side of an operator, the first value of a
//! `print` or a list, the condition of `a if c else b`), it becomes a loop just before the
//! statement (at the head of the loop's body for the condition of a `while`):
//!
//! ```text
//! __lazy_1 = False                       # True for all
//! for x in xs:
//!     if cond:                           # the generator's `if`, when it has one
//!         if f(x):                       # `if not f(x):` for all
//!             __lazy_1 = True            # False for all
//!             break
//! ```
//!
//! and the call is `__lazy_1`. A loop's name belongs to its loop, as a generator's does. The
//! parser has already named such a call `__py_anyg` or `__py_allg` (docs/DESIGN_V196.md): in
//! any other place that helper takes the elements one at a time.

use crate::ast::*;
use crate::desugar::walk_program_exprs;
use crate::parser::{ALL_GEN, ANY_GEN};

pub(crate) fn lazy_any_all(program: &mut Program) {
    let mut marked = false;
    walk_program_exprs(program, &mut |e| {
        if let Expr::Call { line, .. } = e {
            marked |= *line & LAZY_CALL_LINE != 0;
        }
    });
    if !marked {
        return;
    }
    let own = program
        .functions
        .iter()
        .any(|f| f.name == "any" || f.name == "all");
    if !own {
        let mut n = 0usize;
        for f in &mut program.functions {
            block(&mut f.body, &mut n);
        }
        block(&mut program.top_stmts, &mut n);
    }
    walk_program_exprs(program, &mut |e| {
        if let Expr::Call { line, .. } = e {
            *line &= !LAZY_CALL_LINE;
        }
    });
}

fn block(stmts: &mut Vec<Stmt>, n: &mut usize) {
    let mut out = Vec::with_capacity(stmts.len() + 2);
    for mut s in std::mem::take(stmts) {
        match &mut s {
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                block(then_body, n);
                block(else_body, n);
            }
            Stmt::While { body, .. } | Stmt::For { body, .. } => block(body, n),
            Stmt::Try { body, handler, .. } => {
                block(body, n);
                block(handler, n);
            }
            _ => {}
        }
        // `while any(...):` works the call out at the head of each pass.
        if let Stmt::While { cond, body, line } = &mut s {
            if first_lazy(cond).is_some() {
                let line = *line;
                let test = std::mem::replace(cond, Expr::BoolLit(true, line));
                let mut head = vec![Stmt::If {
                    cond: Expr::Unary {
                        op: UnaryOp::Not,
                        expr: Box::new(test),
                        line,
                    },
                    then_body: vec![Stmt::Break { line }],
                    else_body: Vec::new(),
                    line,
                }];
                block(&mut head, n);
                head.append(body);
                *body = head;
            }
        }
        let slot = match &mut s {
            Stmt::If { cond, .. } => Some(cond),
            Stmt::Let { value, .. } | Stmt::Assign { value, .. } => Some(value),
            Stmt::Return {
                value: Some(value), ..
            } => Some(value),
            Stmt::Expr { expr, .. } => Some(expr),
            _ => None,
        };
        if let Some(e) = slot {
            if let Some(lazy) = first_lazy(e) {
                *n += 1;
                let name = format!("__lazy_{n}");
                let line = expr_line(lazy);
                let call = std::mem::replace(lazy, Expr::Var(name.clone(), line));
                out.extend(as_loop(call, name, n));
            }
        }
        out.push(s);
    }
    *stmts = out;
}

fn expr_line(e: &Expr) -> usize {
    match e {
        Expr::Call { line, .. } => *line & !LAZY_CALL_LINE,
        _ => 0,
    }
}

/// A marked call of `any` or `all` over a comprehension of one name.
fn is_lazy(e: &Expr) -> bool {
    matches!(e, Expr::Call { name, args, line }
        if *line & LAZY_CALL_LINE != 0
            && matches!(name.as_str(), "any" | "all" | ALL_GEN | ANY_GEN)
            && matches!(args.as_slice(), [Expr::ListComp { vars, .. }] if vars.len() == 1))
}

/// The marked call worked out first in `e`, if any.
fn first_lazy(e: &mut Expr) -> Option<&mut Expr> {
    if is_lazy(e) {
        return Some(e);
    }
    match e {
        // What each of these works out first.
        Expr::Unary { expr, .. } => first_lazy(expr),
        Expr::Binary { left, .. } => first_lazy(left),
        Expr::Index { target, .. } => first_lazy(target),
        Expr::Cond { cond, .. } => first_lazy(cond),
        Expr::ListComp { iter, .. } => first_lazy(iter),
        // `print(any(...))` shows each value through `__py_str`.
        Expr::Call { name, args, .. } if matches!(name.as_str(), "__py_str" | "str" | "bool") => {
            args.first_mut().and_then(first_lazy)
        }
        Expr::ListLit(items, _) | Expr::Print { args: items, .. } => {
            items.first_mut().and_then(first_lazy)
        }
        _ => None,
    }
}

/// The loop that works out `call` into the name `name`.
fn as_loop(call: Expr, name: String, n: &mut usize) -> Vec<Stmt> {
    let Expr::Call {
        name: which,
        mut args,
        line,
    } = call
    else {
        unreachable!("first_lazy finds calls");
    };
    let line = line & !LAZY_CALL_LINE;
    let Some(Expr::ListComp {
        item,
        mut vars,
        iter,
        cond,
        ..
    }) = args.pop()
    else {
        unreachable!("first_lazy finds a comprehension");
    };
    let any = which == "any" || which == ANY_GEN;
    let test = if any {
        *item
    } else {
        Expr::Unary {
            op: UnaryOp::Not,
            expr: item,
            line,
        }
    };
    let found = vec![
        Stmt::Assign {
            name: name.clone(),
            value: Expr::BoolLit(any, line),
            line,
        },
        Stmt::Break { line },
    ];
    let mut body = vec![Stmt::If {
        cond: test,
        then_body: found,
        else_body: Vec::new(),
        line,
    }];
    if let Some(cond) = cond {
        body = vec![Stmt::If {
            cond: *cond,
            then_body: body,
            else_body: Vec::new(),
            line,
        }];
    }
    // A generator inside the generator's own item or condition.
    block(&mut body, n);
    vec![
        Stmt::Let {
            name,
            ty: None,
            value: Expr::BoolLit(!any, line),
            line,
        },
        Stmt::For {
            var: vars.pop().expect("one name"),
            iter: *iter,
            body,
            line,
        },
    ]
}
