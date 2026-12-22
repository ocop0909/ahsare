//! A program read by Python's rules (docs/DESIGN_V25.md): a file whose name ends in `.py`,
//! or that holds the line `# ahsare: python`. Where Python and Ahsare give another result
//! for the same text without a word, such a program gets Python's. The strings are the
//! lexer's part (`lexer::StrStyle`); this pass takes the operators:
//!
//! - `a / b` divides as numbers with a fraction (`7 / 2` is `3.5`): the divisor is made a
//!   `Float`, so every engine runs the division it already has.
//! - `a % b` takes the sign of `b` (`-7 % 3` is `2`): `((a % b) + b) % b`, for a `b` that
//!   reads the same twice.
//! - `a or b` and `a and b` give one of their values (`name or "anonymous"`), not a Bool,
//!   where the result is used as a value. In the condition of an `if` or a `while` they
//!   stay as they are: only the truth is used there.

use crate::ast::{BinOp, CompoundOp, Expr, Program, Stmt, UnaryOp};

/// The pass: every function and the script. A function the program declares itself under
/// the name `str` or `repr` keeps its call.
pub(crate) fn python_rules(program: &mut Program) {
    let own: Vec<String> = program.functions.iter().map(|f| f.name.clone()).collect();
    SHOWN_OWN.with(|o| *o.borrow_mut() = own);
    for f in &mut program.functions {
        stmts(&mut f.body);
    }
    stmts(&mut program.top_stmts);
    for g in &mut program.globals {
        value(&mut g.init);
    }
    SHOWN_OWN.with(|o| o.borrow_mut().clear());
    // Maps walk in the order their keys came in (docs/DESIGN_V31.md).
    program.top_stmts.insert(
        0,
        Stmt::Expr {
            expr: Expr::Call {
                name: crate::pyrt::ORDER_FN.into(),
                args: Vec::new(),
                line: 0,
            },
            line: 0,
        },
    );
}

