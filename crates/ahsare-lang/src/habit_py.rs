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
    let texts = text_names(program);
    TEXT_NAMES.with(|t| *t.borrow_mut() = texts);
    for f in &mut program.functions {
        stmts(&mut f.body);
    }
    stmts(&mut program.top_stmts);
    for g in &mut program.globals {
        value(&mut g.init);
    }
    SHOWN_OWN.with(|o| o.borrow_mut().clear());
    TEXT_NAMES.with(|t| t.borrow_mut().clear());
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

thread_local! {
    /// Names the program gives only texts (`FMT = "%-10s %5d"`): `FMT % row` formats.
    static TEXT_NAMES: std::cell::RefCell<std::collections::HashSet<String>> =
        std::cell::RefCell::new(std::collections::HashSet::new());
}

/// The names that only ever hold a text written out: every assignment to them is a text or an
/// f-string, and none is a parameter or a loop's name.
/// Whether `e` is a list written out of texts only.
fn all_texts(e: &Expr) -> bool {
    match e {
        Expr::ListLit(items, _) => {
            !items.is_empty()
                && items
                    .iter()
                    .all(|i| matches!(i, Expr::StrLit(..) | Expr::StrInterp(..)))
        }
        _ => false,
    }
}

fn text_names(program: &mut Program) -> std::collections::HashSet<String> {
    use std::collections::HashSet;
    let (mut text, mut other): (HashSet<String>, HashSet<String>) = Default::default();
    for f in &program.functions {
        other.extend(f.params.iter().map(|p| p.name.clone()));
    }
    for g in &program.globals {
        if matches!(g.init, Expr::StrLit(..) | Expr::StrInterp(..)) {
            text.insert(g.name.clone());
        } else {
            other.insert(g.name.clone());
        }
    }
    crate::desugar::walk_program_stmts(program, &mut |st| match st {
        Stmt::Let { name, value, .. } | Stmt::Assign { name, value, .. } => {
            if matches!(value, Expr::StrLit(..) | Expr::StrInterp(..)) {
                text.insert(name.clone());
            } else {
                other.insert(name.clone());
            }
        }
        // A loop over written-out texts gives its name only texts.
        Stmt::For { var, iter, .. } if all_texts(iter) => {
            text.insert(var.clone());
        }
        Stmt::CompoundAssign { name, .. } | Stmt::For { var: name, .. } => {
            other.insert(name.clone());
        }
        _ => {}
    });
    text.retain(|n| !other.contains(n));
    text
}

