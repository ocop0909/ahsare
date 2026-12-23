//! What a class of a Python-style program says about operators (docs/DESIGN_V64.md):
//! `__add__`, `__lt__`, `__eq__`, `__len__`, `__getitem__`, `__iter__`, `@property`,
//! `@staticmethod`, `@classmethod`; and the operators of the library's paths and dates,
//! which are texts (`folder / "a.txt"`, `end - start`).
//!
//! An operator one of the program's classes takes becomes a call of a function that looks
//! at the values: `a + b` is `__py_o_add(a, b)`, whose last line is `return a + b`. Only a
//! program with such a class (or such an import) is touched, and only at that operator.

use crate::ast::{BinOp, CompoundOp, Expr, FnDecl, Program, Stmt, UnaryOp};
use crate::habit_lift::Classes;
use crate::LangError;
use std::collections::BTreeSet;
use std::fmt::Write;

/// The operators: the method, the one of the right side, the name of the function, the sign.
const BINARY: [(&str, &str, &str, &str); 12] = [
    ("__pow__", "__rpow__", "pow", "**"),
    ("__floordiv__", "__rfloordiv__", "floordiv", "//"),
    ("__add__", "__radd__", "add", "+"),
    ("__sub__", "__rsub__", "sub", "-"),
    ("__mul__", "__rmul__", "mul", "*"),
    ("__truediv__", "__rtruediv__", "div", "/"),
    ("__mod__", "__rmod__", "mod", "%"),
    ("__lt__", "__gt__", "lt", "<"),
    ("__le__", "__ge__", "le", "<="),
    ("__gt__", "__lt__", "gt", ">"),
    ("__ge__", "__le__", "ge", ">="),
    ("__eq__", "", "eq", "=="),
];

/// The calls that ask an object for a number, by the method behind each.
const NUMBER: [(&str, &str); 5] = [
    ("__int__", "int"),
    ("__float__", "float"),
    ("__abs__", "abs"),
    ("__round__", "round"),
    ("__str__", "text"),
];

/// The letters of the formats of `"%s has %5.2f"`, one for each value; `None` when a format
/// takes a width from the values or a value by its name.
fn percent_letters(text: &str) -> Option<Vec<char>> {
    let mut out = Vec::new();
    let mut all = text.chars();
    while let Some(c) = all.next() {
        if c != '%' {
            continue;
        }
        loop {
            match all.next()? {
                '%' => break,
                '*' | '(' => return None,
                c if c.is_ascii_alphabetic() => {
                    out.push(c);
                    break;
                }
                _ => {}
            }
        }
    }
    Some(out)
}

fn sign_name(op: BinOp) -> Option<&'static str> {
    Some(match op {
        BinOp::Add => "add",
        BinOp::Sub => "sub",
        BinOp::Mul => "mul",
        BinOp::Div => "div",
        BinOp::Rem => "mod",
        BinOp::Lt => "lt",
        BinOp::Le => "le",
        BinOp::Gt => "gt",
        BinOp::Ge => "ge",
        BinOp::Eq | BinOp::Ne => "eq",
        BinOp::And | BinOp::Or => return None,
    })
}

fn call(name: &str, args: Vec<Expr>, line: usize) -> Expr {
    Expr::Call {
        name: name.to_string(),
        args,
        line,
    }
}

fn take(e: &mut Expr, line: usize) -> Expr {
    std::mem::replace(e, Expr::UnitLit(line))
}

/// Stands for the default of a parameter in the text of a function, before its place and
/// the name of the method.
const DEFAULT: &str = "__py_default_";

/// Puts the defaults of the methods where [`cases`] left their marks.
fn defaults(program: &mut Program, classes: &Classes, first: usize) {
    for f in program.functions.iter_mut().skip(first) {
        crate::desugar::walk_stmts(&mut f.body, &mut |e| {
            let Expr::Var(name, _) = e else { return };
            let Some((at, function)) = name
                .strip_prefix(DEFAULT)
                .and_then(|r| r.split_once('_'))
            else {
                return;
            };
            let given = classes
                .methods
                .values()
                .flatten()
                .find(|m| m.function == function)
                .and_then(|m| m.sig.defaults.get(at.parse::<usize>().ok()?).cloned());
            *e = given.flatten().unwrap_or(Expr::UnitLit(0));
        });
    }
}

/// The lines that hand a value of each class to its method.
fn cases(classes: &Classes, method: &str, value: &str, args: &str, argc: usize) -> String {
    let mut out = String::new();
    for m in classes.methods.get(method).into_iter().flatten() {
        // A method with more parameters than the operator gives is called with fewer.
        if m.sig.params.len() < argc {
            continue;
        }
        // What the operator does not give is the method's own default.
        let mut args = args.to_string();
        for at in argc..m.sig.params.len() {
            let _ = write!(args, ", {DEFAULT}{at}_{}", m.function);
        }
        let _ = writeln!(
            out,
            "    if type({value}) == \"{}\":\n        return {}({args})",
            m.class, m.function
        );
    }
    out
}

struct Ops<'a> {
    classes: &'a Classes,
    /// The operators that go through a function.
    active: BTreeSet<&'static str>,
    has: BTreeSet<&'static str>,
}