thread_local! {
    /// The functions the program being read declares.
    static SHOWN_OWN: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn declared(name: &str) -> bool {
    SHOWN_OWN.with(|o| o.borrow().iter().any(|n| n == name))
}

/// `x` as Python's `print`, `str` and f-strings show it.
fn shown(x: &mut Expr, line: usize) {
    if matches!(x, Expr::StrLit(..) | Expr::StrInterp(..)) {
        return;
    }
    let inner = std::mem::replace(x, Expr::UnitLit(line));
    *x = Expr::Call {
        name: crate::pyrt::STR_FN.to_string(),
        args: vec![inner],
        line,
    };
}

fn stmts(body: &mut [Stmt]) {
    for s in body.iter_mut() {
        stmt(s);
    }
}

fn stmt(s: &mut Stmt) {
    match s {
        Stmt::Let { value: v, .. } | Stmt::Assign { value: v, .. } => value(v),
        Stmt::CompoundAssign {
            name,
            op,
            value: v,
            line,
        } => {
            value(v);
            match op {
                CompoundOp::DivAssign => to_float(v),
                CompoundOp::RemAssign if is_pure(v) => {
                    let line = *line;
                    let left = Expr::Var(name.clone(), line);
                    let right = std::mem::replace(v, Expr::UnitLit(line));
                    let new = floored_rem(left, right, line);
                    *s = Stmt::Assign {
                        name: std::mem::take(name),
                        value: new,
                        line,
                    };
                }
                _ => {}
            }
        }
        Stmt::IndexAssign {
            target,
            index,
            op,
            value: v,
            ..
        } => {
            value(target);
            value(index);
            value(v);
            if matches!(op, Some(CompoundOp::DivAssign)) {
                to_float(v);
            }
        }
        Stmt::FieldAssign {
            target,
            op,
            value: v,
            ..
        } => {
            value(target);
            value(v);
            if matches!(op, Some(CompoundOp::DivAssign)) {
                to_float(v);
            }
        }
        Stmt::If {
            cond: c,
            then_body,
            else_body,
            ..
        } => {
            cond(c);
            stmts(then_body);
            stmts(else_body);
        }
        Stmt::While { cond: c, body, .. } => {
            cond(c);
            stmts(body);
        }
        Stmt::For { iter, body, .. } => {
            value(iter);
            stmts(body);
        }
        Stmt::Return { value: Some(v), .. } => value(v),
        Stmt::Expr { expr, .. } | Stmt::Raise { value: expr, .. } => value(expr),
        Stmt::Try { body, handler, .. } => {
            stmts(body);
            stmts(handler);
        }
        Stmt::Return { value: None, .. } | Stmt::Break { .. } | Stmt::Continue { .. } => {}
    }
}

/// An expression whose truth is all that is used.
fn cond(e: &mut Expr) {
    match e {
        Expr::Binary {
            op: BinOp::And | BinOp::Or,
            left,
            right,
            ..
        } => {
            cond(left);
            cond(right);
        }
        Expr::Unary {
            op: UnaryOp::Not,
            expr,
            ..
        } => cond(expr),
        _ => value(e),
    }
}

/// An expression whose value is used.
fn value(e: &mut Expr) {
    crate::desugar::walk_expr(e, &mut |x| {
        let replaced = match x {
            Expr::Print { args, line } => {
                let line = *line;
                args.iter_mut().for_each(|a| shown(a, line));
                None
            }
            Expr::StrInterp(parts, line) => {
                let line = *line;
                for p in parts.iter_mut() {
                    if let crate::ast::InterpPart::Expr(inner) = p {
                        shown(inner, line);
                    }
                }
                None
            }
            // `sum(n > 4 for n in xs)` counts: `True` is 1 there.
            Expr::Call { name, args, .. }
                if name == "sum"
                    && !declared(name)
                    && matches!(args.as_slice(), [Expr::ListComp { item, .. }] if is_truth(item)) =>
            {
                if let Expr::ListComp { item, line, .. } = &mut args[0] {
                    let line = *line;
                    let truth = std::mem::replace(&mut **item, Expr::UnitLit(line));
                    **item = Expr::Cond {
                        cond: Box::new(truth),
                        then_expr: Box::new(Expr::IntLit(1, line)),
                        else_expr: Box::new(Expr::IntLit(0, line)),
                        line,
                    };
                }
                None
            }
            Expr::Call { name, args, .. }
                if name == "json_encode" && args.len() == 1 && !declared(name) =>
            {
                *name = crate::pyrt::JSON_FN.to_string();
                None
            }
            Expr::Call { name, args, .. }
                if (name == "str" || name == "repr") && args.len() == 1 && !declared(name) =>
            {
                *name = if name == "str" {
                    crate::pyrt::STR_FN
                } else {
                    crate::pyrt::REPR_FN
                }
                .to_string();
                None
            }
            Expr::Binary {
                op: BinOp::Div,
                right,
                ..
            } => {
                to_float(right);
                None
            }
            Expr::Binary {
                op: BinOp::Rem,
                left,
                right,
                line,
            } if !matches!(**left, Expr::StrLit(..) | Expr::StrInterp(..)) && is_pure(right) => {
                let line = *line;
                let l = std::mem::replace(&mut **left, Expr::UnitLit(line));
                let r = std::mem::replace(&mut **right, Expr::UnitLit(line));
                Some(floored_rem(l, r, line))
            }
            Expr::Binary {
                op: op @ (BinOp::And | BinOp::Or),
                left,
                right,
                line,
            } => {
                let line = *line;
                let or = matches!(op, BinOp::Or);
                let a = std::mem::replace(&mut **left, Expr::UnitLit(line));
                let b = std::mem::replace(&mut **right, Expr::UnitLit(line));
                Some(choose(a, b, or, line))
            }
            _ => None,
        };
        if let Some(new) = replaced {
            *x = new;
        }
    });
}

/// Whether an expression is certainly a Bool.
fn is_truth(e: &Expr) -> bool {
    match e {
        Expr::BoolLit(..)
        | Expr::Unary {
            op: UnaryOp::Not, ..
        }
        | Expr::Binary {
            op: BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge,
            ..
        } => true,
        // Their choice was made a moment ago: `a and b` as `b if a else a`.
        Expr::Cond {
            then_expr,
            else_expr,
            ..
        } => is_truth(then_expr) && is_truth(else_expr),
        Expr::MethodCall { method, .. } => matches!(
            method.as_str(),
            "startswith"
                | "endswith"
                | "starts_with"
                | "ends_with"
                | "contains"
                | "isdigit"
                | "isalpha"
                | "isalnum"
                | "isspace"
                | "isupper"
                | "islower"
                | "exists"
                | "is_file"
                | "is_dir"
        ),
        Expr::Call { name, .. } => {
            matches!(
                name.as_str(),
                "isinstance" | "any" | "all" | "bool" | "contains"
            )
        }
        _ => false,
    }
}

/// `a or b` / `a and b` as one of the two values; `b` is worked out only when it is chosen.
fn choose(a: Expr, b: Expr, or: bool, line: usize) -> Expr {
    let pick = |a: Expr, b: Expr| {
        let (then_expr, else_expr) = if or { (a.clone(), b) } else { (b, a.clone()) };
        Expr::Cond {
            cond: Box::new(a),
            then_expr: Box::new(then_expr),
            else_expr: Box::new(else_expr),
            line,
        }
    };
    if is_pure(&a) {
        return pick(a, b);
    }
    // `f() or d`: `f()` once, through a list of one element.
    let held = format!("__py_or{line}");
    Expr::Index {
        target: Box::new(Expr::ListComp {
            item: Box::new(pick(Expr::Var(held.clone(), line), b)),
            vars: vec![held],
            iter: Box::new(Expr::ListLit(vec![a], line)),
            cond: None,
            line,
        }),
        index: Box::new(Expr::IntLit(0, line)),
        line,
    }
}

fn bin(op: BinOp, left: Expr, right: Expr, line: usize) -> Expr {
    Expr::Binary {
        op,
        left: Box::new(left),
        right: Box::new(right),
        line,
    }
}

/// `((a % b) + b) % b`: the remainder with the sign of `b`.
fn floored_rem(a: Expr, b: Expr, line: usize) -> Expr {
    bin(
        BinOp::Rem,
        bin(
            BinOp::Add,
            bin(BinOp::Rem, a, b.clone(), line),
            b.clone(),
            line,
        ),
        b,
        line,
    )
}

/// The divisor as a `Float`: a literal written as one, anything else times `1.0`.
fn to_float(e: &mut Expr) {
    match e {
        Expr::FloatLit(..) => {}
        Expr::IntLit(n, line) => *e = Expr::FloatLit(*n as f64, *line),
        Expr::Unary {
            op: UnaryOp::Neg,
            expr,
            line,
        } if matches!(**expr, Expr::IntLit(..)) => {
            if let Expr::IntLit(n, _) = **expr {
                *e = Expr::FloatLit(-(n as f64), *line);
            }
        }
        _ => {
            let line = match e {
                Expr::Var(_, l) | Expr::Call { line: l, .. } => *l,
                _ => 0,
            };
            let inner = std::mem::replace(e, Expr::UnitLit(line));
            *e = bin(BinOp::Mul, inner, Expr::FloatLit(1.0, line), line);
        }
    }
}

/// Whether working `e` out again gives the same value and does nothing else.
fn is_pure(e: &Expr) -> bool {
    match e {
        Expr::Var(..)
        | Expr::IntLit(..)
        | Expr::FloatLit(..)
        | Expr::StrLit(..)
        | Expr::BoolLit(..)
        | Expr::UnitLit(..) => true,
        Expr::Unary { expr, .. } => is_pure(expr),
        Expr::Binary { left, right, .. } => is_pure(left) && is_pure(right),
        Expr::FieldAccess { target, .. } => is_pure(target),
        Expr::Index { target, index, .. } => is_pure(target) && is_pure(index),
        Expr::Cond {
            cond,
            then_expr,
            else_expr,
            ..
        } => is_pure(cond) && is_pure(then_expr) && is_pure(else_expr),
        _ => false,
    }
}
