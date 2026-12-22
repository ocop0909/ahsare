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
const BINARY: [(&str, &str, &str, &str); 11] = [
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

/// The lines that hand a value of each class to its method.
fn cases(classes: &Classes, method: &str, value: &str, args: &str, argc: usize) -> String {
    let mut out = String::new();
    for m in classes.methods.get(method).into_iter().flatten() {
        // A method with more parameters than the operator gives is called with fewer.
        if m.sig.params.len() < argc {
            continue;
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

    fn expr(&self, e: &mut Expr) {
        match e {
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
                let settled = matches!(op, BinOp::Eq | BinOp::Ne)
                    && (literal(left) || literal(right))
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
            Expr::ListComp { iter, .. } => self.iterated(iter),
            Expr::Call { name, args, line } => {
                let line = *line;
                match (name.as_str(), args.as_mut_slice()) {
                    (crate::habit_calls::FLOOR_DIV_FN, [_, _])
                        if self.active.contains("floordiv") =>
                    {
                        *name = "__py_o_floordiv".into()
                    }
                    ("len", [_]) if self.has("len") => *name = "__py_o_len".into(),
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
                Stmt::While { body, .. } => self.stmts(body),
                Stmt::If {
                    then_body,
                    else_body,
                    ..
                } => {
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

/// `cart.add(a).add(b)` where `add` ends with `return self`: a method is lent the object it is
/// called on, and what it returns is a value of its own, so the second call would change a
/// copy. Each call becomes a line that changes the object itself.
pub(crate) fn split_chains(program: &mut Program, classes: &Classes) {
    let mut fluent: BTreeSet<String> = BTreeSet::new();
    for (name, all) in &classes.methods {
        let gives_self = |function: &str| {
            program
                .functions
                .iter()
                .find(|f| f.name == function)
                .is_some_and(|f| {
                    let this = f.params.first().map(|p| p.name.as_str());
                    let (mut some, mut only) = (false, true);
                    returns(&f.body, &mut |v| {
                        some = true;
                        only &= matches!(v, Some(Expr::Var(n, _)) if Some(n.as_str()) == this);
                    });
                    some && only
                })
        };
        if all.iter().all(|m| gives_self(&m.function)) {
            fluent.insert(name.clone());
        }
    }
    if fluent.is_empty() {
        return;
    }
    let mut count = 0;
    for f in program.functions.iter_mut().filter(|f| f.line > 0) {
        chains(&mut f.body, &fluent, &mut count);
    }
    chains(&mut program.top_stmts, &fluent, &mut count);
}

fn returns(body: &[Stmt], f: &mut dyn FnMut(Option<&Expr>)) {
    for s in body {
        match s {
            Stmt::Return { value, .. } => f(value.as_ref()),
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                returns(then_body, f);
                returns(else_body, f);
            }
            Stmt::While { body, .. } | Stmt::For { body, .. } => returns(body, f),
            Stmt::Try { body, handler, .. } => {
                returns(body, f);
                returns(handler, f);
            }
            _ => {}
        }
    }
}

fn chains(body: &mut Vec<Stmt>, fluent: &BTreeSet<String>, count: &mut usize) {
    let mut i = 0;
    while i < body.len() {
        match &mut body[i] {
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                chains(then_body, fluent, count);
                chains(else_body, fluent, count);
            }
            Stmt::While { body, .. } | Stmt::For { body, .. } => chains(body, fluent, count),
            Stmt::Try { body, handler, .. } => {
                chains(body, fluent, count);
                chains(handler, fluent, count);
            }
            _ => {}
        }
        let mut before = Vec::new();
        if let Stmt::Expr { expr: value, .. }
        | Stmt::Assign { value, .. }
        | Stmt::Let { value, .. }
        | Stmt::Return {
            value: Some(value), ..
        } = &mut body[i]
        {
            // `print(cart.add(a).total())`: what is shown.
            let value = match value {
                Expr::Call { name, args, .. }
                    if args.len() == 1
                        && (name == crate::desugar::SHOW_MARK || name == "print") =>
                {
                    &mut args[0]
                }
                Expr::Print { args, .. } if args.len() == 1 => &mut args[0],
                other => other,
            };
            if let Expr::MethodCall { target, .. } = value {
                unchain(target, fluent, count, &mut before);
            }
        }
        let n = before.len();
        body.splice(i..i, before);
        i += 1 + n;
    }
}

/// `target` is what a method is called on: when it is itself a call that gives its object
/// back, that call goes before the line and the object stands in its place.
fn unchain(target: &mut Expr, fluent: &BTreeSet<String>, count: &mut usize, out: &mut Vec<Stmt>) {
    let Expr::MethodCall {
        target: inner,
        method,
        line,
        ..
    } = target
    else {
        return;
    };
    if !fluent.contains(method.as_str()) {
        return;
    }
    let line = *line;
    unchain(inner, fluent, count, out);
    if !place(inner) {
        // `Query().where(..).limit(5)`: the new object gets a name.
        *count += 1;
        let name = format!("__py_link{count}");
        let made = std::mem::replace(&mut **inner, Expr::Var(name.clone(), line));
        out.push(Stmt::Assign {
            name,
            value: made,
            line,
        });
    }
    let object = (**inner).clone();
    let call = std::mem::replace(target, object);
    out.push(Stmt::Expr { expr: call, line });
}

/// The pass. Runs after the classes became models, before Python's rules are applied.
pub(crate) fn operators(program: &mut Program, classes: &Classes) -> Result<(), LangError> {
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
    if ops.has("len") {
        let _ = write!(
            text,
            "fn __py_o_len(a):\n{}    return len(a)\n",
            cases(classes, "__len__", "a", "a", 0)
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
    add(program, &text)
}

/// `__py_reprd(v)`: a value as Python's `repr` shows it, objects by their own `__repr__`.
pub(crate) fn nested_reprs(program: &mut Program, classes: &Classes) -> Result<(), LangError> {
    let mut text = String::from("fn __py_reprd(v):\n");
    text.push_str(&cases(classes, "__repr__", "v", "v", 0));
    text.push_str(
        "    if type(v) == \"List\":\n        return \"[\" + \", \".join([__py_reprd(x) for x in v]) + \"]\"\n    if type(v) == \"Map\":\n        return \"\\{\" + \", \".join([__py_repr(k) + \": \" + __py_reprd(v[k]) for k in v]) + \"\\}\"\n    return __py_repr(v)\n",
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
        "list" | "tuple" => "List",
        "dict" => "Map",
        _ => return None,
    })
}

/// `type(x) == int`, `type(x).__name__`, `print(type(x))` in a program read by Python's
/// rules: the kind of a value under Python's name for it.
pub(crate) fn type_names(program: &mut Program, classes: &Classes) {
    let own: BTreeSet<String> = program.functions.iter().map(|f| f.name.clone()).collect();
    if own.contains("type") {
        return;
    }
    let is_type =
        |e: &Expr| matches!(e, Expr::Call { name, args, .. } if name == "type" && args.len() == 1);
    let change = |e: &mut Expr| match e {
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
        Expr::Binary {
            op: BinOp::Eq | BinOp::Ne,
            left,
            right,
            ..
        } if is_type(left) || is_type(right) => {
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
            for a in args.iter_mut().filter(|a| is_type(a)) {
                show_type(a, *line);
            }
        }
        Expr::StrInterp(parts, line) => {
            for p in parts {
                if let crate::ast::InterpPart::Expr(a) = p {
                    if is_type(a) {
                        show_type(a, *line);
                    }
                }
            }
        }
        Expr::Call { name, args, line }
            if (name == "str" || name == "repr") && args.len() == 1 && is_type(&args[0]) =>
        {
            show_type(&mut args[0], *line);
        }
        _ => {}
    };
    for f in program.functions.iter_mut().filter(|f| f.line > 0) {
        crate::desugar::walk_stmts(&mut f.body, &mut |e| change(e));
    }
    crate::desugar::walk_stmts(&mut program.top_stmts, &mut |e| change(e));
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

/// `@property`, `Name.make(..)` of a `@staticmethod` or `@classmethod`, `Name.LIMIT`; the
/// methods and the fields of paths and dates.
fn members(program: &mut Program, classes: &Classes) {
    let uses = crate::pylib::uses();
    let library = uses.paths || uses.dates;
    if classes.properties.is_empty()
        && classes.statics.is_empty()
        && classes.constants.is_empty()
        && classes.enums.is_empty()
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