impl Ops<'_> {
    fn has(&self, what: &str) -> bool {
        self.has.contains(what)
    }

    fn binary(&self, op: BinOp, a: Expr, b: Expr, line: usize) -> Expr {
        let name = sign_name(op).unwrap_or("eq");
        let made = call(&format!("__py_o_{name}"), vec![a, b], line);
        if op == BinOp::Ne {
            return Expr::Unary {
                op: UnaryOp::Not,
                expr: Box::new(made),
                line,
            };
        }
        made
    }

    /// `"%s: %.2f" % (name, price)`: each object as the text or the number its format asks for.
    fn percent(&self, text: &str, value: &mut Expr) {
        let Some(letters) = percent_letters(text) else {
            return;
        };
        let give = |x: &mut Expr, letter: char| {
            let through = match letter {
                's' => "text",
                'd' | 'i' => "int",
                'e' | 'E' | 'f' | 'F' | 'g' | 'G' => "float",
                _ => return,
            };
            let literal = matches!(x, Expr::IntLit(..) | Expr::FloatLit(..) | Expr::StrLit(..));
            if self.has(through) && !literal {
                let line = 0;
                let inner = take(x, line);
                *x = call(&format!("__py_o_as_{through}"), vec![inner], line);
            }
        };
        match value {
            Expr::ListLit(all, _) => {
                for (x, letter) in all.iter_mut().zip(&letters) {
                    give(x, *letter);
                }
            }
            Expr::Call { name, args, .. }
                if name == crate::pyrt::TUPLE_FN
                    && matches!(args.as_slice(), [Expr::ListLit(..)]) =>
            {
                if let Some(Expr::ListLit(all, _)) = args.first_mut() {
                    for (x, letter) in all.iter_mut().zip(&letters) {
                        give(x, *letter);
                    }
                }
            }
            one => {
                if let [letter] = letters.as_slice() {
                    give(one, *letter);
                }
            }
        }
    }

    fn takes(&self, op: BinOp) -> bool {
        sign_name(op).is_some_and(|n| self.active.contains(n))
    }

    fn iterated(&self, e: &mut Expr) {
        let plain = matches!(
            e,
            Expr::ListLit(..) | Expr::ListComp { .. } | Expr::Range { .. } | Expr::StrLit(..)
        ) || matches!(e, Expr::Call { name, .. }
            if matches!(name.as_str(), "range" | "enumerate" | "zip" | "sorted" | "__py_o_iter"));
        if self.has("iter") && !plain {
            let line = 0;
            let inner = take(e, line);
            *e = call("__py_o_iter", vec![inner], line);
        }
    }

    /// What is asked for true or false: an object by its `__bool__`, or its `__len__`.
    fn truth(&self, e: &mut Expr) {
        if !self.has("truth") {
            return;
        }
        match e {
            Expr::Binary {
                op: BinOp::And | BinOp::Or,
                left,
                right,
                ..
            } => {
                self.truth(left);
                self.truth(right);
            }
            Expr::Unary {
                op: UnaryOp::Not,
                expr,
                ..
            } => self.truth(expr),
            Expr::Var(..)
            | Expr::FieldAccess { .. }
            | Expr::Index { .. }
            | Expr::MethodCall { .. } => {
                let line = 0;
                let inner = take(e, line);
                *e = call("__py_o_truth", vec![inner], line);
            }
            Expr::Call { name, .. } if !name.starts_with("__") => {
                let line = 0;
                let inner = take(e, line);
                *e = call("__py_o_truth", vec![inner], line);
            }
            _ => {}
        }
    }

    fn expr(&self, e: &mut Expr) {
        match e {
            Expr::MethodCall {
                target,
                method,
                args,
                line,
            } if self.has("contains") && method == "contains" && args.len() == 1 => {
                let line = *line;
                let mut all = vec![take(target, line)];
                all.append(args);
                *e = call("__py_o_contains", all, line);
            }
            Expr::Cond { cond, .. } => self.truth(cond),
            Expr::Unary {
                op: UnaryOp::Not,
                expr,
                ..
            } => self.truth(expr),
            Expr::Binary {
                op: BinOp::Rem,
                left,
                right,
                ..
            } if matches!(**left, Expr::StrLit(..)) => {
                if let Expr::StrLit(text, _) = &**left {
                    self.percent(text, right);
                }
            }
            Expr::Binary {
                op,
                left,
                right,
                line,
            } if self.takes(*op) => {
                let literal = |e: &Expr| {
                    matches!(e, Expr::IntLit(..) | Expr::FloatLit(..) | Expr::UnitLit(..))
                };
                // `x == None`, `n > 0`: a class's own method is asked about its own kind.
                // A number is asked about when a class of the program's own has an `__eq__`.
                let none = |e: &Expr| matches!(e, Expr::UnitLit(..));
                let settled = matches!(op, BinOp::Eq | BinOp::Ne)
                    && (none(left)
                        || none(right)
                        || (literal(left) || literal(right)) && !self.has("own_eq"))
                    || literal(left) && literal(right)
                    || matches!(op, BinOp::Rem) && matches!(**left, Expr::StrLit(..));
                if !settled {
                    let line = *line;
                    let (a, b) = (take(left, line), take(right, line));
                    *e = self.binary(*op, a, b, line);
                }
            }
            Expr::Unary {
                op: UnaryOp::Neg,
                expr,
                line,
            } if self.has("neg") && !matches!(**expr, Expr::IntLit(..) | Expr::FloatLit(..)) => {
                let line = *line;
                let x = take(expr, line);
                *e = call("__py_o_neg", vec![x], line);
            }
            Expr::Index {
                target,
                index,
                line,
            } if self.has("getitem") => {
                let line = *line;
                let (t, i) = (take(target, line), take(index, line));
                *e = call("__py_o_getitem", vec![t, i], line);
            }
            Expr::ListComp { iter, cond, .. } => {
                self.iterated(iter);
                if let Some(cond) = cond {
                    self.truth(cond);
                }
            }
            Expr::Call { name, args, line } => {
                let line = *line;
                match (name.as_str(), args.as_mut_slice()) {
                    (crate::habit_calls::FLOOR_DIV_FN, [_, _])
                        if self.active.contains("floordiv") =>
                    {
                        *name = "__py_o_floordiv".into()
                    }
                    (crate::stdlib::POW_FN | "pow", [_, _]) if self.active.contains("pow") => {
                        *name = "__py_o_pow".into()
                    }
                    ("int" | "float" | "abs", [_]) if self.has(name) => {
                        *name = format!("__py_o_{name}")
                    }
                    ("round", [_]) if self.has("round") => *name = "__py_o_round".into(),
                    ("round", [_, _]) if self.has("round") => *name = "__py_o_round_to".into(),
                    ("map", [Expr::Var(f, _), _])
                        if matches!(f.as_str(), "int" | "float" | "abs" | "round")
                            && self.has(f) =>
                    {
                        *f = format!("__py_o_{f}");
                        if let Some(xs) = args.last_mut() {
                            self.iterated(xs);
                        }
                    }
                    ("len", [_]) if self.has("len") => *name = "__py_o_len".into(),
                    ("bool", [_]) if self.has("truth") => *name = "__py_o_truth".into(),
                    (crate::stdlib::UNPACK_FN, [first, ..]) => self.iterated(first),
                    (
                        "list" | "tuple" | "set" | "sum" | "enumerate" | "any" | "all" | "sorted"
                        | "min" | "max" | "zip" | "reversed" | "iter" | "__py_list" | "__py_unique",
                        [..],
                    ) if self.has("iter") => {
                        args.iter_mut()
                            .filter(|a| crate::habit_calls::named_parts(a).is_none())
                            .for_each(|a| self.iterated(a));
                    }
                    ("map" | "filter", [_, xs]) => self.iterated(xs),
                    _ => {}
                }
                match (name.as_str(), args.len()) {
                    ("sorted", 1) if self.active.contains("lt") => *name = "__py_o_sorted".into(),
                    ("min" | "max", 1) if self.active.contains("lt") => {
                        let first = name == "min";
                        *name = "__py_o_sorted".into();
                        let sorted = take(e, line);
                        *e = Expr::Index {
                            target: Box::new(sorted),
                            index: Box::new(Expr::IntLit(if first { 0 } else { -1 }, line)),
                            line,
                        };
                    }
                    ("sum", 1 | 2) if self.active.contains("add") => {
                        *name = "__py_o_sum".into();
                        if args.len() == 1 {
                            args.push(Expr::IntLit(0, line));
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn stmts(&self, body: &mut [Stmt]) {
        for s in body.iter_mut() {
            match s {
                Stmt::For { iter, body, .. } => {
                    self.iterated(iter);
                    self.stmts(body);
                }
                Stmt::While { cond, body, .. } => {
                    self.truth(cond);
                    self.stmts(body);
                }
                Stmt::If {
                    cond,
                    then_body,
                    else_body,
                    ..
                } => {
                    self.truth(cond);
                    self.stmts(then_body);
                    self.stmts(else_body);
                }
                Stmt::Try { body, handler, .. } => {
                    self.stmts(body);
                    self.stmts(handler);
                }
                // `end += timedelta(days=1)`.
                Stmt::CompoundAssign {
                    name,
                    op,
                    value,
                    line,
                } if self.takes(op.bin_op()) => {
                    let line = *line;
                    let value = self.binary(
                        op.bin_op(),
                        Expr::Var(name.clone(), line),
                        take(value, line),
                        line,
                    );
                    *s = Stmt::Assign {
                        name: std::mem::take(name),
                        value,
                        line,
                    };
                }
                Stmt::FieldAssign {
                    target,
                    field,
                    op,
                    value,
                    line,
                } if op.is_some_and(|o| self.takes(o.bin_op())) && place(target) => {
                    let line = *line;
                    let have = Expr::FieldAccess {
                        target: Box::new(target.clone()),
                        field: field.clone(),
                        line,
                    };
                    let bin = op.unwrap_or(CompoundOp::AddAssign).bin_op();
                    *value = self.binary(bin, have, take(value, line), line);
                    *op = None;
                }
                Stmt::IndexAssign {
                    target,
                    index,
                    op,
                    value,
                    line,
                } if place(target) && place(index) => {
                    let line = *line;
                    if let Some(o) = op.filter(|o| {
                        self.takes(o.bin_op()) || self.has("setitem") || self.has("getitem")
                    }) {
                        let mut have = Expr::Index {
                            target: Box::new(target.clone()),
                            index: Box::new(index.clone()),
                            line,
                        };
                        self.expr(&mut have);
                        let added = take(value, line);
                        *value = if self.takes(o.bin_op()) {
                            self.binary(o.bin_op(), have, added, line)
                        } else {
                            Expr::Binary {
                                op: o.bin_op(),
                                left: Box::new(have),
                                right: Box::new(added),
                                line,
                            }
                        };
                        *op = None;
                    }
                    if self.has("setitem") && op.is_none() {
                        self.set_item(s);
                    }
                }
                _ => {}
            }
        }
    }

    /// `c[k] = v`: the class's `__setitem__` for an object of a class that has one.
    fn set_item(&self, s: &mut Stmt) {
        let Stmt::IndexAssign {
            target,
            index,
            value,
            line,
            ..
        } = s
        else {
            return;
        };
        let line = *line;
        let mut now = s_clone(target, index, value, line);
        for m in self
            .classes
            .methods
            .get("__setitem__")
            .into_iter()
            .flatten()
        {
            now = Stmt::If {
                cond: Expr::Binary {
                    op: BinOp::Eq,
                    left: Box::new(call("type", vec![target.clone()], line)),
                    right: Box::new(Expr::StrLit(m.class.clone(), line)),
                    line,
                },
                then_body: vec![Stmt::Expr {
                    expr: call(
                        &m.function,
                        vec![target.clone(), index.clone(), value.clone()],
                        line,
                    ),
                    line,
                }],
                else_body: vec![now],
                line,
            };
        }
        *s = now;
    }
}

fn s_clone(target: &Expr, index: &Expr, value: &Expr, line: usize) -> Stmt {
    Stmt::IndexAssign {
        target: target.clone(),
        index: index.clone(),
        op: None,
        value: value.clone(),
        line,
    }
}

/// A place that reads the same twice.
fn place(e: &Expr) -> bool {
    match e {
        Expr::Var(..) | Expr::IntLit(..) | Expr::StrLit(..) => true,
        Expr::FieldAccess { target, .. } => place(target),
        Expr::Index { target, index, .. } => place(target) && place(index),
        _ => false,
    }
}

/// The pass. Runs after the classes became models, before Python's rules are applied.
pub(crate) fn operators(program: &mut Program, classes: &Classes) -> Result<(), LangError> {
    attributes(program, classes);
    setters(program, classes)?;
    members(program, classes);
    let uses = crate::pylib::uses();
    let there = |m: &str| classes.methods.contains_key(m);
    let mut active: BTreeSet<&'static str> = BTreeSet::new();
    for (left, right, name, _) in BINARY {
        if there(left) || (!right.is_empty() && there(right)) {
            active.insert(name);
        }
    }
    if uses.paths {
        active.insert("div");
    }
    if uses.dates {
        active.insert("sub");
    }
    let mut has: BTreeSet<&'static str> = BTreeSet::new();
    for (method, name) in [
        ("__neg__", "neg"),
        ("__len__", "len"),
        ("__getitem__", "getitem"),
        ("__setitem__", "setitem"),
        ("__iter__", "iter"),
    ] {
        if there(method) {
            has.insert(name);
        }
    }
    if there("__bool__") || there("__len__") {
        has.insert("truth");
    }
    if classes
        .methods
        .get("__eq__")
        .is_some_and(|all| all.iter().any(|m| !m.class.starts_with("__pl_")))
    {
        has.insert("own_eq");
    }
    for (method, name) in NUMBER {
        // A function of the program's own called `round` stays its own.
        let own = program.functions.iter().any(|f| f.name == name);
        if there(method) && !own || name == "text" && there("__repr__") {
            has.insert(name);
        }
    }
    // A method of the program's own called `contains` is no question of `in`.
    if there("__contains__") && !there("contains") {
        has.insert("contains");
    }
    if active.is_empty() && has.is_empty() {
        return Ok(());
    }
    let ops = Ops {
        classes,
        active,
        has,
    };
    let is_library = |f: &FnDecl| f.line == 0;
    for f in program.functions.iter_mut().filter(|f| !is_library(f)) {
        crate::desugar::walk_stmts(&mut f.body, &mut |e| ops.expr(e));
        ops.stmts(&mut f.body);
    }
    crate::desugar::walk_stmts(&mut program.top_stmts, &mut |e| ops.expr(e));
    ops.stmts(&mut program.top_stmts);
    for g in &mut program.globals {
        crate::desugar::walk_expr(&mut g.init, &mut |e| ops.expr(e));
    }
    let slash = program
        .functions
        .iter()
        .any(|f| f.name == "__pl_path_slash");
    let minus = program
        .functions
        .iter()
        .any(|f| f.name == "__pl_datetime_minus");
    let mut text = String::new();
    for (left, right, name, sign) in BINARY {
        if !ops.active.contains(name) {
            continue;
        }
        let _ = writeln!(text, "fn __py_o_{name}(a, b):");
        text.push_str(&cases(classes, left, "a", "a, b", 1));
        if !right.is_empty() {
            text.push_str(&cases(classes, right, "b", "b, a", 1));
        }
        let _ = match name {
            "div" if slash => writeln!(text, "    return __pl_path_slash(a, b)"),
            "floordiv" => writeln!(
                text,
                "    return {}(a, b)",
                crate::habit_calls::FLOOR_DIV_FN
            ),
            "sub" if minus => writeln!(text, "    return __pl_datetime_minus(a, b)"),
            _ => writeln!(text, "    return a {sign} b"),
        };
    }
    if ops.has("neg") {
        let _ = write!(
            text,
            "fn __py_o_neg(a):\n{}    return -a\n",
            cases(classes, "__neg__", "a", "a", 0)
        );
    }
    for (method, name) in NUMBER {
        if !ops.has(name) || name == "text" {
            continue;
        }
        let asked = cases(classes, method, "a", "a", 0);
        let _ = write!(
            text,
            "fn __py_o_{name}(a):\n{asked}    return {name}(a)\nfn __py_o_as_{name}(a):\n{asked}    return a\n"
        );
        if name == "round" {
            let _ = write!(
                text,
                "fn __py_o_round_to(a, b):\n{}    return round(a, b)\n",
                cases(classes, method, "a", "a, b", 1)
            );
        }
    }
    if ops.has("text") {
        // `__str__` first: a class with both is shown by it.
        let _ = write!(
            text,
            "fn __py_o_as_text(a):\n{}{}    return a\n",
            cases(classes, "__str__", "a", "a", 0),
            cases(classes, "__repr__", "a", "a", 0)
        );
    }
    if ops.has("len") {
        let _ = write!(
            text,
            "fn __py_o_len(a):\n{}    return len(a)\n",
            cases(classes, "__len__", "a", "a", 0)
        );
    }
    if ops.has("truth") {
        let mut asked = cases(classes, "__bool__", "a", "a", 0);
        for m in classes.methods.get("__len__").into_iter().flatten() {
            let _ = writeln!(
                asked,
                "    if type(a) == \"{}\":\n        return {}(a) != 0",
                m.class, m.function
            );
        }
        let _ = write!(text, "fn __py_o_truth(a):\n{asked}    return bool(a)\n");
    }
    if ops.has("contains") {
        let _ = write!(
            text,
            "fn __py_o_contains(a, b):\n{}    return a.contains(b)\n",
            cases(classes, "__contains__", "a", "a, b", 1)
        );
    }
    if ops.has("getitem") {
        let _ = write!(
            text,
            "fn __py_o_getitem(a, b):\n{}    return a[b]\n",
            cases(classes, "__getitem__", "a", "a, b", 1)
        );
    }
    if ops.has("iter") {
        let _ = writeln!(text, "fn __py_o_iter(x):\n    v = x");
        for m in classes.methods.get("__iter__").into_iter().flatten() {
            let _ = writeln!(
                text,
                "    if type(x) == \"{}\":\n        v = {}(x)",
                m.class, m.function
            );
        }
        // An object that is its own iterator: its `__next__` until it raises.
        for m in classes.methods.get("__next__").into_iter().flatten() {
            let _ = writeln!(
                text,
                "    if type(v) == \"{0}\":\n        out = []\n        going = true\n        while going:\n            try:\n                out.push({1}(v))\n            except e:\n                if not str(e).starts_with(\"StopIteration\"):\n                    raise str(e)\n                going = false\n        return out",
                m.class, m.function
            );
        }
        text.push_str("    return v\n");
    }
    if ops.active.contains("lt") {
        let kinds: Vec<String> = classes
            .methods
            .get("__lt__")
            .into_iter()
            .chain(classes.methods.get("__gt__"))
            .flatten()
            .map(|m| format!("type(items[0]) != \"{}\"", m.class))
            .collect();
        let _ = writeln!(
            text,
            "fn __py_o_sorted(xs):\n    items = __py_list(xs)\n    if len(items) < 2 or ({}):\n        return sorted(items)\n    out = []\n    for x in items:\n        lo = 0\n        hi = len(out)\n        while lo < hi:\n            mid = (lo + hi) / 2\n            if __py_o_lt(x, out[mid]):\n                hi = mid\n            else:\n                lo = mid + 1\n        out.insert(lo, x)\n    return out",
            if kinds.is_empty() {
                "true".to_string()
            } else {
                kinds.join(" and ")
            }
        );
    }
    if ops.active.contains("add") {
        text.push_str(
            "fn __py_o_sum(xs, start):\n    t = start\n    for x in xs:\n        t = __py_o_add(t, x)\n    return t\n",
        );
    }
    let first = program.functions.len();
    add(program, &text)?;
    defaults(program, classes, first);
    Ok(())
}

/// `__py_reprd(v)`: a value as Python's `repr` shows it, objects by their own `__repr__`.
pub(crate) fn nested_reprs(program: &mut Program, classes: &Classes) -> Result<(), LangError> {
    let mut text = String::from("fn __py_reprd(v):\n");
    text.push_str(&cases(classes, "__repr__", "v", "v", 0));
    text.push_str(
        "    kind = __py_what(v)
    if kind == \"list\":
        return \"[\" + \", \".join([__py_reprd(x) for x in v]) + \"]\"
    if kind == \"tuple\":
        if len(v) == 1:
            return \"(\" + __py_reprd(v[0]) + \",)\"
        return \"(\" + \", \".join([__py_reprd(x) for x in v]) + \")\"
    if (kind == \"set\" or kind == \"frozenset\") and len(v) > 0:
        inside = \"\\{\" + \", \".join([__py_reprd(x) for x in v]) + \"\\}\"
        if kind == \"frozenset\":
            return \"frozenset(\" + inside + \")\"
        return inside
    if kind == \"dict\" or kind == \"Counter\" and len(v) > 0:
        keys = [k for k in v]
        if kind == \"Counter\":
            keys = keys by -v[it]
        inside = \"\\{\" + \", \".join([__py_reprd(k) + \": \" + __py_reprd(v[k]) for k in keys]) + \"\\}\"
        if kind == \"Counter\":
            return \"Counter(\" + inside + \")\"
        return inside
    return __py_repr(v)
",
    );
    add(program, &text)
}

/// The kinds of values by the names Python gives them.
fn python_kind(name: &str) -> Option<&'static str> {
    Some(match name {
        "int" => "Int",
        "float" => "Float",
        "str" => "String",
        "bool" => "Bool",
        "list" => "list",
        "tuple" => "tuple",
        "set" => "set",
        "dict" => "dict",
        "bytes" => "bytes",
        "bytearray" => "bytearray",
        _ => return None,
    })
}

/// `type(x) == int`, `type(x).__name__`, `print(type(x))` in a program read by Python's
/// rules: the kind of a value under Python's name for it.
pub(crate) fn type_names(program: &mut Program, classes: &Classes) {
    // Names the program gives values of its own: `list = [1]`, `def f(str):`.
    let mut own: BTreeSet<String> = program.functions.iter().map(|f| f.name.clone()).collect();
    for f in &program.functions {
        own.extend(f.params.iter().map(|p| p.name.clone()));
    }
    crate::desugar::walk_program_stmts(program, &mut |s| {
        if let Stmt::Assign { name, .. } | Stmt::For { var: name, .. } = s {
            own.insert(name.clone());
        }
    });
    // What is shown as a text: a type, and a `range`, which is no list to Python.
    let shows = |a: &mut Expr, line: usize| match a {
        Expr::Call { name, args, .. } if name == "type" && args.len() == 1 => {
            if matches!(&args[0], Expr::Var(n, _) if python_kind(n).is_some() && !own.contains(n)) {
                *a = Expr::StrLit("<class 'type'>".into(), line);
            } else {
                show_type(a, line);
            }
        }
        Expr::Call { name, args, .. }
            if name == "range"
                && !own.contains("range")
                && matches!(args.len(), 1..=3)
                && args
                    .iter()
                    .all(|x| crate::habit_calls::named_parts(x).is_none()) =>
        {
            let mut all = std::mem::take(args);
            if all.len() == 1 {
                all.insert(0, Expr::IntLit(0, line));
            }
            if all.len() == 2 {
                all.push(Expr::IntLit(1, line));
            }
            *a = call("__py_rangeshown", all, line);
        }
        _ => {}
    };
    let own: BTreeSet<String> = program.functions.iter().map(|f| f.name.clone()).collect();
    if own.contains("type") {
        return;
    }
    let is_type =
        |e: &Expr| matches!(e, Expr::Call { name, args, .. } if name == "type" && args.len() == 1);
    let change = |e: &mut Expr| match e {
        // `x.__class__` is `type(x)`.
        Expr::FieldAccess {
            target,
            field,
            line,
        } if field == "__class__" => {
            let line = *line;
            let x = take(target, line);
            *e = call("type", vec![x], line);
        }
        Expr::FieldAccess {
            target,
            field,
            line,
        } if field == "__name__" && is_type(target) => {
            let line = *line;
            if let Expr::Call { args, .. } = &mut **target {
                let x = take(&mut args[0], line);
                *e = call("__py_typename", vec![x], line);
            }
        }
        // `type(x) is int`.
        Expr::Call { name, args, line }
            if name == crate::pyrt::IS_FN && args.len() == 2 && args.iter().any(is_type) =>
        {
            let line = *line;
            let (right, left) = (args.pop(), args.pop());
            if let (Some(left), Some(right)) = (left, right) {
                *e = Expr::Binary {
                    op: BinOp::Eq,
                    left: Box::new(left),
                    right: Box::new(right),
                    line,
                };
            }
        }
        Expr::Binary {
            op: BinOp::Eq | BinOp::Ne,
            left,
            right,
            ..
        } if is_type(left) || is_type(right) => {
            // `type(x) is tuple`: kinds Ahsare's own `type` does not tell apart.
            let told = [&*left, &*right].iter().any(|side| {
                matches!(&***side, Expr::Var(n, _) if matches!(n.as_str(), "list" | "tuple" | "set" | "dict" | "bytes" | "bytearray"))
            });
            if told {
                for side in [&mut *left, &mut *right] {
                    if let Expr::Call { name, .. } = &mut **side {
                        if name == "type" {
                            *name = crate::pyrt::WHAT_FN.to_string();
                        }
                    }
                }
            }
            for side in [left, right] {
                if let Expr::Var(n, line) = &**side {
                    let kind = python_kind(n)
                        .map(str::to_string)
                        .or_else(|| classes.parents.contains_key(n.as_str()).then(|| n.clone()));
                    if let Some(kind) = kind {
                        **side = Expr::StrLit(kind, *line);
                    }
                }
            }
        }
        // `len(text.encode())`: the bytes, where a text counts characters.
        Expr::Call { name, args, line }
            if name == "len"
                && matches!(args.as_slice(), [Expr::MethodCall { method, .. }] if method == "encode") =>
        {
            let line = *line;
            if let Expr::MethodCall { target, .. } = &mut args[0] {
                let text = take(target, line);
                *e = crate::habit_calls::library_call("utf8len", vec![text], line);
            }
        }
        Expr::Print { args, line } => {
            for a in args.iter_mut() {
                shows(a, *line);
            }
        }
        Expr::StrInterp(parts, line) => {
            for p in parts {
                if let crate::ast::InterpPart::Expr(a) = p {
                    shows(a, *line);
                }
            }
        }
        Expr::Call { name, args, line } if (name == "str" || name == "repr") && args.len() == 1 => {
            shows(&mut args[0], *line);
        }
        _ => {}
    };
    // Twice: the first turns `is` between types into the `==` the second reads.
    for _ in 0..2 {
        for f in program.functions.iter_mut().filter(|f| f.line > 0) {
            crate::desugar::walk_stmts(&mut f.body, &mut |e| change(e));
        }
        crate::desugar::walk_stmts(&mut program.top_stmts, &mut |e| change(e));
    }
}

/// `type(x)` as `<class 'int'>`.
fn show_type(e: &mut Expr, line: usize) {
    if let Expr::Call { args, .. } = e {
        let x = take(&mut args[0], line);
        *e = call("__py_typeshown", vec![x], line);
    }
}

/// Adds the functions of `text`, written in Ahsare; the library's `/` stays whole there.
fn add(program: &mut Program, text: &str) -> Result<(), LangError> {
    let mut tokens = crate::lexer::lex_plain(text)?;
    for t in &mut tokens {
        t.line = 0;
    }
    let mut made = crate::parser::parse_raw(&tokens)?.functions;
    // The middle of a search: `/` is Ahsare's here, whatever the program is read by.
    for f in &mut made {
        if f.name == "__py_o_sorted" {
            crate::desugar::walk_stmts(&mut f.body, &mut |e| {
                if let Expr::Binary {
                    op: BinOp::Div,
                    left,
                    right,
                    line,
                } = e
                {
                    let line = *line;
                    *e = call(
                        crate::habit_calls::FLOOR_DIV_FN,
                        vec![take(left, line), take(right, line)],
                        line,
                    );
                }
            });
        }
    }
    program.functions.extend(made);
    Ok(())
}

/// Whether a list is one of paths: `folder.glob(..)`, or its elements chosen.
fn gives_paths(e: &Expr) -> bool {
    match e {
        Expr::Call { name, args, .. } => {
            matches!(
                name.as_str(),
                "__pl_path_glob" | "__pl_path_rglob" | "__pl_path_iterdir"
            ) || name == "list" && args.first().is_some_and(gives_paths)
        }
        Expr::ListComp {
            item, vars, iter, ..
        } => matches!(&**item, Expr::Var(n, _) if vars.first() == Some(n)) && gives_paths(iter),
        _ => false,
    }
}

/// `hasattr(x, "name")`, `getattr(x, "name", other)`: the fields of an object, the names of
/// what `parse_args` gives, and the methods the classes declare.
fn attributes(program: &mut Program, classes: &Classes) {
    if program
        .functions
        .iter()
        .any(|f| f.name == "getattr" || f.name == "hasattr")
    {
        return;
    }
    let methods = |line: usize| {
        let all = classes.methods.keys().chain(&classes.properties);
        Expr::ListLit(all.map(|m| Expr::StrLit(m.clone(), line)).collect(), line)
    };
    crate::desugar::walk_program_exprs(program, &mut |e| {
        let Expr::Call { name, args, line } = e else {
            return;
        };
        let line = *line;
        let has = name == "hasattr" && args.len() == 2;
        if !has && !(name == "getattr" && matches!(args.len(), 2 | 3)) {
            return;
        }
        let word = match &args[1] {
            Expr::StrLit(s, _) => Some(s.clone()),
            _ => None,
        };
        if let (Some(field), 2, false) = (&word, args.len(), has) {
            *e = Expr::FieldAccess {
                target: Box::new(take(&mut args[0], line)),
                field: field.clone(),
                line,
            };
            return;
        }
        let mut given = std::mem::take(args);
        let owners = word
            .as_ref()
            .filter(|_| has)
            .and_then(|w| classes.methods.get(w));
        // A method is an attribute of every class that has it.
        let of_class: Vec<Expr> = owners
            .into_iter()
            .flatten()
            .map(|m| Expr::Binary {
                op: BinOp::Eq,
                left: Box::new(call("type", vec![given[0].clone()], line)),
                right: Box::new(Expr::StrLit(m.class.clone(), line)),
                line,
            })
            .collect();
        given.push(if of_class.is_empty() {
            methods(line)
        } else {
            Expr::ListLit(Vec::new(), line)
        });
        let asked = crate::habit_calls::library_call(name, given, line);
        *e = of_class
            .into_iter()
            .rev()
            .fold(asked, |rest, one| Expr::Binary {
                op: BinOp::Or,
                left: Box::new(one),
                right: Box::new(rest),
                line,
            });
    });
}

/// `f(x)` where the value `f` is an object with a `__call__`.
pub(crate) fn value_calls(program: &mut Program, classes: &Classes) {
    let Some(all) = classes.methods.get("__call__") else {
        return;
    };
    for f in &mut program.functions {
        let Some(n) = f
            .name
            .strip_prefix("__py_call")
            .and_then(|n| n.parse::<usize>().ok())
        else {
            continue;
        };
        if f.params.len() != n + 1 {
            continue;
        }
        let args: Vec<Expr> = f
            .params
            .iter()
            .map(|p| Expr::Var(p.name.clone(), 0))
            .collect();
        for m in all.iter().filter(|m| m.sig.params.len() >= n) {
            // The defaults of what the call leaves out.
            let rest: Option<Vec<Expr>> = (n..m.sig.params.len())
                .map(|k| m.sig.defaults.get(k).cloned().flatten())
                .collect();
            let Some(rest) = rest else {
                continue;
            };
            let mut given = args.clone();
            given.extend(rest);
            // In front of the error the function ends with.
            let end = f.body.len().saturating_sub(1);
            f.body.insert(
                end,
                Stmt::If {
                    cond: Expr::Binary {
                        op: BinOp::Eq,
                        left: Box::new(call("type", vec![args[0].clone()], 0)),
                        right: Box::new(Expr::StrLit(m.class.clone(), 0)),
                        line: 0,
                    },
                    then_body: vec![Stmt::Return {
                        value: Some(call(&m.function, given, 0)),
                        line: 0,
                    }],
                    else_body: Vec::new(),
                    line: 0,
                },
            );
        }
    }
}

/// `b.x = v` where a class has an `@x.setter`.
fn setters(program: &mut Program, classes: &Classes) -> Result<(), LangError> {
    let named: Vec<&String> = classes
        .methods
        .keys()
        .filter(|m| m.starts_with("__set_"))
        .collect();
    if named.is_empty() {
        return Ok(());
    }
    // The store goes through a function: there a value may be of any class, while where it is
    // written the checker knows the class and would refuse the plain store it never reaches.
    let mut text = String::new();
    for setter in &named {
        let field = setter.trim_start_matches("__set_");
        let _ = writeln!(text, "fn __py_store_{field}(o, v):");
        for (k, m) in classes.methods[*setter].iter().enumerate() {
            let _ = writeln!(
                text,
                "    {} type(o) == \"{}\":\n        {}(o, v)",
                if k == 0 { "if" } else { "elif" },
                m.class,
                m.function
            );
        }
        let _ = writeln!(text, "    else:\n        o.{field} = v");
    }
    crate::desugar::walk_program_stmts(program, &mut |s| {
        let Stmt::FieldAssign {
            target,
            field,
            op,
            value,
            line,
        } = s
        else {
            return;
        };
        if !classes.methods.contains_key(&format!("__set_{field}")) {
            return;
        }
        let line = *line;
        let given = match op {
            None => value.clone(),
            Some(o) => Expr::Binary {
                op: o.bin_op(),
                left: Box::new(Expr::FieldAccess {
                    target: Box::new(target.clone()),
                    field: field.clone(),
                    line,
                }),
                right: Box::new(value.clone()),
                line,
            },
        };
        *s = Stmt::Expr {
            expr: call(
                &format!("__py_store_{field}"),
                vec![target.clone(), given],
                line,
            ),
            line,
        };
    });
    add(program, &text)
}

/// `@property`, `Name.make(..)` of a `@staticmethod` or `@classmethod`, `Name.LIMIT`; the
/// methods and the fields of paths and dates.
fn members(program: &mut Program, classes: &Classes) {
    let uses = crate::pylib::uses();
    let library = uses.paths || uses.dates;
    if classes.properties.is_empty()
        && classes.statics.is_empty()
        && classes.constants.is_empty()
        && classes.enums.is_empty()
        && classes.parents.is_empty()
        && !library
    {
        return;
    }
    let mut text = String::new();
    for name in &classes.properties {
        let _ = write!(
            text,
            "fn __py_p_{name}(a):\n{}    return a.{name}\n",
            cases(classes, name, "a", "a", 0)
        );
    }
    // The walk has read `path.read_bytes()` before the call around it.
    let nested = |e: &Expr| matches!(e, Expr::Call { name, args, .. } if name == "__pl_path_read_bytes" && args.len() == 1);
    let members_of = |n: &str, line: usize| {
        classes
            .enums
            .get(n)
            .map(|all| Expr::ListLit(all.clone(), line))
    };
    let change = |e: &mut Expr| match e {
        // `sorted(folder.rglob("*"))`: Python orders paths by their parts, so `a/x` comes
        // before `a-b`.
        Expr::Call { name, args, line }
            if name == "sorted"
                && uses.paths
                && args.first().is_some_and(gives_paths)
                && !args
                    .iter()
                    .any(|a| matches!(crate::habit_calls::named_parts(a), Some(("key", _)))) =>
        {
            let line = *line;
            let parts = Expr::MethodCall {
                target: Box::new(Expr::Var("__p".into(), line)),
                method: "replace".into(),
                args: vec![
                    Expr::StrLit("/".into(), line),
                    Expr::StrLit("\0".into(), line),
                ],
                line,
            };
            let key = crate::habit_calls::lambda(vec![Expr::Var("__p".into(), line)], parts, line);
            args.push(crate::habit_calls::named("key".into(), key, line));
        }
        // `list(Color)`, `Color("red")`.
        Expr::Call { name, args, line } if classes.enums.contains_key(name.as_str()) => {
            if let (Some(all), [value]) = (members_of(name, *line), args.as_slice()) {
                *e = call("__pl_enum_of", vec![all, value.clone()], *line);
            }
        }
        // `for c in Color`, `Color["RED"]`.
        Expr::Var(n, line) if classes.enums.contains_key(n.as_str()) => {
            if let Some(all) = members_of(n, *line) {
                *e = all;
            }
        }
        // `hashlib.sha256(path.read_bytes())`: the digest of the file, text or not.
        Expr::Call { name, args, line }
            if name.starts_with("__pl_hashlib_") && args.len() == 1 && nested(&args[0]) =>
        {
            let kind = name["__pl_hashlib_".len()..].to_string();
            if let Expr::Call { args, .. } = &mut args[0] {
                let line = *line;
                let path = take(&mut args[0], line);
                *e = call(
                    "__pl_hashlib_filehash",
                    vec![Expr::StrLit(kind, line), path],
                    line,
                );
            }
        }
        Expr::MethodCall {
            target,
            method,
            args,
            line,
        } => {
            let line = *line;
            let object = match &**target {
                Expr::Var(n, _) => Some(n.as_str()),
                _ => None,
            };
            if let Some(function) = object
                .and_then(|n| classes.statics.get(&(n.to_string(), method.clone())))
                // `self.helper(x)`: when one class has a function of that name.
                .or_else(|| {
                    let mut all = classes
                        .statics
                        .iter()
                        .filter(|((_, m), _)| m == method)
                        .map(|(_, f)| f);
                    let first = all.next()?;
                    (all.all(|f| f == first)
                        && !classes.methods.contains_key(method.as_str())
                        && !crate::habit_lift::is_plain_method(method))
                    .then_some(first)
                })
            {
                *e = call(function, std::mem::take(args), line);
                return;
            }
            if !library || classes.methods.contains_key(method.as_str()) {
                return;
            }
            // `when.replace(hour=0)`: a text's own `replace` takes no names.
            let named = args
                .iter()
                .any(|a| crate::habit_calls::named_parts(a).is_some());
            let function = if uses.dates && method == "replace" && named {
                Some("__pl_dt_set".to_string())
            } else if uses.paths && method == "open" {
                Some("open".to_string())
            } else {
                crate::pylib::member(method, false)
            };
            if let Some(function) = function {
                let mut all = vec![take(target, line)];
                all.append(args);
                *e = call(&function, all, line);
            }
        }
        Expr::FieldAccess {
            target,
            field,
            line,
        } => {
            let line = *line;
            // The class's name was read as the list of its members a moment ago.
            if let Expr::ListLit(all, _) = &**target {
                let named = all.iter().find(|m| {
                    matches!(m, Expr::Call { name, args, .. }
                        if name == "__pl_enum_Member"
                            && matches!(args.get(1), Some(Expr::StrLit(s, _)) if s == field))
                });
                if let Some(member) = named {
                    *e = member.clone();
                    return;
                }
            }
            if let (Expr::Var(n, _), "__name__") = (&**target, field.as_str()) {
                if classes.parents.contains_key(n.as_str()) {
                    *e = Expr::StrLit(n.clone(), line);
                    return;
                }
            }
            if let Expr::Var(n, _) = &**target {
                if let Some(value) = classes.constants.get(&(n.clone(), field.clone())) {
                    *e = value.clone();
                    return;
                }
            }
            let function = if classes.properties.contains(field.as_str()) {
                Some(format!("__py_p_{field}"))
            } else {
                crate::pylib::member(field, true)
            };
            if let Some(function) = function {
                *e = call(&function, vec![take(target, line)], line);
            }
        }
        Expr::Index {
            target,
            index,
            line,
        } if matches!(&**target, Expr::ListLit(all, _)
            if matches!(all.first(), Some(Expr::Call { name, .. }) if name == "__pl_enum_Member"))
            && !matches!(**index, Expr::IntLit(..)) =>
        {
            let line = *line;
            let (all, name) = (take(target, line), take(index, line));
            *e = call("__pl_enum_named", vec![all, name], line);
        }
        _ => {}
    };
    for f in program.functions.iter_mut().filter(|f| f.line > 0) {
        crate::desugar::walk_stmts(&mut f.body, &mut |e| change(e));
    }
    crate::desugar::walk_stmts(&mut program.top_stmts, &mut |e| change(e));
    for g in &mut program.globals {
        crate::desugar::walk_expr(&mut g.init, &mut |e| change(e));
    }
    // The text is made here and always reads.
    let _ = add(program, &text);
}