/// Whether `a % b` is surely a format: a text on the left, or a tuple written out on the right.
fn formats(a: &Expr, b: &Expr) -> bool {
    matches!(a, Expr::Var(n, _) if TEXT_NAMES.with(|t| t.borrow().contains(n)))
        || matches!(b, Expr::ListLit(..))
        || matches!(b, Expr::Call { name, .. } if name == crate::pyrt::TUPLE_FN)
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
                CompoundOp::RemAssign => {
                    let line = *line;
                    let left = Expr::Var(name.clone(), line);
                    let right = std::mem::replace(v, Expr::UnitLit(line));
                    let new = if is_pure(&right) {
                        floored_rem(left, right, line)
                    } else {
                        Expr::Call {
                            name: crate::pyrt::MOD_FN.to_string(),
                            args: vec![left, right],
                            line,
                        }
                    };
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

/// Whether the expression changes a collection on the way to its value.
fn takes_out(e: &Expr) -> bool {
    let mut found = false;
    crate::desugar::walk_expr(&mut e.clone(), &mut |x| {
        if let Expr::MethodCall { method, .. } = x {
            found |= matches!(
                method.as_str(),
                "pop"
                    | "popleft"
                    | "popitem"
                    | "append"
                    | "remove"
                    | "sort"
                    | "clear"
                    | "extend"
                    | "insert"
                    | "reverse"
                    | "update"
                    | "add"
                    | "setdefault"
            );
        }
    });
    found
}

/// An expression whose value is used.
fn value(e: &mut Expr) {
    crate::desugar::walk_expr(e, &mut |x| {
        let replaced = match x {
            Expr::Print { args, line } => {
                let line = *line;
                // `print(xs, xs.pop())`: Python makes the texts when every value is there.
                if args.len() > 1 && args[1..].iter().any(takes_out) {
                    let all = Expr::ListLit(std::mem::take(args), line);
                    *args = vec![Expr::Call {
                        name: crate::habit_calls::SPACED.to_string(),
                        args: vec![all],
                        line,
                    }];
                    return;
                }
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
            } if !matches!(**left, Expr::StrLit(..) | Expr::StrInterp(..)) => {
                let line = *line;
                if formats(left, right) {
                    let l = std::mem::replace(&mut **left, Expr::UnitLit(line));
                    let r = std::mem::replace(&mut **right, Expr::UnitLit(line));
                    Some(Expr::Call {
                        name: crate::pyrt::PCT_FN.to_string(),
                        args: vec![l, r],
                        line,
                    })
                } else {
                    let l = std::mem::replace(&mut **left, Expr::UnitLit(line));
                    let r = std::mem::replace(&mut **right, Expr::UnitLit(line));
                    Some(if is_pure(&r) {
                        floored_rem(l, r, line)
                    } else {
                        // A divisor worked out once: Python's sign in one call.
                        Expr::Call {
                            name: crate::pyrt::MOD_FN.to_string(),
                            args: vec![l, r],
                            line,
                        }
                    })
                }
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
    // Every engine reads this shape as Python's remainder in one or two steps, exact for a
    // `Float` too, where `+ b` would lose the low digits (docs/DESIGN_V152.md).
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

/// `xs = xs + ys` makes a new list, where `xs += ys` changes the one there is. The engines
/// read the first as the second, which is quicker and the same for a text or a number; so
/// where `xs` may be a list the sum is kept apart from its name.
pub(crate) fn new_lists(program: &mut Program) {
    let mut count = 0;
    for f in &mut program.functions {
        name_bases(&mut f.body, &mut count);
    }
    name_bases(&mut program.top_stmts, &mut count);
    for f in &mut program.functions {
        let plain = plain_names(&f.body);
        apart(&mut f.body, &plain);
    }
    let plain = plain_names(&program.top_stmts);
    apart(&mut program.top_stmts, &plain);
}

/// `print(add(1), add(2))` where both give the one list: Python works out every argument
/// before it writes the first, so each gets a name on a line before.
fn worked_out_first(s: &mut Stmt, count: &mut usize) -> Vec<Stmt> {
    let mut out = Vec::new();
    let Stmt::Expr {
        expr: Expr::Print { args, .. },
        line,
    } = s
    else {
        return out;
    };
    let wraps = |e: &Expr| {
        matches!(e, Expr::Call { name, args, .. } if args.len() == 1
            && (name == crate::pyrt::STR_FN || name == crate::habit_lift::SHOWN))
    };
    let calls = |e: &Expr| {
        let mut found = false;
        crate::desugar::walk_expr(&mut e.clone(), &mut |x| {
            if let Expr::Call { name, .. } = x {
                found |= !crate::stdlib::is_stdlib_function(name) && !name.starts_with("__py_");
                found |= name.starts_with("__py_c_") || name.starts_with("__py_m_");
            }
        });
        found
    };
    if args.iter().filter(|a| calls(a)).count() < 2 {
        return out;
    }
    for mut a in args.iter_mut() {
        while wraps(a) {
            let Expr::Call { args, .. } = a else {
                break;
            };
            a = &mut args[0];
        }
        if calls(a) && !matches!(a, Expr::StrInterp(..)) {
            *count += 1;
            let name = format!("__py_shown{count}");
            let value = std::mem::replace(a, Expr::Var(name.clone(), *line));
            out.push(Stmt::Assign {
                name,
                value,
                line: *line,
            });
        }
    }
    out
}

/// `find(x).name = v`, `rows()[0] = v`: the object a call gives gets a name on a line
/// before, and that is changed.
fn name_bases(body: &mut Vec<Stmt>, count: &mut usize) {
    let mut i = 0;
    while i < body.len() {
        let line = body[i].line();
        match &mut body[i] {
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                name_bases(then_body, count);
                name_bases(else_body, count);
            }
            Stmt::While { body, .. } | Stmt::For { body, .. } => name_bases(body, count),
            Stmt::Try { body, handler, .. } => {
                name_bases(body, count);
                name_bases(handler, count);
            }
            _ => {}
        }
        let before = worked_out_first(&mut body[i], count);
        let n = before.len();
        body.splice(i..i, before);
        i += n;
        let target = match &mut body[i] {
            Stmt::IndexAssign { target, .. } | Stmt::FieldAssign { target, .. } => Some(target),
            _ => None,
        };
        if let Some(mut at) = target {
            while let Expr::Index { target, .. } | Expr::FieldAccess { target, .. } = at {
                at = target;
            }
            if !matches!(at, Expr::Var(..)) {
                *count += 1;
                let name = format!("__py_base{count}");
                let value = std::mem::replace(at, Expr::Var(name.clone(), line));
                body.insert(i, Stmt::Assign { name, value, line });
                i += 1;
            }
        }
        i += 1;
    }
}

/// Whether a value is certainly a number or a text.
fn is_plain(e: &Expr) -> bool {
    match e {
        Expr::IntLit(..)
        | Expr::FloatLit(..)
        | Expr::StrLit(..)
        | Expr::StrInterp(..)
        | Expr::BoolLit(..) => true,
        Expr::Binary {
            op: BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem,
            left,
            right,
            ..
        } => is_plain(left) || is_plain(right) && !matches!(**right, Expr::IntLit(..)),
        Expr::Call { name, .. } => {
            matches!(
                name.as_str(),
                "len" | "str" | "int" | "float" | "abs" | "round"
            ) || name == crate::pyrt::STR_FN
                || name == crate::pyrt::CHR_FN
                || name == crate::pyrt::ORD_FN
        }
        _ => false,
    }
}

/// The names a body starts with a number or a text, and never gives a list written out.
fn plain_names(body: &[Stmt]) -> std::collections::HashSet<String> {
    fn visit(
        body: &[Stmt],
        plain: &mut std::collections::HashSet<String>,
        other: &mut std::collections::HashSet<String>,
    ) {
        for s in body {
            match s {
                Stmt::Let { name, value, .. } | Stmt::Assign { name, value, .. } => {
                    if is_plain(value) {
                        plain.insert(name.clone());
                    } else if !matches!(value, Expr::Binary { left, .. }
                        if matches!(&**left, Expr::Var(n, _) if n == name))
                    {
                        other.insert(name.clone());
                    }
                }
                Stmt::If {
                    then_body,
                    else_body,
                    ..
                } => {
                    visit(then_body, plain, other);
                    visit(else_body, plain, other);
                }
                Stmt::While { body, .. } | Stmt::For { body, .. } => visit(body, plain, other),
                Stmt::Try { body, handler, .. } => {
                    visit(body, plain, other);
                    visit(handler, plain, other);
                }
                _ => {}
            }
        }
    }
    let (mut plain, mut other) = Default::default();
    visit(body, &mut plain, &mut other);
    plain.retain(|n: &String| !other.contains(n));
    plain
}

/// `xs[a:b] = ys`, read as `xs = (xs with that part replaced)`: the list itself changes.
fn part_set(s: &mut Stmt) {
    let sliced = |e: &Expr| {
        matches!(e, Expr::Call { name, .. }
        if name == crate::pyrt::SETSLICE_FN || name == crate::pyrt::SETSTEP_FN)
    };
    let (target, value, line) = match s {
        Stmt::Assign { name, value, line } if sliced(value) => {
            (Expr::Var(name.clone(), *line), value, *line)
        }
        Stmt::IndexAssign {
            target,
            index,
            op: None,
            value,
            line,
        } if sliced(value) => (
            Expr::Index {
                target: Box::new(target.clone()),
                index: Box::new(index.clone()),
                line: *line,
            },
            value,
            *line,
        ),
        Stmt::FieldAssign {
            target,
            field,
            op: None,
            value,
            line,
        } if sliced(value) => (
            Expr::FieldAccess {
                target: Box::new(target.clone()),
                field: field.clone(),
                line: *line,
            },
            value,
            *line,
        ),
        _ => return,
    };
    let new = std::mem::replace(value, Expr::UnitLit(line));
    *s = Stmt::Expr {
        expr: Expr::Call {
            name: crate::pyrt::FILL_FN.to_string(),
            args: vec![target, new],
            line,
        },
        line,
    };
}

fn apart(body: &mut [Stmt], plain: &std::collections::HashSet<String>) {
    for s in body {
        part_set(s);
        match s {
            Stmt::Assign { name, value, line } => {
                let grows = matches!(value, Expr::Binary { op: BinOp::Add, left, right, .. }
                    if matches!(&**left, Expr::Var(n, _) if n == name) && !is_plain(right));
                if grows && !plain.contains(name) {
                    let line = *line;
                    let sum = std::mem::replace(value, Expr::UnitLit(line));
                    *value = Expr::Cond {
                        cond: Box::new(Expr::BoolLit(true, line)),
                        then_expr: Box::new(sum),
                        else_expr: Box::new(Expr::UnitLit(line)),
                        line,
                    };
                }
            }
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                apart(then_body, plain);
                apart(else_body, plain);
            }
            Stmt::While { body, .. } | Stmt::For { body, .. } => apart(body, plain),
            Stmt::Try { body, handler, .. } => {
                apart(body, plain);
                apart(handler, plain);
            }
            _ => {}
        }
    }
}
