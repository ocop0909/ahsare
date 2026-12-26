//! Every core, with no change to the program (docs/DESIGN_V38.md).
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
/// `__par_pre(items, "item function", "", [captured values], plain only, from)`: the items of a call a `for`
/// loop makes for every element, worked out before the loop, up to the first that fails.
pub(crate) const PAR_PRE: &str = "__par_pre";

/// `__par_fork(name, captured)`: the two values of the function `name` made for two calls of
/// a recursive function (`f(a) + f(b)`), worked out on two threads when the calls take long
/// enough, else one after the other (docs/DESIGN_V172.md). Gives `[true, first, second]`,
/// or `[false]` when a call failed: the statement then runs as written.
pub(crate) const PAR_FORK: &str = "__par_fork";

/// `__par_fork_try()`: whether [`PAR_FORK`] may make its two calls side by side here.
pub(crate) const PAR_FORK_TRY: &str = "__par_fork_try";
/// `__par_ints(a, b)`: whether both are whole numbers, so a counted `while` may run as the
/// loop over the range it counts through (docs/DESIGN_V176.md).
pub(crate) const PAR_INTS: &str = "__par_ints";
/// `__par_ok(elements, i, element)`: whether the value at `i` of a part `__par_pre` made in
/// checked mode was worked out from this same element (docs/DESIGN_V129.md).
pub(crate) const PAR_OK: &str = "__par_ok";

/// Methods that change the value they are called on.
fn changes_target(method: &str) -> bool {
    crate::stdlib::is_mutating_list_method(method)
        || matches!(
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
            | FILL_FN
            | crate::pysys::SYS_FN
            | crate::pysys::LIB_FN
            | RANDOM_FN
            | BELOW_FN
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
    /// Functions found to change something outside themselves.
    unsafe_fns: HashSet<&'a str>,
    /// For each safe function, the parameters whose list, map or record it changes: a call
    /// is safe when it hands those a value of the caller's own.
    changes: HashMap<&'a str, BTreeSet<usize>>,
    /// For each function, the names from outside it that it or the functions it calls read.
    reads: HashMap<&'a str, BTreeSet<String>>,
    /// Names share their objects (docs/DESIGN_V69.md): a local name may stand for a list of
    /// the script's, so only one that was made in the function is the function's own.
    one_object: bool,
}

/// The names a body only ever gives values made there, and among them those whose items are
/// made there too.
#[derive(Default)]
struct Made {
    not_own: HashSet<String>,
    not_deep: HashSet<String>,
}

/// Whether `e` makes a new value; with `deep`, one whose items are new or plain as well.
fn is_made(e: &Expr, deep: bool) -> bool {
    match e {
        Expr::IntLit(..)
        | Expr::FloatLit(..)
        | Expr::BoolLit(..)
        | Expr::StrLit(..)
        | Expr::StrInterp(..)
        | Expr::UnitLit(..)
        | Expr::Unary { .. }
        | Expr::Range { .. } => true,
        Expr::ListLit(items, _) => !deep || items.iter().all(|x| is_made(x, true)),
        Expr::MapLit(pairs, _) => !deep || pairs.iter().all(|(_, x)| is_made(x, true)),
        Expr::ListComp { item, .. } => !deep || is_made(item, true),
        Expr::ModelInit { fields, .. } => !deep || fields.iter().all(|(_, x)| is_made(x, true)),
        Expr::Binary {
            op, left, right, ..
        } => match op {
            crate::ast::BinOp::Add => !deep || is_number(left) || is_number(right),
            // `[[0] * 3] * 2`: the same row twice.
            crate::ast::BinOp::Mul => {
                !deep || !matches!(**left, Expr::ListLit(..)) || is_made(left, true)
            }
            _ => true,
        },
        Expr::Call { name, .. } => {
            let plain = matches!(
                name.as_str(),
                "len" | "int" | "float" | "str" | "abs" | "sum" | "round" | "min" | "max"
            );
            // `open(path)` reads the file into a new list of lines (texts: plain items).
            plain
                || name == crate::habit_calls::OPEN_FN
                || !deep
                    && (matches!(name.as_str(), "sorted" | "reversed" | "list" | "dict")
                        || matches!(
                            name.as_str(),
                            "__py_list" | "__py_copy" | "__py_dict" | "__py_unique"
                        )
                        || name.starts_with("__py_new_"))
        }
        _ => false,
    }
}

fn is_number(e: &Expr) -> bool {
    use crate::ast::BinOp::*;
    match e {
        Expr::IntLit(..) | Expr::FloatLit(..) => true,
        Expr::Binary {
            op, left, right, ..
        } => match op {
            Sub | Div | Rem => true,
            Mul | Add => is_number(left) || is_number(right) || *op == Mul,
            _ => false,
        },
        _ => false,
    }
}

impl Made {
    fn read(&mut self, body: &[Stmt]) {
        for s in body {
            match s {
                Stmt::Let { name, value, .. } | Stmt::Assign { name, value, .. } => {
                    if !is_made(value, false) {
                        self.not_own.insert(name.clone());
                    }
                    if !is_made(value, true) {
                        self.not_deep.insert(name.clone());
                    }
                }
                // What is put into a list may be anyone's.
                Stmt::CompoundAssign { name, value, .. } => {
                    if !is_made(value, true) && !is_number(value) {
                        self.not_deep.insert(name.clone());
                    }
                }
                Stmt::IndexAssign { target, value, .. }
                | Stmt::FieldAssign { target, value, .. } => {
                    if let (Some(r), false) = (root(target), is_made(value, true)) {
                        self.not_deep.insert(r.to_string());
                    }
                }
                Stmt::For {
                    var, body, iter, ..
                } => {
                    if !matches!(iter, Expr::Range { .. }) {
                        self.not_own.insert(var.clone());
                        self.not_deep.insert(var.clone());
                    }
                    self.read(body);
                }
                Stmt::While { body, .. } => self.read(body),
                Stmt::If {
                    then_body,
                    else_body,
                    ..
                } => {
                    self.read(then_body);
                    self.read(else_body);
                }
                Stmt::Try { body, handler, .. } => {
                    self.read(body);
                    self.read(handler);
                }
                _ => {}
            }
        }
    }
}

/// What one body is found to do while it is read.
struct Body<'b> {
    params: &'b [String],
    locals: HashSet<&'b str>,
    /// Parameters whose value the body changes in place.
    changed: BTreeSet<usize>,
    ok: bool,
    /// Set where names share their objects.
    made: Option<Made>,
}

impl Body<'_> {
    /// A change to the value the place `target` starts from.
    fn change(&mut self, target: &Expr) {
        if let Some(made) = &self.made {
            // `x.append(v)` changes `x`; `x[0].append(v)` an item, which may be anyone's.
            let direct = matches!(target, Expr::Var(..));
            if let Some(r) = root(target) {
                let own = if direct {
                    !made.not_own.contains(r)
                } else {
                    !made.not_own.contains(r) && !made.not_deep.contains(r)
                };
                let local = self.locals.contains(r);
                let param = self.params.iter().any(|p| p == r);
                if local && !own || param && (!direct || !own) {
                    self.ok = false;
                    return;
                }
            } else if !is_made(target, false) {
                // `find(x).append(v)`: what a call gives.
                self.ok = false;
                return;
            }
        }
        match root(target) {
            Some(r) if self.locals.contains(r) => {}
            Some(r) => match self.params.iter().position(|p| p == r) {
                Some(i) => {
                    self.changed.insert(i);
                }
                None => self.ok = false,
            },
            // A value made on the spot.
            None => {}
        }
    }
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
            changes: HashMap::new(),
            reads: HashMap::new(),
            one_object: crate::effects::reads_as_python(program),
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
                let name = f.name.as_str();
                if e.unsafe_fns.contains(name) {
                    continue;
                }
                match e.read_fn(f) {
                    None => {
                        e.unsafe_fns.insert(name);
                        grew = true;
                    }
                    Some(changed) => {
                        let known = e.changes.entry(name).or_default();
                        if !changed.is_subset(known) {
                            known.extend(changed);
                            grew = true;
                        }
                    }
                }
            }
            if !grew {
                break;
            }
        }
        e.find_reads(program);
        e
    }

    /// Fills `reads`: the free names of each body, then those of the functions it calls.
    fn find_reads(&mut self, program: &'a Program) {
        let mut own: HashMap<&'a str, (BTreeSet<String>, BTreeSet<&'a str>)> = HashMap::new();
        for f in &program.functions {
            let mut bound: HashSet<&str> = HashSet::new();
            assigned(&f.body, &mut bound);
            let mut bound: BTreeSet<String> = bound
                .into_iter()
                .filter(|n| !self.globals.contains(n))
                .map(str::to_string)
                .collect();
            bound.extend(f.params.iter().map(|p| p.name.clone()));
            let mut free = BTreeSet::new();
            let mut called = BTreeSet::new();
            stmt_exprs(&f.body, &mut |e| {
                free_names(e, &bound, &mut free);
                visit(e, &mut |x| {
                    if let Expr::Call { name, .. } = x {
                        if let Some((k, _)) = self.fns.get_key_value(name.as_str()) {
                            called.insert(*k);
                        }
                    }
                });
            });
            let entry = own.entry(f.name.as_str()).or_default();
            entry.0.extend(free);
            entry.1.extend(called);
        }
        let mut reads: HashMap<&'a str, BTreeSet<String>> =
            own.iter().map(|(k, v)| (*k, v.0.clone())).collect();
        loop {
            let mut grew = false;
            for (name, (_, called)) in &own {
                let mut more = BTreeSet::new();
                for c in called {
                    if let Some(r) = reads.get(c) {
                        more.extend(r.iter().cloned());
                    }
                }
                let mine = reads.entry(name).or_default();
                let before = mine.len();
                mine.extend(more);
                grew |= mine.len() != before;
            }
            if !grew {
                break;
            }
        }
        self.reads = reads;
    }

    /// The functions that can reach themselves through the calls they make.
    fn recursive(&self) -> HashSet<&'a str> {
        let mut calls: HashMap<&'a str, BTreeSet<&'a str>> = HashMap::new();
        for (name, f) in &self.fns {
            let entry = calls.entry(name).or_default();
            stmt_exprs(&f.body, &mut |e| {
                visit(e, &mut |x| {
                    if let Expr::Call { name: callee, .. } = x {
                        if let Some((k, _)) = self.fns.get_key_value(callee.as_str()) {
                            entry.insert(*k);
                        }
                    }
                });
            });
        }
        let mut out = HashSet::new();
        for &start in calls.keys() {
            let mut seen: HashSet<&str> = HashSet::new();
            let mut todo: Vec<&str> = calls[start].iter().copied().collect();
            while let Some(f) = todo.pop() {
                if f == start {
                    out.insert(start);
                    break;
                }
                if seen.insert(f) {
                    if let Some(next) = calls.get(f) {
                        todo.extend(next.iter().copied());
                    }
                }
            }
        }
        out
    }

    /// The names from outside the functions that working out `e` reads.
    fn reads_of(&self, e: &Expr) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        free_names(e, &BTreeSet::new(), &mut out);
        visit(e, &mut |x| {
            if let Expr::Call { name, .. } = x {
                if let Some(r) = self.reads.get(name.as_str()) {
                    out.extend(r.iter().cloned());
                }
            }
        });
        out
    }

    /// Whether running `body` may change a list, map or record in place, or calls a
    /// function that may change something outside itself.
    fn changes_in_place(&self, body: &[Stmt]) -> bool {
        let mut found = false;
        stmt_exprs(body, &mut |e| {
            visit(e, &mut |x| match x {
                Expr::MethodCall { method, .. } if changes_target(method) => found = true,
                Expr::Call { name, args, .. }
                    if self
                        .changes
                        .get(name.as_str())
                        .is_some_and(|c| !c.is_empty())
                        || !self.call_safe(name, args) && !has_effect(name) =>
                {
                    found = true;
                }
                _ => {}
            });
        });
        found || has_place_change(body)
    }

    /// [`Self::changes_in_place`], but for changes made straight to one of `own`: a list
    /// method on it, or a place in it set (docs/DESIGN_V163.md).
    fn changes_in_place_but(&self, body: &[Stmt], own: &HashSet<String>) -> bool {
        let mine = |e: &Expr| matches!(e, Expr::Var(n, _) if own.contains(n));
        let mut found = false;
        stmt_exprs(body, &mut |e| {
            visit(e, &mut |x| match x {
                Expr::MethodCall { method, target, .. } if changes_target(method) && !mine(target) => {
                    found = true
                }
                Expr::Call { name, args, .. }
                    if self
                        .changes
                        .get(name.as_str())
                        .is_some_and(|c| !c.is_empty())
                        || !self.call_safe(name, args) && !has_effect(name) =>
                {
                    found = true;
                }
                _ => {}
            });
        });
        found || has_place_change_but(body, &mine)
    }

    /// The parameters `f` changes, or `None` when it changes something outside itself.
    fn read_fn(&self, f: &FnDecl) -> Option<BTreeSet<usize>> {
        // The network, tools, the clock: whatever else the function is allowed to reach.
        if !f.capabilities.missing_from(CapabilityMask::FS).is_pure() {
            return None;
        }
        let params: Vec<String> = f.params.iter().map(|p| p.name.clone()).collect();
        let mut locals: HashSet<&str> = HashSet::new();
        assigned(&f.body, &mut locals);
        let locals: HashSet<&str> = locals
            .into_iter()
            .filter(|n| !params.iter().any(|p| p == n) && !self.globals.contains(n))
            .collect();
        let mut body = Body {
            params: &params,
            locals,
            changed: BTreeSet::new(),
            ok: true,
            made: self.one_object.then(|| {
                let mut made = Made::default();
                made.read(&f.body);
                made
            }),
        };
        // `out.append(row)`: from here an item of `out` may be someone else's.
        if let Some(made) = &mut body.made {
            let mut given: Vec<String> = Vec::new();
            stmt_exprs(&f.body, &mut |e| {
                visit(e, &mut |x| {
                    let Expr::MethodCall {
                        target,
                        method,
                        args,
                        ..
                    } = x
                    else {
                        return;
                    };
                    if changes_target(method) && !args.iter().all(|a| is_made(a, true)) {
                        given.extend(root(target).map(str::to_string));
                    }
                });
            });
            made.not_deep.extend(given);
        }
        self.stmts(&f.body, &mut body);
        body.ok.then_some(body.changed)
    }

    fn stmts(&self, stmts: &[Stmt], b: &mut Body<'_>) {
        for s in stmts {
            if !b.ok {
                return;
            }
            let own =
                |b: &Body<'_>, n: &str| b.locals.contains(n) || b.params.iter().any(|p| p == n);
            match s {
                Stmt::Let { name, value, .. }
                | Stmt::Assign { name, value, .. }
                | Stmt::CompoundAssign { name, value, .. } => {
                    if !own(b, name) {
                        b.ok = false;
                    }
                    self.expr(value, b);
                }
                Stmt::IndexAssign {
                    target,
                    index,
                    value,
                    ..
                } => {
                    b.change(target);
                    self.expr(target, b);
                    self.expr(index, b);
                    self.expr(value, b);
                }
                Stmt::FieldAssign { target, value, .. } => {
                    b.change(target);
                    self.expr(target, b);
                    self.expr(value, b);
                }
                Stmt::If {
                    cond,
                    then_body,
                    else_body,
                    ..
                } => {
                    self.expr(cond, b);
                    self.stmts(then_body, b);
                    self.stmts(else_body, b);
                }
                Stmt::While { cond, body, .. } => {
                    self.expr(cond, b);
                    self.stmts(body, b);
                }
                Stmt::For { iter, body, .. } => {
                    self.expr(iter, b);
                    self.stmts(body, b);
                }
                Stmt::Try { body, handler, .. } => {
                    self.stmts(body, b);
                    self.stmts(handler, b);
                }
                Stmt::Return { value, .. } => {
                    if let Some(v) = value {
                        self.expr(v, b);
                    }
                }
                Stmt::Expr { expr, .. } | Stmt::Raise { value: expr, .. } => self.expr(expr, b),
                Stmt::Break { .. } | Stmt::Continue { .. } => {}
            }
        }
    }

    /// Reads `e`, noting in `b` what it changes.
    fn expr(&self, e: &Expr, b: &mut Body<'_>) {
        if !b.ok {
            return;
        }
        match e {
            Expr::Secret { .. } | Expr::Print { .. } => b.ok = false,
            Expr::Call { name, args, .. } => {
                if !self.call_safe(name, args) {
                    b.ok = false;
                    return;
                }
                if let Some(changed) = self.changes.get(name.as_str()) {
                    for &i in changed {
                        if let Some(a) = args.get(i) {
                            b.change(a);
                        }
                    }
                }
                for a in args {
                    self.expr(a, b);
                }
            }
            Expr::MethodCall {
                target,
                method,
                args,
                ..
            } => {
                if changes_target(method) {
                    b.change(target);
                }
                self.expr(target, b);
                for a in args {
                    self.expr(a, b);
                }
            }
            _ => for_children(e, &mut |x| self.expr(x, b)),
        }
    }

    /// Whether working out `e` changes nothing that outlives it.
    fn expr_safe(&self, e: &Expr) -> bool {
        let params: Vec<String> = Vec::new();
        let mut b = Body {
            params: &params,
            locals: HashSet::new(),
            changed: BTreeSet::new(),
            ok: true,
            made: self.one_object.then(Made::default),
        };
        self.expr(e, &mut b);
        b.ok
    }

    fn call_safe(&self, name: &str, args: &[Expr]) -> bool {
        if name == PAR_MAP || name == PAR_PRE || name == PAR_OK || name == PAR_FORK || name == PAR_FORK_TRY || name == PAR_INTS || aot_made(name) {
            return true;
        }
        if self.fns.contains_key(name) {
            // `open(path)` reads; the same helper can write when its mode says so.
            if name == "__py_open" {
                return matches!(args.get(1), Some(Expr::StrLit(m, _)) if m == "r" || m == "rt");
            }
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

    /// Whether running `body` may reach outside the program other than by printing: a
    /// file written, a tool called, the system asked.
    fn touches_outside(&self, body: &[Stmt]) -> bool {
        let mut found = false;
        stmt_exprs(body, &mut |e| {
            visit(e, &mut |x| {
                if let Expr::Call { name, args, .. } = x {
                    let output = matches!(
                        name.as_str(),
                        "print" | "log" | crate::pyrt::OUT_FN | crate::pyrt::ERR_FN
                    ) || name.starts_with("__show");
                    found |= !output && !self.call_safe(name, args);
                }
            });
        });
        found
    }

    /// Whether `e` calls a function of the program: work worth a thread.
    fn calls_program(&self, e: &Expr) -> bool {
        let mut found = false;
        visit(e, &mut |x| {
            if let Expr::Call { name, .. } = x {
                found |= self.fns.contains_key(name.as_str()) || name == PAR_MAP || aot_made(name);
            }
        });
        found
    }

    /// What the functions `e` calls may reach.
    fn reach(&self, e: &Expr) -> CapabilityMask {
        let mut caps = CapabilityMask::PURE;
        visit(e, &mut |x| {
            if let Expr::Call { name, .. } = x {
                if let Some(f) = self.fns.get(name.as_str()) {
                    caps |= f.capabilities;
                }
            }
        });
        caps
    }
}

/// Names a body makes its own: `let x`, `for x in ..`, an `except` name.
fn assigned<'a>(body: &'a [Stmt], out: &mut HashSet<&'a str>) {
    for s in body {
        match s {
            // `x = ..` without a `let x` before it gives the script's `x` a value (a Python
            // `global x` is written so): only a `let` makes a name of the function's own.
            Stmt::Let { name, .. } => {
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

#[cfg(test)]
thread_local! {
    /// What the last `parallelize` on this thread made: comprehensions and loops taken.
    pub(crate) static TAKEN: std::cell::Cell<(usize, usize)> = const { std::cell::Cell::new((0, 0)) };
}

/// Rewrites every comprehension and loop that can run on every core, and adds the functions
/// for them.
pub(crate) fn parallelize(program: &mut Program) {
    #[cfg(test)]
    TAKEN.with(|t| t.set((0, 0)));
    if crate::why::on() || std::env::var_os("AHSARE_THREADS").is_some_and(|v| v == "1") {
        return;
    }
    let made = {
        let effects = Effects::new(program);
        let mut made: Vec<FnDecl> = Vec::new();
        let mut plan: Vec<(usize, Vec<Stmt>)> = Vec::new();
        let mut count = 0usize;
        // The bodies are rewritten on copies, then put back: the analysis borrows the
        // program while it runs.
        let recursive = effects.recursive();
        for (k, f) in program.functions.iter().enumerate() {
            // Inside a function that calls itself, each level would run its elements through
            // a generated function: the count of nested expressions that bounds recursion
            // would grow differently from one core's, so these stay as written.
            if recursive.contains(f.name.as_str()) {
                continue;
            }
            let mut body = f.body.clone();
            if rewrite_stmts(&mut body, &effects, &mut made, &mut count) {
                plan.push((k, body));
            }
        }
        // Two calls in one statement of a function that calls itself (`f(a) + f(b)`,
        // `merge(sort(l), sort(r))`): worked out on two threads (docs/DESIGN_V172.md).
        for (k, f) in program.functions.iter().enumerate() {
            // A function of plain numbers is compiled to machine code as it runs, which the
            // statements `fork_stmts` writes would keep from it: as written.
            if !recursive.contains(f.name.as_str()) || numbers_only(&f.body) {
                continue;
            }
            let mut body = f.body.clone();
            if fork_stmts(&mut body, &effects, &mut made, &mut count) {
                plan.push((k, body));
            }
        }
        let mut top = program.top_stmts.clone();
        let top_changed = rewrite_stmts(&mut top, &effects, &mut made, &mut count);
        // Script names declared with a value (`let ps = [..]` at the top of a file).
        let mut inits = Vec::new();
        for (k, g) in program.globals.iter().enumerate() {
            let mut init = g.init.clone();
            let mut changed = false;
            let mut lazy = std::collections::HashSet::new();
            crate::desugar::walk_expr(&mut init, &mut |e| lazy_comps(e, &mut lazy));
            crate::desugar::walk_expr(&mut init, &mut |e| {
                if lazy.contains(&std::ptr::from_mut(e).addr()) {
                    return;
                }
                if let Some(new) = rewrite_comp(e, &effects, &mut made, &mut count) {
                    *e = new;
                    changed = true;
                }
            });
            if changed {
                inits.push((k, init));
            }
        }
        (made, plan, top_changed.then_some(top), inits)
    };
    let (made, plan, top, inits) = made;
    for (k, init) in inits {
        program.globals[k].init = init;
    }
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

/// In a function that calls itself: a `return` whose value is two calls of the program's
/// own functions that change nothing (`return f(a) + f(b)`, `return merge(sort(l),
/// sort(r))`) gets them from one `__par_fork` just before it (see [`PAR_FORK`]).
fn fork_stmts(
    body: &mut [Stmt],
    effects: &Effects<'_>,
    made: &mut Vec<FnDecl>,
    count: &mut usize,
) -> bool {
    let mut changed = false;
    let mut k = 0;
    while k < body.len() {
        match &mut body[k] {
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                changed |= fork_stmts(then_body, effects, made, count);
                changed |= fork_stmts(else_body, effects, made, count);
            }
            Stmt::While { body: inner, .. } | Stmt::For { body: inner, .. } => {
                changed |= fork_stmts(inner, effects, made, count);
            }
            Stmt::Try {
                body: inner,
                handler,
                ..
            } => {
                changed |= fork_stmts(inner, effects, made, count);
                changed |= fork_stmts(handler, effects, made, count);
            }
            _ => {}
        }
        let original = body[k].clone();
        let value = match &mut body[k] {
            Stmt::Return { value: Some(v), .. } => v,
            _ => {
                k += 1;
                continue;
            }
        };
        let Some((a, b)) = fork_pair(value, effects) else {
            k += 1;
            continue;
        };
        let line = expr_line(&a);
        *count += 1;
        let n = *count;
        let name = format!("__par_fork_{n}");
        let pick = format!("__par_fk_{n}");
        let mut free = BTreeSet::new();
        free_names(&a, &BTreeSet::new(), &mut free);
        free_names(&b, &BTreeSet::new(), &mut free);
        let captured: Vec<String> = free.into_iter().collect();
        let which = Expr::Cond {
            cond: Box::new(Expr::Binary {
                op: crate::ast::BinOp::Eq,
                left: Box::new(Expr::Var(FORK_SIDE.to_string(), line)),
                right: Box::new(Expr::IntLit(0, line)),
                line,
            }),
            then_expr: Box::new(a.clone()),
            else_expr: Box::new(b.clone()),
            line,
        };
        made.push(element_function(
            name.clone(),
            &[FORK_SIDE.to_string()],
            &captured,
            &which,
            effects.reach(&which),
            line,
        ));
        let side = |i: i64| Expr::Index {
            target: Box::new(Expr::Var(pick.clone(), line)),
            index: Box::new(Expr::IntLit(i, line)),
            line,
        };
        // `[worked, first, second]`: when a call fails the statement runs as written, so
        // the error is the one it gives.
        let (worked, first, second) = (side(0), side(1), side(2));
        crate::desugar::walk_expr(value, &mut |x| {
            if *x == a {
                *x = first.clone();
            } else if *x == b {
                *x = second.clone();
            }
        });
        let fork = Stmt::Let {
            name: pick,
            ty: None,
            value: Expr::Call {
                name: PAR_FORK.to_string(),
                args: vec![
                    Expr::StrLit(name.clone(), line),
                    Expr::ListLit(captured.iter().map(|c| Expr::Var(c.clone(), line)).collect(), line),
                ],
                line,
            },
            line,
        };
        if std::env::var_os("AHSARE_PAR_DEBUG").is_some() {
            eprintln!("par: two calls on line {line} worked out side by side");
        }
        // Only near the top of the recursion, where a thread is idle: deeper down the
        // statement runs as written (`__par_fork_try`).
        let forked = std::mem::replace(&mut body[k], original.clone());
        body[k] = Stmt::If {
            // The place it asks for: built programs keep which places proved short there.
            cond: Expr::Call {
                name: PAR_FORK_TRY.to_string(),
                args: vec![Expr::StrLit(name.clone(), line)],
                line,
            },
            then_body: vec![
                fork,
                Stmt::If {
                    cond: worked,
                    then_body: vec![forked],
                    else_body: vec![original.clone()],
                    line,
                },
            ],
            else_body: vec![original],
            line,
        };
        k += 1;
        changed = true;
    }
    changed
}

/// Whether a body works on plain numbers only: no list, map, text, record or method.
fn numbers_only(body: &[Stmt]) -> bool {
    let mut plain = true;
    stmt_exprs(body, &mut |e| {
        visit(e, &mut |x| {
            if matches!(
                x,
                Expr::ListLit(..)
                    | Expr::ListComp { .. }
                    | Expr::MapLit(..)
                    | Expr::Index { .. }
                    | Expr::FieldAccess { .. }
                    | Expr::MethodCall { .. }
                    | Expr::StrLit(..)
                    | Expr::StrInterp(..)
            ) {
                plain = false;
            }
        })
    });
    plain && !has_place_change(body)
}

/// The name a function made by [`fork_stmts`] is given: which of the two calls to make.
const FORK_SIDE: &str = "__par_side";

/// The two calls of `value` that [`fork_stmts`] makes side by side: two calls of the
/// program's own functions that change nothing among the operands of `a + b + ..`, or among
/// the arguments of a call, the rest changing nothing either. Made before the rest, they
/// come out the same; when one fails the statement runs as written, so its error is too.
fn fork_pair(value: &Expr, effects: &Effects<'_>) -> Option<(Expr, Expr)> {
    let own = |e: &Expr| {
        matches!(e, Expr::Call { name, .. }
            if effects.fns.contains_key(name.as_str()) && !name.starts_with("__"))
            && effects.expr_safe(e)
    };
    // A plain name or value, or a list of them: made after the calls instead of between
    // them, it can neither fail nor change.
    fn simple(e: &Expr) -> bool {
        match e {
            Expr::Var(..) | Expr::IntLit(..) | Expr::FloatLit(..) | Expr::StrLit(..) | Expr::BoolLit(..) => true,
            Expr::ListLit(items, _) => items.iter().all(simple),
            _ => false,
        }
    }
    // The operands of `a + b + c` (no `and`/`or`), left to right.
    fn operands<'e>(e: &'e Expr, out: &mut Vec<&'e Expr>) {
        match e {
            Expr::Binary {
                op, left, right, ..
            } if !matches!(op, crate::ast::BinOp::And | crate::ast::BinOp::Or) => {
                operands(left, out);
                operands(right, out);
            }
            _ => out.push(e),
        }
    }
    match value {
        Expr::Binary { .. } => {
            let mut parts = Vec::new();
            operands(value, &mut parts);
            let calls: Vec<&Expr> = parts.iter().copied().filter(|p| own(p)).collect();
            match calls.as_slice() {
                [a, b] if a != b && parts.iter().all(|p| own(p) || simple(p) || effects.expr_safe(p)) => {
                    Some(((*a).clone(), (*b).clone()))
                }
                _ => None,
            }
        }
        Expr::Call { args, .. } => {
            let calls: Vec<&Expr> = args.iter().filter(|a| own(a)).collect();
            let rest_plain = args.iter().all(|a| own(a) || simple(a) || effects.expr_safe(a));
            match calls.as_slice() {
                [a, b] if rest_plain && a != b => Some(((*a).clone(), (*b).clone())),
                _ => None,
            }
        }
        _ => None,
    }
}

fn rewrite_stmts(
    body: &mut Vec<Stmt>,
    effects: &Effects<'_>,
    made: &mut Vec<FnDecl>,
    count: &mut usize,
) -> bool {
    let mut changed = rewrite_loops(body, effects, made, count);
    let mut lazy = std::collections::HashSet::new();
    crate::desugar::walk_stmts(body, &mut |e| lazy_comps(e, &mut lazy));
    crate::desugar::walk_stmts(body, &mut |e| {
        if lazy.contains(&std::ptr::from_mut(e).addr()) {
            return;
        }
        if let Some(new) = rewrite_comp(e, effects, made, count) {
            *e = new;
            changed = true;
        }
    });
    changed
}

/// The places of the generators that `all(..)` and `any(..)` walk one element at a time
/// (`parser::ALL_GEN`): they stop at the first element that settles the answer, so none
/// is worked out ahead in parallel (docs/DESIGN_V196.md).
fn lazy_comps(e: &mut Expr, lazy: &mut std::collections::HashSet<usize>) {
    if let Expr::Call { name, args, .. } = e {
        if matches!(name.as_str(), crate::parser::ALL_GEN | crate::parser::ANY_GEN) {
            if let [comp @ Expr::ListComp { .. }] = args.as_mut_slice() {
                lazy.insert(std::ptr::from_mut(comp).addr());
            }
        }
    }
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
    if !effects.expr_safe(item) || !cond.as_ref().is_none_or(|c| effects.expr_safe(c)) {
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
    #[cfg(test)]
    TAKEN.with(|t| t.set((t.get().0 + 1, t.get().1)));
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
    let mut caps = effects.reach(item);
    if let Some(c) = cond {
        caps |= effects.reach(c);
    }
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
            capabilities: caps,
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
                captured
                    .iter()
                    .map(|n| Expr::Var(n.clone(), line))
                    .collect(),
                line,
            ),
        ],
        line,
    })
}

/// A function of the element (`__par_e`, bound to the loop's names) and the captured names
/// that returns `value`.
fn element_function(
    name: String,
    vars: &[String],
    captured: &[String],
    value: &Expr,
    caps: CapabilityMask,
    line: usize,
) -> FnDecl {
    let element = "__par_e";
    let mut params = vec![ParamDecl {
        name: element.to_string(),
        ty: None,
    }];
    params.extend(captured.iter().map(|n| ParamDecl {
        name: n.clone(),
        ty: None,
    }));
    let mut body: Vec<Stmt> = if vars.len() == 1 {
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
    body.push(Stmt::Return {
        value: Some(value.clone()),
        line,
    });
    FnDecl {
        name,
        params,
        return_type: None,
        capabilities: caps,
        body,
        line,
    }
}

/// Whether a body leaves its loop early: `break` or `return` anywhere in it.
fn leaves_early(body: &[Stmt]) -> bool {
    body.iter().any(|s| match s {
        Stmt::Break { .. } | Stmt::Return { .. } => true,
        Stmt::If {
            then_body,
            else_body,
            ..
        } => leaves_early(then_body) || leaves_early(else_body),
        Stmt::Try { body, handler, .. } => leaves_early(body) || leaves_early(handler),
        // A `break` inside an inner loop ends that loop; a `return` ends the function.
        Stmt::While { body, .. } | Stmt::For { body, .. } => has_return(body),
        _ => false,
    })
}

fn has_return(body: &[Stmt]) -> bool {
    body.iter().any(|s| match s {
        Stmt::Return { .. } => true,
        Stmt::If {
            then_body,
            else_body,
            ..
        } => has_return(then_body) || has_return(else_body),
        Stmt::Try { body, handler, .. } => has_return(body) || has_return(handler),
        Stmt::While { body, .. } | Stmt::For { body, .. } => has_return(body),
        _ => false,
    })
}

/// The names a body gives a value or changes in place, with what the calls in it change.
fn touched(body: &[Stmt], effects: &Effects<'_>, out: &mut HashSet<String>) {
    let note = |e: &Expr, out: &mut HashSet<String>| {
        visit(e, &mut |x| match x {
            Expr::MethodCall { target, method, .. } if changes_target(method) => {
                if let Some(r) = root(target) {
                    out.insert(r.to_string());
                }
            }
            Expr::Call { name, args, .. } => {
                if let Some(changed) = effects.changes.get(name.as_str()) {
                    for &i in changed {
                        if let Some(r) = args.get(i).and_then(root) {
                            out.insert(r.to_string());
                        }
                    }
                }
            }
            _ => {}
        });
    };
    for s in body {
        match s {
            Stmt::Let { name, value, .. }
            | Stmt::Assign { name, value, .. }
            | Stmt::CompoundAssign { name, value, .. } => {
                out.insert(name.clone());
                note(value, out);
            }
            Stmt::IndexAssign {
                target,
                index,
                value,
                ..
            } => {
                if let Some(r) = root(target) {
                    out.insert(r.to_string());
                }
                note(index, out);
                note(value, out);
            }
            Stmt::FieldAssign { target, value, .. } => {
                if let Some(r) = root(target) {
                    out.insert(r.to_string());
                }
                note(value, out);
            }
            Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                note(cond, out);
                touched(then_body, effects, out);
                touched(else_body, effects, out);
            }
            Stmt::While { cond, body, .. } => {
                note(cond, out);
                touched(body, effects, out);
            }
            Stmt::For {
                var, iter, body, ..
            } => {
                out.insert(var.clone());
                note(iter, out);
                touched(body, effects, out);
            }
            Stmt::Try {
                body,
                handler,
                err_name,
                ..
            } => {
                if let Some(n) = err_name {
                    out.insert(n.clone());
                }
                touched(body, effects, out);
                touched(handler, effects, out);
            }
            Stmt::Return { value: Some(v), .. } => note(v, out),
            Stmt::Expr { expr, .. } | Stmt::Raise { value: expr, .. } => note(expr, out),
            _ => {}
        }
    }
}

/// The calls a statement makes on every pass, outside branches and short cuts.
/// The largest expression made on every pass around the call `calls[at]` that changes
/// nothing either and reads what the call may (`steady`): `g(r[0]) + g(r[1])`, `f(x) % 10`,
/// `str(f(x))`. All of it is worked out ahead, so a second call in it is too
/// (docs/DESIGN_V169.md). `calls` lists what [`always_called`] found, inner before outer.
fn grown<'e>(calls: &[&'e Expr], at: usize, steady: &dyn Fn(&Expr) -> bool) -> &'e Expr {
    let call = calls[at];
    let holds = |outer: &Expr| {
        let mut found = false;
        visit(outer, &mut |x| found |= std::ptr::eq(x, call));
        found
    };
    let plain = |e: &Expr| {
        let mut ok = true;
        visit(e, &mut |x| {
            if matches!(x, Expr::ListComp { .. }) {
                ok = false;
            }
            if let Expr::Call { name, .. } = x {
                if name.starts_with("__") {
                    ok = false;
                }
            }
        });
        ok
    };
    let mut best = call;
    for &outer in &calls[at + 1..] {
        if matches!(outer, Expr::Call { .. } | Expr::Binary { .. } | Expr::Unary { .. })
            && holds(outer)
            && plain(outer)
            && steady(outer)
        {
            best = outer;
        }
    }
    best
}

fn always_called<'e>(s: &'e Stmt, out: &mut Vec<&'e Expr>) {
    fn expr<'e>(e: &'e Expr, out: &mut Vec<&'e Expr>) {
        match e {
            Expr::Call { args, .. } => {
                args.iter().for_each(|a| expr(a, out));
                out.push(e);
            }
            // Only the first side of `and` / `or` and the condition of `a if c else b` are
            // worked out every time.
            Expr::Binary {
                op, left, right, ..
            } => {
                expr(left, out);
                if !matches!(op, crate::ast::BinOp::And | crate::ast::BinOp::Or) {
                    expr(right, out);
                    // Worked out every time too: a call inside may grow to it
                    // (docs/DESIGN_V169.md).
                    out.push(e);
                }
            }
            Expr::Unary { expr: inner, .. } => {
                expr(inner, out);
                out.push(e);
            }
            Expr::Cond { cond, .. } => expr(cond, out),
            Expr::ListComp { iter, .. } => expr(iter, out),
            _ => for_children(e, &mut |x| expr(x, out)),
        }
    }
    match s {
        Stmt::Let { value, .. }
        | Stmt::Assign { value, .. }
        | Stmt::CompoundAssign { value, .. }
        | Stmt::Expr { expr: value, .. } => expr(value, out),
        Stmt::IndexAssign { index, value, .. } => {
            expr(value, out);
            expr(index, out);
        }
        Stmt::FieldAssign { value, .. } => expr(value, out),
        Stmt::If { cond, .. } | Stmt::While { cond, .. } => expr(cond, out),
        Stmt::For { iter, .. } => expr(iter, out),
        // The block of a `try` starts every time.
        Stmt::Try { body, .. } => {
            for s in body {
                always_called(s, out);
                if skips_rest(s) {
                    break;
                }
            }
        }
        _ => {}
    }
}

/// Whether a statement can end the pass early (`continue`): the statements after it are
/// not reached every time, so their calls are not worked out ahead.
fn skips_rest(s: &Stmt) -> bool {
    match s {
        Stmt::Continue { .. } | Stmt::Raise { .. } => true,
        Stmt::If {
            then_body,
            else_body,
            ..
        } => then_body.iter().chain(else_body).any(skips_rest),
        Stmt::Try { body, handler, .. } => body.iter().chain(handler).any(skips_rest),
        _ => false,
    }
}

/// `for x in xs:` whose body calls a function that changes nothing with arguments made of
/// `x` and names the loop leaves alone: those calls are worked out before the loop, on every
/// core, and the body reads them by position (docs/DESIGN_V38.md).
fn rewrite_loops(
    body: &mut Vec<Stmt>,
    effects: &Effects<'_>,
    made: &mut Vec<FnDecl>,
    count: &mut usize,
) -> bool {
    let mut changed = false;
    let mut k = 0;
    while k < body.len() {
        // Inner blocks first.
        match &mut body[k] {
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                changed |= rewrite_loops(then_body, effects, made, count);
                changed |= rewrite_loops(else_body, effects, made, count);
            }
            Stmt::While { body: inner, .. } | Stmt::For { body: inner, .. } => {
                changed |= rewrite_loops(inner, effects, made, count);
            }
            Stmt::Try {
                body: inner,
                handler,
                ..
            } => {
                changed |= rewrite_loops(inner, effects, made, count);
                changed |= rewrite_loops(handler, effects, made, count);
            }
            _ => {}
        }
        // A counted `while` whose loop would be taken as a `for`: run as that loop, with
        // the original kept for counts that are not whole numbers (docs/DESIGN_V176.md).
        // The `for` is worked out ahead here; the `while` kept for other counts is not
        // looked at again.
        if let Some(mut stmts) = while_as_for(&body[k], effects, count) {
            if let Some(Stmt::If { then_body, .. }) = stmts.last_mut() {
                rewrite_loops(then_body, effects, made, count);
            }
            let len = stmts.len();
            body.splice(k..=k, stmts);
            k += len;
            changed = true;
            continue;
        }
        let Stmt::For {
            var,
            iter,
            body: inner,
            line,
        } = &body[k]
        else {
            k += 1;
            continue;
        };
        let line = *line;
        // A loop that makes only a few passes (`for y in range(2)`, often inside a long loop)
        // gains nothing from work ahead and would pay for asking on every pass of the outer
        // one.
        if few_passes(iter) {
            k += 1;
            continue;
        }
        let Some(LoopFit {
            elem,
            call,
            sites,
            captured,
            guard,
            in_place,
            values,
            derived,
            over,
            place,
            index,
        }) = loop_fit(var, iter, inner, effects, true, true)
            .map(|fit| with_own(fit, iter, inner, &own_lists(&body[..k]), effects))
        else {
            k += 1;
            continue;
        };
        // A loop over a list held in a name whose body changes values in place, or over the
        // second of each pair (`for k, v in d.items()`): each value worked out ahead comes
        // with its element, and is taken only while the loop's element is that same one
        // (docs/DESIGN_V129.md). A map walked by its keys is left to built programs.
        let mode = match values {
            Some(ValuesFrom::PairSecond) => 2,
            Some(ValuesFrom::Pair) => 3,
            // A map walked by its keys (Ahsare's `for k, v in m`): the values in the map's
            // order (docs/DESIGN_V143.md).
            Some(ValuesFrom::Map) => 4,
            // The places of a sequence whose call reads the place too: each element with
            // its place (docs/DESIGN_V166.md).
            None if index.is_some() => 5,
            // The places of a sequence: its values, checked, whatever the body does.
            None if over.is_some() => 1,
            None if in_place && !fresh_list(iter) => 1,
            None => 0,
        };
        let check = mode != 0;
        // Values that are pairs' seconds, or pairs, are plain only after the check
        // `__par_pre` makes.
        let in_place = in_place || mode >= 2;
        *count += 1;
        let n = *count;
        let item_name = format!("__par_item_{n}");
        if std::env::var_os("AHSARE_PAR_DEBUG").is_some() {
            eprintln!("par: loop on line {line} works out {item_name} ahead");
        }
        #[cfg(test)]
        TAKEN.with(|t| t.set((t.get().0, t.get().1 + 1)));
        let made_call = with_index(
            &match &place {
                Some(p) => p.call.clone(),
                None => with_derived(&call, &derived),
            },
            &index,
        );
        // With the place, the element is `[place, element]` (docs/DESIGN_V166.md).
        let elem_vars = match &index {
            Some(_) => vec![PAR_POS.to_string(), elem.clone()],
            None => vec![elem.clone()],
        };
        made.push(element_function(
            item_name.clone(),
            &elem_vars,
            &captured,
            &made_call,
            effects.reach(&call),
            line,
        ));
        // A call under an `if` whose condition is as steady: the condition is worked out
        // ahead too, and the call only where it holds (docs/DESIGN_V117.md).
        let cond_name = match &guard {
            Some(g) => {
                let name = format!("__par_cond_{n}");
                made.push(element_function(
                    name.clone(),
                    &elem_vars,
                    &captured,
                    &with_index(
                        &place
                            .as_ref()
                            .and_then(|p| p.guard.clone())
                            .unwrap_or_else(|| with_derived(g, &derived)),
                        &index,
                    ),
                    effects.reach(g),
                    line,
                ));
                name
            }
            None => String::new(),
        };
        let (it, pre, at, base, on, vals, elems) = (
            format!("__par_it_{n}"),
            format!("__par_pre_{n}"),
            format!("__par_k_{n}"),
            format!("__par_b_{n}"),
            format!("__par_on_{n}"),
            format!("__par_v_{n}"),
            format!("__par_e_{n}"),
        );
        let v = |s: &str| Expr::Var(s.to_string(), line);
        let let_ = |name: &str, value: Expr| Stmt::Let {
            name: name.to_string(),
            ty: None,
            value,
            line,
        };
        let bin = |op: crate::ast::BinOp, left: Expr, right: Expr| Expr::Binary {
            op,
            left: Box::new(left),
            right: Box::new(right),
            line,
        };
        let iter = iter.clone();
        let var = var.clone();
        let mut new_body = inner.clone();
        // Position in the part worked out ahead.
        let at_part = bin(crate::ast::BinOp::Sub, v(&at), v(&base));
        // Checked, the part is `[values, elements]`, held apart after each refill.
        let values = if check { v(&vals) } else { v(&pre) };
        let part_len = Expr::Call {
            name: "len".into(),
            args: vec![values.clone()],
            line,
        };
        // The value of the call on this pass: from the part while it reaches, else the call.
        let read = if check {
            Expr::Cond {
                // The length first: a loop that got no part makes no call to `__par_ok`.
                cond: Box::new(bin(
                    crate::ast::BinOp::And,
                    bin(crate::ast::BinOp::Lt, at_part.clone(), part_len.clone()),
                    Expr::Call {
                        name: PAR_OK.to_string(),
                        // The element where the call reads it: `xs[i]` over the places
                        // of `xs` (docs/DESIGN_V156.md).
                        args: vec![
                            v(&elems),
                            at_part.clone(),
                            place.as_ref().map_or_else(|| v(&elem), |p| p.read.clone()),
                        ],
                        line,
                    },
                )),
                then_expr: Box::new(Expr::Index {
                    target: Box::new(values.clone()),
                    index: Box::new(at_part.clone()),
                    line,
                }),
                else_expr: Box::new(call.clone()),
                line,
            }
        } else {
            Expr::Cond {
                cond: Box::new(bin(
                    crate::ast::BinOp::Lt,
                    at_part.clone(),
                    part_len.clone(),
                )),
                then_expr: Box::new(Expr::Index {
                    target: Box::new(v(&pre)),
                    index: Box::new(at_part.clone()),
                    line,
                }),
                else_expr: Box::new(call.clone()),
                line,
            }
        };
        replace_call(&mut new_body, &sites, &read);
        // The position goes up at the start of every pass, so `continue` cannot skip it.
        // When the pass is past the part worked out ahead, the next part is worked out
        // from here: parts grow with the position, so a loop that ends early has done at
        // most about twice the calls it needed.
        let mut with_count = vec![
            Stmt::CompoundAssign {
                name: at.clone(),
                op: crate::ast::CompoundOp::AddAssign,
                value: Expr::IntLit(1, line),
                line,
            },
            // A part that comes back empty (threads would not pay, or the elements or
            // captured values are not plain) ends the asking for the rest of the loop: else
            // every pass would ask again, and a long loop would make a long list of
            // elements on every pass only to hear no.
            Stmt::If {
                cond: bin(
                    crate::ast::BinOp::And,
                    v(&on),
                    bin(crate::ast::BinOp::Ge, at_part, part_len.clone()),
                ),
                then_body: vec![
                    Stmt::Assign {
                        name: base.clone(),
                        value: v(&at),
                        line,
                    },
                    Stmt::Assign {
                        name: pre.clone(),
                        value: Expr::Call {
                            name: PAR_PRE.to_string(),
                            args: vec![
                                // Python's `enumerate`: the sequence whose places the loop
                                // walks, from the pass's place.
                                over.as_deref().map_or_else(|| v(&it), v),
                                Expr::StrLit(item_name, line),
                                Expr::StrLit(cond_name, line),
                                Expr::ListLit(captured.iter().map(|c| v(c)).collect(), line),
                                // Plain values only: the body changes values in place.
                                // `zip`'s own lists lead the captured values and need
                                // not be plain (docs/DESIGN_V151.md).
                                match captured.iter().take_while(|c| c.starts_with("__zip_")).count() {
                                    n if in_place && n > 0 => Expr::IntLit(n as i64, line),
                                    _ => Expr::BoolLit(in_place, line),
                                },
                                v(&at),
                                Expr::IntLit(mode, line),
                            ],
                            line,
                        },
                        line,
                    },
                ]
                .into_iter()
                .chain(check.then(|| {
                    let half = |i: i64| Expr::Index {
                        target: Box::new(v(&pre)),
                        index: Box::new(Expr::IntLit(i, line)),
                        line,
                    };
                    [
                        Stmt::Assign { name: vals.clone(), value: half(0), line },
                        Stmt::Assign { name: elems.clone(), value: half(1), line },
                    ]
                }).into_iter().flatten())
                .chain(std::iter::once(Stmt::Assign {
                    name: on.clone(),
                    value: bin(crate::ast::BinOp::Gt, part_len, Expr::IntLit(0, line)),
                    line,
                }))
                .collect(),
                else_body: Vec::new(),
                line,
            },
        ];
        with_count.extend(new_body);
        let stmts = vec![
            let_(&it, iter),
            let_(&pre, Expr::ListLit(Vec::new(), line)),
            let_(&vals, Expr::ListLit(Vec::new(), line)),
            let_(&elems, Expr::ListLit(Vec::new(), line)),
            let_(&base, Expr::IntLit(0, line)),
            let_(&at, Expr::IntLit(-1, line)),
            let_(&on, Expr::BoolLit(true, line)),
            Stmt::For {
                var,
                iter: v(&it),
                body: with_count,
                line,
            },
        ];
        let len = stmts.len();
        body.splice(k..=k, stmts);
        k += len;
        changed = true;
    }
    changed
}

/// Whether `iter` is written out with fewer elements than `__par_pre` works out at once.
fn few_passes(iter: &Expr) -> bool {
    const FEW: i64 = 8;
    let lit = |e: &Expr| match e {
        Expr::IntLit(n, _) => Some(*n),
        _ => None,
    };
    match iter {
        Expr::Range { start, end, .. } => {
            matches!((lit(start), lit(end)), (Some(a), Some(b)) if b.saturating_sub(a) < FEW)
        }
        Expr::Call { name, args, .. } if name == "range" || name == "__py_range" => {
            match args.as_slice() {
                [n] => lit(n).is_some_and(|n| n < FEW),
                [a, b] => matches!((lit(a), lit(b)), (Some(a), Some(b)) if b.saturating_sub(a) < FEW),
                _ => false,
            }
        }
        Expr::ListLit(items, _) => (items.len() as i64) < FEW,
        _ => false,
    }
}

/// `i = ..; while i < n: ..; i += 1`, `n` a whole number nothing in the loop changes: the
/// loop counts through `i..n`, so it is
///
/// ```text
/// __while_s_N = i
/// __while_n_N = n            (n + 1 for `i <= n`)
/// if __par_ints(__while_s_N, __while_n_N):
///     for __while_k_N in __while_s_N..__while_n_N:
///         i = __while_k_N
///         ..
///     if i < __while_n_N:
///         i = __while_n_N
/// else:
///     while i < n: ..; i += 1
/// ```
///
/// made only when [`loop_fit`] takes that `for`. `i` ends where the `while` leaves it: at
/// `n` after a pass, unchanged without one, at the failing pass's count after an error. The
/// body may not leave the loop, skip the count with `continue`, set `i` or the names of `n`
/// other than by the count, or call one of the program's functions that changes anything;
/// `n` must read only names and plain values, or `len` of a name.
fn while_as_for(st: &Stmt, effects: &Effects<'_>, count: &mut usize) -> Option<Vec<Stmt>> {
    use crate::ast::{BinOp, CompoundOp};
    let Stmt::While { cond, body, line } = st else {
        return None;
    };
    let line = *line;
    let Expr::Binary { op, left, right, .. } = cond else {
        return None;
    };
    let (Expr::Var(i, _), end) = (&**left, &**right) else {
        return None;
    };
    let inclusive = match op {
        BinOp::Lt => false,
        BinOp::Le => true,
        _ => return None,
    };
    // The count, last.
    let (last, rest) = body.split_last()?;
    let counts = match last {
        Stmt::CompoundAssign {
            name,
            op: CompoundOp::AddAssign,
            value: Expr::IntLit(1, _),
            ..
        } => name == i,
        Stmt::Assign {
            name,
            value:
                Expr::Binary {
                    op: BinOp::Add,
                    left,
                    right,
                    ..
                },
            ..
        } => name == i && matches!(&**left, Expr::Var(n, _) if n == i) && matches!(&**right, Expr::IntLit(1, _)),
        _ => false,
    };
    if !counts || rest.is_empty() {
        return None;
    }
    // The names `n` reads.
    let mut end_names = BTreeSet::new();
    let plain = match end {
        Expr::IntLit(..) => true,
        Expr::Var(n, _) => {
            end_names.insert(n.clone());
            true
        }
        Expr::Call { name, args, .. } if name == "len" => match args.as_slice() {
            [Expr::Var(n, _)] => {
                end_names.insert(n.clone());
                true
            }
            _ => false,
        },
        _ => false,
    };
    if !plain || end_names.contains(i) {
        return None;
    }
    // Nothing in the body leaves, skips the count, or changes `i` or `n`.
    fn stays(body: &[Stmt], inner_loop: bool) -> bool {
        body.iter().all(|s| match s {
            Stmt::Break { .. } | Stmt::Continue { .. } => inner_loop,
            Stmt::Return { .. } => false,
            Stmt::If {
                then_body,
                else_body,
                ..
            } => stays(then_body, inner_loop) && stays(else_body, inner_loop),
            Stmt::Try { body, handler, .. } => stays(body, inner_loop) && stays(handler, inner_loop),
            Stmt::While { body, .. } | Stmt::For { body, .. } => stays(body, true),
            _ => true,
        })
    }
    if !stays(rest, false) {
        return None;
    }
    let mut touched = HashSet::new();
    set_names(rest, &mut touched);
    if touched.contains(i) || end_names.iter().any(|n| touched.contains(n)) {
        return None;
    }
    let mut unsafe_call = false;
    stmt_exprs(rest, &mut |e| {
        visit(e, &mut |x| match x {
            Expr::Call { .. } if effects.calls_program(x) && !effects.expr_safe(x) => unsafe_call = true,
            // A method of a name `n` reads (`xs.append(..)`), or a call handed it whole.
            Expr::MethodCall { target, .. } => {
                if matches!(&**target, Expr::Var(n, _) if end_names.contains(n)) {
                    unsafe_call = true;
                }
            }
            Expr::Call { name, args, .. }
                if name != "len"
                    && args
                        .iter()
                        .any(|a| matches!(a, Expr::Var(n, _) if end_names.contains(n))) =>
            {
                unsafe_call = true;
            }
            _ => {}
        })
    });
    if unsafe_call {
        return None;
    }
    let n = *count + 1;
    let (start_name, end_name, var) = (
        format!("__while_s_{n}"),
        format!("__while_n_{n}"),
        format!("__while_k_{n}"),
    );
    let v = |s: &str| Expr::Var(s.to_string(), line);
    let iter = Expr::Range {
        start: Box::new(v(&start_name)),
        end: Box::new(v(&end_name)),
        line,
    };
    let mut inner = vec![Stmt::Assign {
        name: i.clone(),
        value: v(&var),
        line,
    }];
    inner.extend(rest.iter().cloned());
    loop_fit(&var, &iter, &inner, effects, true, true)?;
    // Taken: the loop on the next look works it out ahead under its own number.
    let end_value = if inclusive {
        Expr::Binary {
            op: BinOp::Add,
            left: Box::new(end.clone()),
            right: Box::new(Expr::IntLit(1, line)),
            line,
        }
    } else {
        end.clone()
    };
    *count = n;
    if std::env::var_os("AHSARE_PAR_DEBUG").is_some() {
        eprintln!("par: while on line {line} counts through a range");
    }
    let let_ = |name: &str, value: Expr| Stmt::Let {
        name: name.to_string(),
        ty: None,
        value,
        line,
    };
    Some(vec![
        let_(&start_name, Expr::Var(i.clone(), line)),
        let_(&end_name, end_value),
        Stmt::If {
            cond: Expr::Call {
                name: PAR_INTS.to_string(),
                args: vec![v(&start_name), v(&end_name)],
                line,
            },
            then_body: vec![
                // From 0, the loop walks the places of the sequence its call reads, as a `for`
                // over `range(len(xs))` does (docs/DESIGN_V197.md).
                Stmt::If {
                    cond: Expr::Binary {
                        op: BinOp::Eq,
                        left: Box::new(v(&start_name)),
                        right: Box::new(Expr::IntLit(0, line)),
                        line,
                    },
                    then_body: vec![Stmt::For {
                        var: var.clone(),
                        iter: Expr::Range {
                            start: Box::new(Expr::IntLit(0, line)),
                            end: Box::new(v(&end_name)),
                            line,
                        },
                        body: inner.clone(),
                        line,
                    }],
                    else_body: vec![Stmt::For {
                        var,
                        iter,
                        body: inner,
                        line,
                    }],
                    line,
                },
                Stmt::If {
                    cond: Expr::Binary {
                        op: BinOp::Lt,
                        left: Box::new(Expr::Var(i.clone(), line)),
                        right: Box::new(v(&end_name)),
                        line,
                    },
                    then_body: vec![Stmt::Assign {
                        name: i.clone(),
                        value: v(&end_name),
                        line,
                    }],
                    else_body: Vec::new(),
                    line,
                },
            ],
            else_body: vec![st.clone()],
            line,
        },
    ])
}

/// Every name the statements set, and every name whose list, map or record they change in
/// place (`xs[k] = ..`, `p.x = ..`).
fn set_names(body: &[Stmt], out: &mut HashSet<String>) {
    fn root(e: &Expr) -> Option<&String> {
        match e {
            Expr::Var(n, _) => Some(n),
            Expr::Index { target, .. } | Expr::FieldAccess { target, .. } => root(target),
            _ => None,
        }
    }
    for s in body {
        match s {
            Stmt::Let { name, .. } | Stmt::Assign { name, .. } | Stmt::CompoundAssign { name, .. } => {
                out.insert(name.clone());
            }
            Stmt::IndexAssign { target, .. } | Stmt::FieldAssign { target, .. } => {
                if let Some(n) = root(target) {
                    out.insert(n.clone());
                }
            }
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                set_names(then_body, out);
                set_names(else_body, out);
            }
            Stmt::While { body, .. } => set_names(body, out),
            Stmt::For { var, body, .. } => {
                out.insert(var.clone());
                set_names(body, out);
            }
            Stmt::Try {
                body,
                handler,
                err_name,
                ..
            } => {
                out.extend(err_name.iter().cloned());
                set_names(body, out);
                set_names(handler, out);
            }
            _ => {}
        }
    }
}

/// Every place in `body` where `call` is written, as `with`.
fn replace_call(body: &mut [Stmt], sites: &[Expr], with: &Expr) {
    crate::desugar::walk_stmts(body, &mut |e| {
        if sites.contains(e) {
            *e = with.clone();
        }
    });
}

/// Calls `f` on every expression the statements hold, inner blocks included.
fn stmt_exprs(body: &[Stmt], f: &mut dyn FnMut(&Expr)) {
    for s in body {
        match s {
            Stmt::Let { value, .. }
            | Stmt::Assign { value, .. }
            | Stmt::CompoundAssign { value, .. } => f(value),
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
            Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                f(cond);
                stmt_exprs(then_body, f);
                stmt_exprs(else_body, f);
            }
            Stmt::While { cond, body, .. } => {
                f(cond);
                stmt_exprs(body, f);
            }
            Stmt::For { iter, body, .. } => {
                f(iter);
                stmt_exprs(body, f);
            }
            Stmt::Try { body, handler, .. } => {
                stmt_exprs(body, f);
                stmt_exprs(handler, f);
            }
            Stmt::Return { value, .. } => {
                if let Some(v) = value {
                    f(v);
                }
            }
            Stmt::Expr { expr, .. } | Stmt::Raise { value: expr, .. } => f(expr),
            Stmt::Break { .. } | Stmt::Continue { .. } => {}
        }
    }
}

/// Whether the statements set an element or a field.
fn has_place_change(body: &[Stmt]) -> bool {
    body.iter().any(|s| match s {
        Stmt::IndexAssign { .. } | Stmt::FieldAssign { .. } => true,
        Stmt::If {
            then_body,
            else_body,
            ..
        } => has_place_change(then_body) || has_place_change(else_body),
        Stmt::While { body, .. } | Stmt::For { body, .. } => has_place_change(body),
        Stmt::Try { body, handler, .. } => has_place_change(body) || has_place_change(handler),
        _ => false,
    })
}

/// [`has_place_change`], but for a place set straight in a list `mine` names.
fn has_place_change_but(body: &[Stmt], mine: &dyn Fn(&Expr) -> bool) -> bool {
    body.iter().any(|s| match s {
        Stmt::IndexAssign { target, .. } => !mine(target),
        Stmt::FieldAssign { .. } => true,
        Stmt::If {
            then_body,
            else_body,
            ..
        } => has_place_change_but(then_body, mine) || has_place_change_but(else_body, mine),
        Stmt::While { body, .. } | Stmt::For { body, .. } => has_place_change_but(body, mine),
        Stmt::Try { body, handler, .. } => {
            has_place_change_but(body, mine) || has_place_change_but(handler, mine)
        }
        _ => false,
    })
}

/// Lists and maps the block made just before a loop that nothing else holds: the last
/// statement that names one, before the loop, sets it to a list or map made there
/// (`out = []`, `d = {}`, a comprehension). A change the loop makes straight to one of them
/// (`out.append(v)`, `d[k] = v`) changes no value the calls could read (docs/DESIGN_V163.md).
fn own_lists(before: &[Stmt]) -> HashSet<String> {
    let mut own = HashSet::new();
    let mut seen: HashSet<String> = HashSet::new();
    for s in before.iter().rev() {
        if let Stmt::Let { name, value, .. } | Stmt::Assign { name, value, .. } = s {
            if !seen.contains(name)
                && matches!(value, Expr::ListLit(..) | Expr::MapLit(..) | Expr::ListComp { .. })
            {
                own.insert(name.clone());
            }
        }
        mentions(std::slice::from_ref(s), &mut seen);
    }
    own
}

/// Every name the statements read or set.
fn mentions(body: &[Stmt], out: &mut HashSet<String>) {
    stmt_exprs(body, &mut |e| {
        visit(e, &mut |x| {
            if let Expr::Var(n, _) = x {
                out.insert(n.clone());
            }
        })
    });
    for s in body {
        match s {
            Stmt::Let { name, .. } | Stmt::Assign { name, .. } | Stmt::CompoundAssign { name, .. } => {
                out.insert(name.clone());
            }
            Stmt::For { var, body, .. } => {
                out.insert(var.clone());
                mentions(body, out);
            }
            Stmt::While { body, .. } => mentions(body, out),
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                mentions(then_body, out);
                mentions(else_body, out);
            }
            Stmt::Try { body, handler, .. } => {
                mentions(body, out);
                mentions(handler, out);
            }
            _ => {}
        }
    }
}

/// A loop fit whose body changes values in place only straight in lists the block made for
/// it (see [`own_lists`]): the loop changes nothing its calls could read, so it is worked out
/// as one that changes nothing in place. Lists the loop walks or its calls read are not its
/// own.
fn with_own(mut fit: LoopFit, iter: &Expr, inner: &[Stmt], own: &HashSet<String>, effects: &Effects<'_>) -> LoopFit {
    if !fit.in_place || own.is_empty() {
        return fit;
    }
    let mut read = BTreeSet::new();
    free_names(iter, &BTreeSet::new(), &mut read);
    free_names(&fit.call, &BTreeSet::new(), &mut read);
    if let Some(g) = &fit.guard {
        free_names(g, &BTreeSet::new(), &mut read);
    }
    read.extend(effects.reads_of(&fit.call));
    let own: HashSet<String> = own.iter().filter(|n| !read.contains(*n)).cloned().collect();
    if !own.is_empty() && !effects.changes_in_place_but(inner, &own) {
        fit.in_place = false;
    }
    fit
}

/// Whether the list a loop walks is made by the loop line itself, so nothing else holds it.
fn fresh_list(e: &Expr) -> bool {
    match e {
        Expr::Range { .. } | Expr::ListComp { .. } | Expr::ListLit(..) | Expr::StrLit(..) => true,
        Expr::Call { name, .. } => matches!(
            name.as_str(),
            "range" | "sorted" | "list" | "__py_range" | "__py_sorted" | "__py_list"
        ),
        _ => false,
    }
}

/// For `ahsare build`: comprehensions whose item and condition change nothing become
/// `[__par_item_N(x, captured..) for x in xs if __par_cond_N(x, captured..)]`, the same
/// program, with the work of an element in functions of its own. The dynamic C backend
/// runs such a comprehension on every core (`aot_dyn.rs`, docs/DESIGN_V79.md). The map
/// gives, for each generated function, the script names it reads besides its parameters:
/// the backend takes the comprehension only when those hold plain numbers.
pub(crate) fn aot_rewrite(program: &Program) -> AotRewrite {
    let mut out = program.clone();
    let mut reads: HashMap<String, Vec<String>> = HashMap::new();
    let mut made: Vec<FnDecl> = Vec::new();
    let mut count = 0usize;
    let mut loops = AotLoops::default();
    {
        let effects = Effects::new(program);
        let recursive = effects.recursive();
        let python = crate::effects::reads_as_python(program);
        // The cores the built program will have, read where it is built: the machine it
        // usually runs on. `AHSARE_THREADS=1` keeps it on one.
        let cores = match std::env::var("AHSARE_THREADS").ok().and_then(|t| t.parse::<usize>().ok()) {
            Some(n) if n > 0 => n,
            _ => std::thread::available_parallelism().map_or(1, |n| n.get()),
        };
        let mut rewrite = |e: &mut Expr| {
            let Expr::ListComp {
                item,
                vars,
                iter,
                cond,
                line,
            } = e
            else {
                return;
            };
            let line = *line;
            if vars.len() != 1 || vars[0].starts_with("__par_") {
                return;
            }
            if !effects.expr_safe(item) || !cond.as_ref().is_none_or(|c| effects.expr_safe(c)) {
                return;
            }
            if !effects.calls_program(item)
                && !cond.as_ref().is_some_and(|c| effects.calls_program(c))
            {
                return;
            }
            let var = vars[0].clone();
            let bound: BTreeSet<String> = [var.clone()].into_iter().collect();
            let mut free = BTreeSet::new();
            free_names(item, &bound, &mut free);
            if let Some(c) = cond {
                free_names(c, &bound, &mut free);
            }
            let captured: Vec<String> = free.into_iter().collect();
            count += 1;
            let mut args = vec![Expr::Var(var.clone(), line)];
            args.extend(captured.iter().map(|c| Expr::Var(c.clone(), line)));
            let mut make = |name: String, value: &Expr| -> Expr {
                let mut outside: BTreeSet<String> = effects.reads_of(value);
                // An inner comprehension made earlier reads what its functions read.
                visit(value, &mut |x| {
                    if let Expr::Call { name: inner, .. } = x {
                        if let Some(r) = reads.get(inner) {
                            outside.extend(r.iter().cloned());
                        }
                    }
                });
                outside.remove(&var);
                for c in &captured {
                    outside.remove(c);
                }
                reads.insert(name.clone(), outside.into_iter().collect());
                made.push(element_function(
                    name.clone(),
                    std::slice::from_ref(&var),
                    &captured,
                    value,
                    effects.reach(value),
                    line,
                ));
                Expr::Call {
                    name,
                    args: args.clone(),
                    line,
                }
            };
            let new_item = make(format!("__par_item_{count}"), item);
            let new_cond = cond
                .as_ref()
                .map(|c| make(format!("__par_cond_{count}"), c));
            **item = new_item;
            *cond = new_cond.map(Box::new);
            let _ = iter;
        };
        for f in out.functions.iter_mut() {
            if recursive.contains(f.name.as_str()) {
                // Two calls of a function that calls itself, side by side
                // (docs/DESIGN_V184.md). A function of plain numbers in a program of
                // Ahsare's own rules stays as written only where one core is all there is:
                // the typed backend makes it plain C, about 15% faster on one core, and the
                // calls side by side over twice as fast on two or more (docs/DESIGN_V191.md).
                // Python's whole numbers have no bound, so its programs take the dynamic
                // backend anyway.
                if python || !numbers_only(&f.body) || cores > 1 {
                    fork_stmts(&mut f.body, &effects, &mut loops.forked, &mut loops.forks);
                }
                continue;
            }
            aot_loops(&mut f.body, &effects, &mut loops);
        }
        aot_loops(&mut out.top_stmts, &effects, &mut loops);
        for f in out.functions.iter_mut() {
            if recursive.contains(f.name.as_str()) {
                continue;
            }
            crate::desugar::walk_stmts(&mut f.body, &mut rewrite);
        }
        crate::desugar::walk_stmts(&mut out.top_stmts, &mut rewrite);
        for g in out.globals.iter_mut() {
            crate::desugar::walk_expr(&mut g.init, &mut rewrite);
        }
    }
    // What each function made for two calls side by side reads besides its parameters.
    {
        let effects = Effects::new(program);
        for f in &loops.forked {
            let mut outside = BTreeSet::new();
            stmt_exprs(&f.body, &mut |e| outside.extend(effects.reads_of(e)));
            for p in &f.params {
                outside.remove(&p.name);
            }
            for s in &f.body {
                if let Stmt::Let { name, .. } = s {
                    outside.remove(name);
                }
            }
            loops.reads.insert(f.name.clone(), outside.into_iter().collect());
        }
    }
    out.functions.extend(made);
    out.functions.extend(loops.made);
    out.functions.extend(loops.forked);
    reads.extend(loops.reads);
    AotRewrite {
        program: out,
        reads,
        calls: loops.calls,
        values: loops.values,
        over: loops.over,
        in_place: loops.in_place,
        indexed: loops.indexed,
    }
}

/// Whether [`aot_rewrite`] finds work to spread over threads in the program.
pub(crate) fn aot_has_parallel(program: &Program) -> bool {
    !aot_rewrite(program).reads.is_empty()
}

/// What [`aot_rewrite`] gives the dynamic C backend.
pub(crate) struct AotRewrite {
    pub(crate) program: Program,
    /// For each function made, the script names it reads besides its parameters.
    pub(crate) reads: HashMap<String, Vec<String>>,
    /// For each `__par_loop_N`, the call it stands for, as written in the loop's body: the
    /// loop makes it itself where the part worked out ahead does not reach.
    pub(crate) calls: HashMap<String, Expr>,
    /// The `__par_loop_N` whose element is a value of the pairs the loop walks.
    pub(crate) values: HashMap<String, ValuesFrom>,
    /// The `__par_loop_N` of a loop over the places of a sequence, and its name.
    pub(crate) over: HashMap<String, String>,
    /// The `__par_loop_N` whose body changes values in place: their threads read only
    /// plain values (docs/DESIGN_V157.md).
    pub(crate) in_place: HashSet<String>,
    /// The `__par_loop_N` whose functions take the element's place after the element
    /// (docs/DESIGN_V166.md).
    pub(crate) indexed: HashSet<String>,
}

/// The loops `aot_rewrite` took and the functions it made for them.
#[derive(Default)]
struct AotLoops {
    made: Vec<FnDecl>,
    reads: HashMap<String, Vec<String>>,
    calls: HashMap<String, Expr>,
    values: HashMap<String, ValuesFrom>,
    over: HashMap<String, String>,
    in_place: HashSet<String>,
    indexed: HashSet<String>,
    count: usize,
    /// The counted `while` loops taken, for the names of what they make.
    whiles: usize,
    /// The functions made for two calls side by side, and how many.
    forked: Vec<FnDecl>,
    forks: usize,
}

/// For `ahsare build`: in a `for x in a..b` loop whose body makes a call that changes nothing
/// on every pass (see [`loop_fit`]), the call becomes `__par_loop_N(x, captured..)`. The
/// dynamic C backend works those calls out ahead, on every core, in growing parts.
fn aot_loops(body: &mut Vec<Stmt>, effects: &Effects<'_>, loops: &mut AotLoops) {
    let mut k = 0;
    while k < body.len() {
        // A counted `while` whose loop is taken as a `for`: that loop, worked out here, and
        // the `while` kept for other counts left as it is (docs/DESIGN_V179.md).
        if let Some(mut stmts) = while_as_for(&body[k], effects, &mut loops.whiles) {
            if let Some(Stmt::If {
                then_body,
                else_body,
                ..
            }) = stmts.last_mut()
            {
                aot_loops(then_body, effects, loops);
                if let Some(Stmt::While { body: inner, .. }) = else_body.first_mut() {
                    aot_loops(inner, effects, loops);
                }
            }
            let len = stmts.len();
            body.splice(k..=k, stmts);
            k += len;
            continue;
        }
        k += 1;
        let k = k - 1;
        let (before, rest) = body.split_at_mut(k);
        let Some(st) = rest.first_mut() else {
            continue;
        };
        match st {
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                aot_loops(then_body, effects, loops);
                aot_loops(else_body, effects, loops);
            }
            Stmt::While { body: inner, .. } => aot_loops(inner, effects, loops),
            Stmt::Try {
                body: inner,
                handler,
                ..
            } => {
                aot_loops(inner, effects, loops);
                aot_loops(handler, effects, loops);
            }
            Stmt::For {
                var,
                iter,
                body: inner,
                line,
            } => {
                aot_loops(inner, effects, loops);
                let Some(fit) = loop_fit(var, iter, inner, effects, true, true)
                    .map(|fit| with_own(fit, iter, inner, &own_lists(before), effects))
                else {
                    continue;
                };
                // Hidden names are not captured, but for `zip`'s own lists.
                if !fit.captured.iter().all(|c| !c.starts_with("__") || c.starts_with("__zip_")) {
                    continue;
                }
                loops.count += 1;
                let name = format!("__par_loop_{}", loops.count);
                // Over the places of a list, the call as the functions made see it: the
                // element in place of `xs[i]` (docs/DESIGN_V156.md).
                let (made_call, made_guard) = match &fit.place {
                    Some(p) => (p.call.clone(), p.guard.clone()),
                    None => (
                        with_derived(&fit.call, &fit.derived),
                        fit.guard.as_ref().map(|g| with_derived(g, &fit.derived)),
                    ),
                };
                // A call that reads the place: the made functions take it after the element
                // (docs/DESIGN_V166.md).
                let made_call = with_index(&made_call, &fit.index);
                let made_guard = made_guard.map(|g| with_index(&g, &fit.index));
                let with_pos = |mut f: FnDecl| {
                    if fit.index.is_some() {
                        f.params.insert(1, ParamDecl { name: PAR_POS.to_string(), ty: None });
                    }
                    f
                };
                let mut outside = effects.reads_of(&made_call);
                if let (Some(g), Some(made_g)) = (&fit.guard, &made_guard) {
                    outside.extend(effects.reads_of(made_g));
                    loops.made.push(with_pos(element_function(
                        format!("__par_lcond_{}", loops.count),
                        std::slice::from_ref(&fit.elem),
                        &fit.captured,
                        made_g,
                        effects.reach(g),
                        *line,
                    )));
                }
                outside.remove(&fit.elem);
                outside.remove(PAR_POS);
                if let Some((n, _)) = &fit.index {
                    outside.remove(n);
                    loops.indexed.insert(name.clone());
                }
                for c in fit.captured.iter().chain(fit.derived.iter().map(|(n, _)| n)) {
                    outside.remove(c);
                }
                loops
                    .reads
                    .insert(name.clone(), outside.into_iter().collect());
                loops.calls.insert(name.clone(), fit.call.clone());
                if let Some(from) = fit.values {
                    loops.values.insert(name.clone(), from);
                }
                if let Some(seq) = &fit.over {
                    loops.over.insert(name.clone(), seq.clone());
                }
                if fit.in_place {
                    loops.in_place.insert(name.clone());
                }
                loops.made.push(with_pos(element_function(
                    name.clone(),
                    std::slice::from_ref(&fit.elem),
                    &fit.captured,
                    &made_call,
                    effects.reach(&fit.call),
                    *line,
                )));
                let mut args = vec![fit
                    .place
                    .as_ref()
                    .map_or_else(|| Expr::Var(fit.elem.clone(), *line), |p| p.read.clone())];
                if fit.index.is_some() {
                    args.push(Expr::Var(var.clone(), *line));
                }
                args.extend(fit.captured.iter().map(|c| Expr::Var(c.clone(), *line)));
                let with = Expr::Call {
                    name,
                    args,
                    line: *line,
                };
                replace_call(inner, &fit.sites, &with);
            }
            _ => {}
        }
    }
}

/// A function `aot_rewrite` made from a comprehension that changes nothing.
fn aot_made(name: &str) -> bool {
    name.starts_with("__par_item_")
        || name.starts_with("__par_cond_")
        || name.starts_with("__par_loop_")
        || name.starts_with("__par_lcond_")
}

/// What a `for` loop works out ahead: the call, the name holding the element, the names the
/// call reads from around it, and whether the body changes values in place.
struct LoopFit {
    elem: String,
    call: Expr,
    /// The places the loop writes the call: the call itself, or the two calls that `call`
    /// joins as `a if cond else b`.
    sites: Vec<Expr>,
    /// The condition of the `if` the call is made under, if any.
    guard: Option<Expr>,
    captured: Vec<String>,
    in_place: bool,
    /// The element is a value of the pairs the loop walks, at the item's place.
    values: Option<ValuesFrom>,
    /// The sequence whose places the loop walks (Python's `enumerate`), read at the pass's
    /// place for the element.
    over: Option<String>,
    /// Names the loop sets from the element before the call (a pair's key and value), as
    /// their expressions, for the functions made for the call and its condition.
    derived: Vec<(String, Expr)>,
    /// `for i in range(len(xs))` whose call reads `xs[i]`: the element is `xs[i]`, and the
    /// call checks the one it reads where it is made (docs/DESIGN_V156.md).
    place: Option<Place>,
    /// Over the places of a sequence, the name the call reads for the place (`i` of
    /// `enumerate`, or of `range(len(xs))`), with what is added to the place (`enumerate`'s
    /// start): the functions made for the call take the place too (docs/DESIGN_V166.md).
    index: Option<(String, Option<Expr>)>,
}

/// The call a `for` loop without `break` or `return` makes on every pass that can be worked
/// out ahead (see [`rewrite_loops`]).
fn loop_fit(
    var: &str,
    iter: &Expr,
    inner: &[Stmt],
    effects: &Effects<'_>,
    guarded: bool,
    checked: bool,
) -> Option<LoopFit> {
    let fit = fit_loop(var, iter, inner, effects, guarded, checked)?;
    // A call that reads files is worked out ahead of the passes before it: no pass may
    // write one, or a value read early could miss what the pass wrote (docs/DESIGN_V192.md).
    let reads_files = std::iter::once(&fit.call)
        .chain(fit.guard.as_ref())
        .any(|e| !effects.reach(e).is_pure());
    if reads_files && effects.touches_outside(inner) {
        return None;
    }
    Some(fit)
}

/// [`loop_fit`] before the check of what the passes do to files.
fn fit_loop(
    var: &str,
    iter: &Expr,
    inner: &[Stmt],
    effects: &Effects<'_>,
    guarded: bool,
    checked: bool,
) -> Option<LoopFit> {
    if leaves_early(inner) || var.starts_with("__par_") {
        return None;
    }
    // Python's `for i in ..` is written `for __for_i in ..: i = __for_i` when `i` is
    // used elsewhere too: the calls then read `i`, which holds the element.
    let alias = match inner.first() {
        Some(Stmt::Let {
            name,
            value: Expr::Var(v, _),
            ..
        })
        | Some(Stmt::Assign {
            name,
            value: Expr::Var(v, _),
            ..
        }) if v == var => Some(name.clone()),
        _ => None,
    };
    let rest = if alias.is_some() { &inner[1..] } else { inner };
    let elem = alias.clone().unwrap_or_else(|| var.to_string());
    // A call that reads the loop's own name beside the alias would get it as a captured
    // name, with the value it had before the loop: then the loop is looked at as written.
    let fit = fit_with(&elem, alias.is_some(), rest, inner, &[], &[], iter, effects, guarded, checked)
        .filter(|fit| alias.is_none() || !fit.captured.iter().any(|c| c == var))
        .or_else(|| {
            alias
                .as_ref()
                .and_then(|_| fit_with(var, false, inner, inner, &[], &[], iter, effects, guarded, checked))
        });
    if let Some(fit) = fit {
        return Some(at_place(fit, iter));
    }
    // `for a, b in zip(xs, ys):`, which the front end writes as a loop over the places of
    // two lists it made for the loop alone: `for k in 0..min(len(L), len(R)): a = L[k];
    // b = R[k]`. The element is the place; `a` and `b` are read from the two lists, which
    // nothing changes, in the functions made for the call (docs/DESIGN_V151.md).
    if let (Expr::Range { start, end, .. }, Some((a, ea)), Some((b, eb)), Some(after)) =
        (iter, inner.first().and_then(set), inner.get(1).and_then(set), inner.get(2..))
    {
        let side = |e: &Expr, prefix: &str| match e {
            Expr::Index { target, index, .. } => match (&**target, &**index) {
                (Expr::Var(l, _), Expr::Var(k, _)) if l.starts_with(prefix) && k == var => {
                    Some(l.clone())
                }
                _ => None,
            },
            _ => None,
        };
        if let (Expr::IntLit(0, _), Expr::Call { name: min, .. }, Some(left), Some(right)) = (
            &**start,
            &**end,
            side(ea, "__zip_left_"),
            side(eb, "__zip_right_"),
        ) {
            if min == "min" {
                let names = [a.clone(), b.clone()];
                let mut fit =
                    fit_with(var, false, after, inner, &[], &names, iter, effects, guarded, checked)?;
                fit.derived = vec![(a.clone(), ea.clone()), (b.clone(), eb.clone())];
                for l in [left, right] {
                    if !fit.captured.contains(&l) {
                        fit.captured.insert(0, l);
                    }
                }
                return Some(fit);
            }
        }
    }
    // Python's `for i, x in enumerate(xs):`, which the front end writes as a loop over the
    // places of the sequence `S`: `for k in 0..len(S): i = k (+ start); x = S[k]`. The
    // element is `x`, read from `S` at the pass's place; `k` and `i` change on every pass
    // (docs/DESIGN_V150.md).
    // `name = value`, whether it declares the name or sets one the script has.
    fn set(st: &Stmt) -> Option<(&String, &Expr)> {
        match st {
            Stmt::Let { name, value, .. } | Stmt::Assign { name, value, .. } => Some((name, value)),
            _ => None,
        }
    }
    if let (
        Expr::Range { start, end, .. },
        Some((index, at)),
        Some((x, Expr::Index { target, index: place, .. })),
        Some(after),
    ) = (iter, inner.first().and_then(set), inner.get(1).and_then(set), inner.get(2..))
    {
        let is_var = |e: &Expr| matches!(e, Expr::Var(n, _) if n == var);
        let at_ok = is_var(at)
            || matches!(at, Expr::Binary { op: crate::ast::BinOp::Add, left, .. } if is_var(left));
        if let (Expr::IntLit(0, _), Expr::Call { name: len, args, .. }, Expr::Var(seq, _)) =
            (&**start, &**end, &**target)
        {
            if len == "len"
                && matches!(args.as_slice(), [Expr::Var(s, _)] if s == seq)
                && is_var(place)
                && at_ok
                && seq.starts_with("__en_s")
            {
                let varying = [var.to_string(), index.clone()];
                let fit = fit_with(x, true, after, inner, &varying, &[], iter, effects, guarded, checked)
                    // A call that reads `i` too: the functions made for it take the place
                    // (docs/DESIGN_V166.md).
                    .or_else(|| {
                        let names = [index.clone()];
                        let mut fit = fit_with(
                            x, true, after, inner, &varying[..1], &names, iter, effects, guarded, checked,
                        )?;
                        let start = match at {
                            Expr::Binary { right, .. } => Some((**right).clone()),
                            _ => None,
                        };
                        if let Some(s) = &start {
                            let mut free = BTreeSet::new();
                            free_names(s, &BTreeSet::new(), &mut free);
                            for n in free {
                                // The start a name held, read once before the loop
                                // (`__en_b`, docs/DESIGN_V180.md), is taken like the name.
                                if (n.starts_with("__") && !n.starts_with("__en_b")) || n == *x {
                                    return None;
                                }
                                if !fit.captured.contains(&n) {
                                    fit.captured.push(n);
                                }
                            }
                        }
                        fit.index = Some((index.clone(), start));
                        Some(fit)
                    });
                let mut fit = fit?;
                fit.over = Some(seq.clone());
                return Some(fit);
            }
        }
    }
    // `for i, x in enumerate(xs):`, which the front end writes as `for item in xs: i = C;
    // C += 1; x = item` with a hidden counter `C`: the element is `x`, and the count and
    // `i` change on every pass, so a call that reads them is not taken (docs/DESIGN_V150.md).
    if let (
        Some((index, Expr::Var(counter, _))),
        Some(Stmt::CompoundAssign {
            name: bumped,
            op: crate::ast::CompoundOp::AddAssign,
            value: Expr::IntLit(1, _),
            ..
        }),
        Some((x, Expr::Var(item, _))),
        Some(after),
    ) = (inner.first().and_then(set), inner.get(1), inner.get(2).and_then(set), inner.get(3..))
    {
        if counter.starts_with("__enum_count_") && bumped == counter && item == var {
            let varying = [index.clone(), counter.clone()];
            return fit_with(x, true, after, inner, &varying, &[], iter, effects, guarded, checked);
        }
    }
    // A built program's `for k, v in pairs:` with a call on `v` (docs/DESIGN_V128.md). The
    // front end writes it over a map as `for item in m: k = item; v = m[item]`, and over a
    // list of pairs (what `m.items()` gives) as `for item in pairs: k = __unpack(item, 2)[0];
    // v = __unpack(item, 2)[1]`. The element is then `v`: the map's values, or the second
    // of each pair, which the backend lists beside the loop's own list. The key and the
    // item change on every pass.
    if !checked {
        return None;
    }
    let names: Vec<&str> = std::iter::once(var).chain(alias.as_deref()).collect();
    let item = |e: &Expr| matches!(e, Expr::Var(n, _) if names.contains(&n.as_str()));
    let mut varying: Vec<String> = names.iter().map(|n| n.to_string()).collect();
    let mut found: Option<(&String, ValuesFrom)> = None;
    let mut lead = 0;
    for st in rest.iter().take(2) {
        let (Stmt::Let { name, value, .. } | Stmt::Assign { name, value, .. }) = st else {
            break;
        };
        let Expr::Index { target, index, .. } = value else {
            break;
        };
        let from = match (target.as_ref(), index.as_ref()) {
            (Expr::Var(m, _), ix) if item(ix) && matches!(iter, Expr::Var(h, _) if h == m) => {
                varying.push(m.clone());
                Some(ValuesFrom::Map)
            }
            (Expr::Call { name: f, args, .. }, Expr::IntLit(at, _))
                if f == crate::stdlib::UNPACK_FN
                    && matches!(args.as_slice(), [it, Expr::IntLit(2, _)] if item(it)) =>
            {
                (*at == 1).then_some(ValuesFrom::PairSecond)
            }
            _ => break,
        };
        lead += 1;
        varying.push(name.clone());
        if let (Some(from), None) = (from, &found) {
            found = Some((name, from));
        }
    }
    let after = &rest[lead..];
    if let Some((vname, from)) = found {
        let mut varying = varying.clone();
        varying.retain(|n| n != vname);
        if let Some(mut fit) =
            fit_with(vname, true, after, after, &varying, &[], iter, effects, guarded, checked)
        {
            fit.values = Some(from);
            return Some(fit);
        }
    }
    // The call reads the key and the value (`f(k, v)`) of a list of pairs: the element is
    // the pair itself, and the element function sets `k` and `v` from it as the loop does
    // (docs/DESIGN_V133.md). Elements must then be pairs of plain values.
    if alias.is_some() || lead != 2 {
        return None;
    }
    let mut derived = Vec::new();
    for st in &rest[..2] {
        let (Stmt::Let { name, value, .. } | Stmt::Assign { name, value, .. }) = st else {
            return None;
        };
        let Expr::Index { target, index, .. } = value else {
            return None;
        };
        let pair = matches!(
            (target.as_ref(), index.as_ref()),
            (Expr::Call { name: f, args, .. }, Expr::IntLit(0 | 1, _))
                if f == crate::stdlib::UNPACK_FN
                    && matches!(args.as_slice(), [it, Expr::IntLit(2, _)] if item(it))
        );
        if !pair || name == var {
            return None;
        }
        derived.push((name.clone(), value.clone()));
    }
    let names: Vec<String> = derived.iter().map(|(n, _)| n.clone()).collect();
    let mut fit = fit_with(var, false, after, after, &[], &names, iter, effects, guarded, checked)?;
    // The names stand for the pair's parts in the functions made for the call and its
    // condition; a comprehension inside could bind them again.
    let mut binds = false;
    for e in std::iter::once(&fit.call).chain(fit.guard.as_ref()) {
        visit(e, &mut |x| binds |= matches!(x, Expr::ListComp { .. }));
    }
    if binds {
        return None;
    }
    fit.derived = derived;
    fit.values = Some(ValuesFrom::Pair);
    Some(fit)
}

/// `e` with each name of `derived` written as its expression.
/// A loop over the places of a list whose call reads the element there (see [`at_place`]).
#[derive(Clone, Debug)]
pub(crate) struct Place {
    /// `xs[i]`, read where the call is made, to check the element.
    pub(crate) read: Expr,
    /// The call and its condition with `xs[i]` written as the element.
    pub(crate) call: Expr,
    pub(crate) guard: Option<Expr>,
}

/// `for i in range(len(xs))` (or `0..len(xs)`) whose call and condition read `i` only as
/// `xs[i]`: the loop walks the places of `xs`, so its element is `xs[i]`. The values are
/// worked out from `xs`'s elements and each is taken only while the call reads that same
/// element, so `xs` itself is not handed to the threads, and the body may change it
/// (docs/DESIGN_V156.md). Any other fit is given back as it was.
fn at_place(fit: LoopFit, iter: &Expr) -> LoopFit {
    let Expr::Range { start, end, .. } = iter else {
        return fit;
    };
    if !matches!(**start, Expr::IntLit(0, _)) {
        return fit;
    }
    // Python's `len(xs)`, Ahsare's `xs.len`; any other end (`n`, a counted `while`'s end)
    // when the call reads one sequence at the place: the values are worked out as far as the
    // sequence reaches, and a place past it is the call's own (docs/DESIGN_V197.md).
    let read_at = |e: &Expr, out: &mut BTreeSet<String>| {
        visit(e, &mut |x| {
            if let Expr::Index { target, index, .. } = x {
                if let (Expr::Var(s, _), Expr::Var(k, _)) = (&**target, &**index) {
                    if *k == fit.elem {
                        out.insert(s.clone());
                    }
                }
            }
        })
    };
    let from_end = match &**end {
        Expr::Call { name, args, .. } if name == "len" => match args.as_slice() {
            [Expr::Var(seq, _)] => Some(seq.clone()),
            _ => return fit,
        },
        Expr::FieldAccess { target, field, .. } if field == "len" => match &**target {
            Expr::Var(seq, _) => Some(seq.clone()),
            _ => return fit,
        },
        _ => None,
    };
    let seq = match from_end {
        Some(seq) => seq,
        None => {
            let mut seqs = BTreeSet::new();
            read_at(&fit.call, &mut seqs);
            if let Some(g) = &fit.guard {
                read_at(g, &mut seqs);
            }
            match seqs.len() {
                1 => seqs.into_iter().next().unwrap_or_default(),
                _ => return fit,
            }
        }
    };
    let seq = &seq;
    if seq.starts_with("__") || fit.values.is_some() || fit.over.is_some() || !fit.derived.is_empty() {
        return fit;
    }
    let elem = format!("__par_at_{seq}");
    let read = place_read(seq.clone(), fit.elem.clone(), elem.clone());
    let call = read(&fit.call);
    let guard = fit.guard.as_ref().map(&read);
    drop(read);
    let mut free = BTreeSet::new();
    free_names(&call, &BTreeSet::from([elem.clone()]), &mut free);
    if let Some(g) = &guard {
        free_names(g, &BTreeSet::from([elem.clone()]), &mut free);
    }
    // `xs` read another way (its length, another place): as it was. `i` read too: the
    // functions made for the call take the place (docs/DESIGN_V166.md).
    if free.contains(seq) || call == fit.call {
        return fit;
    }
    let index = free.remove(&fit.elem).then(|| (fit.elem.clone(), None));
    let line = expr_line(&fit.call);
    let place = Expr::Index {
        target: Box::new(Expr::Var(seq.clone(), line)),
        index: Box::new(Expr::Var(fit.elem.clone(), line)),
        line,
    };
    LoopFit {
        place: Some(Place { read: place, call, guard }),
        index,
        over: Some(seq.clone()),
        captured: free.into_iter().collect(),
        elem,
        ..fit
    }
}

/// Writes `seq[index]` as the name `to`, whatever lines the reads stand on.
fn place_read(seq: String, index: String, to: String) -> impl Fn(&Expr) -> Expr {
    move |e: &Expr| {
        let mut out = e.clone();
        crate::desugar::walk_expr(&mut out, &mut |x| {
            if let Expr::Index { target, index: at, line } = x {
                if matches!((&**target, &**at), (Expr::Var(s, _), Expr::Var(k, _)) if *s == seq && *k == index) {
                    *x = Expr::Var(to.clone(), *line);
                }
            }
        });
        out
    }
}

/// The line of a call, for the expressions made around it.
fn expr_line(e: &Expr) -> usize {
    match e {
        Expr::Call { line, .. } | Expr::Cond { line, .. } | Expr::MethodCall { line, .. } => *line,
        _ => 0,
    }
}

/// The parameter of a function made for a loop that holds the element's place.
const PAR_POS: &str = "__par_pos";

/// `e` with the name a loop reads for the place written as the place the made function is
/// given, plus `enumerate`'s start (docs/DESIGN_V166.md).
fn with_index(e: &Expr, index: &Option<(String, Option<Expr>)>) -> Expr {
    let Some((name, start)) = index else {
        return e.clone();
    };
    let line = expr_line(e);
    let pos = Expr::Var(PAR_POS.to_string(), line);
    let at = match start {
        Some(s) => Expr::Binary {
            op: crate::ast::BinOp::Add,
            left: Box::new(pos),
            right: Box::new(s.clone()),
            line,
        },
        None => pos,
    };
    with_derived(e, &[(name.clone(), at)])
}

fn with_derived(e: &Expr, derived: &[(String, Expr)]) -> Expr {
    let mut out = e.clone();
    if derived.is_empty() {
        return out;
    }
    crate::desugar::walk_expr(&mut out, &mut |x| {
        if let Expr::Var(n, _) = x {
            if let Some((_, d)) = derived.iter().find(|(m, _)| m == n) {
                *x = d.clone();
            }
        }
    });
    out
}

/// Where a pair loop's values come from (see [`loop_fit`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ValuesFrom {
    /// `ahs_m_values` of the map the loop walks.
    Map,
    /// The second of each pair in the loop's list.
    PairSecond,
    /// Each pair of the loop's list, whole: the call reads both parts.
    Pair,
}

/// What [`guarded_call`] finds: the guard (none when the call is made on every pass), the
/// call or calls joined as one expression, and the places in the loop where they are
/// written.
type Guarded = (Option<Expr>, Expr, Vec<Expr>);

/// How many places in `body` hold `e`.
fn count_expr(body: &[Stmt], e: &Expr) -> usize {
    let mut n = 0;
    stmt_exprs(body, &mut |x| {
        crate::prove::visit(x, &mut |y| {
            if y == e {
                n += 1;
            }
        })
    });
    n
}

/// The first call `fit` takes that the loop makes on every pass where a chain of `if`s
/// before it holds, each condition as steady: an `if` inside an `if`, or the `else` side
/// (`elif`), up to `depth` deep. The guard is the conditions joined with `and` (an `else`
/// side as `not cond`), which a worker works out with the same short cuts the loop takes
/// (docs/DESIGN_V137.md). When both sides of an `if` make a call, each written only on its
/// own side, the two are worked out as one, `a if cond else b`, so each pass's value is the
/// call the pass makes (docs/DESIGN_V140.md).
fn guarded_call<'a>(
    whole: &[Stmt],
    body: &'a [Stmt],
    steady: &dyn Fn(&Expr) -> bool,
    fit_call: &dyn Fn(&&'a Expr) -> bool,
    depth: usize,
) -> Option<Guarded> {
    if depth == 0 {
        return None;
    }
    // The call a side makes on every pass, or one under the `if`s inside it.
    let side = |body: &'a [Stmt]| -> Option<Guarded> {
        let mut calls = Vec::new();
        for t in body {
            always_called(t, &mut calls);
            if skips_rest(t) {
                break;
            }
        }
        if let Some(at) = calls.iter().position(fit_call) {
            let whole = grown(&calls, at, steady).clone();
            return Some((None, whole.clone(), vec![whole]));
        }
        guarded_call(whole, body, steady, fit_call, depth - 1)
    };
    for st in body {
        if let Stmt::If {
            cond,
            then_body,
            else_body,
            line,
        } = st
        {
            if steady(cond) {
                let and = |a: Expr, b: Option<Expr>| match b {
                    Some(b) => Expr::Binary {
                        op: crate::ast::BinOp::And,
                        left: Box::new(a),
                        right: Box::new(b),
                        line: *line,
                    },
                    None => a,
                };
                let not = Expr::Unary {
                    op: crate::ast::UnaryOp::Not,
                    expr: Box::new(cond.clone()),
                    line: *line,
                };
                let found_then = side(then_body);
                let found_else = side(else_body);
                // Each call written only on its own side of this `if`.
                let alone = |(_, _, sites): &Guarded, own: &[Stmt]| {
                    sites
                        .iter()
                        .all(|c| count_expr(own, c) > 0 && count_expr(whole, c) == count_expr(own, c))
                };
                match (found_then, found_else) {
                    (Some(a), Some(b))
                        if alone(&a, then_body)
                            && alone(&b, else_body)
                            && a.2.iter().all(|c| !b.2.contains(c)) =>
                    {
                        let guard = match (&a.0, &b.0) {
                            (None, None) => None,
                            _ => Some(Expr::Binary {
                                op: crate::ast::BinOp::Or,
                                left: Box::new(and(cond.clone(), a.0.clone())),
                                right: Box::new(and(not.clone(), b.0.clone())),
                                line: *line,
                            }),
                        };
                        let call = Expr::Cond {
                            cond: Box::new(cond.clone()),
                            then_expr: Box::new(a.1),
                            else_expr: Box::new(b.1),
                            line: *line,
                        };
                        let mut sites = a.2;
                        sites.extend(b.2);
                        return Some((guard, call, sites));
                    }
                    (Some((g, c, sites)), _) => return Some((Some(and(cond.clone(), g)), c, sites)),
                    (None, Some((g, c, sites))) => return Some((Some(and(not, g)), c, sites)),
                    (None, None) => {}
                }
            }
        }
        if skips_rest(st) {
            break;
        }
    }
    None
}

/// [`loop_fit`] with `elem` the name holding the element and `rest` the body after the lines
/// that set it; `scan` is where the calls are looked for, `varying` names that change on
/// every pass besides those `rest` sets.
#[allow(clippy::too_many_arguments)]
fn fit_with(
    elem: &str,
    named: bool,
    rest: &[Stmt],
    scan: &[Stmt],
    varying: &[String],
    derived: &[String],
    iter: &Expr,
    effects: &Effects<'_>,
    guarded: bool,
    checked: bool,
) -> Option<LoopFit> {
    let mut changes = HashSet::new();
    touched(rest, effects, &mut changes);
    if named && changes.contains(elem) {
        return None;
    }
    changes.extend(varying.iter().cloned());
    let elem = elem.to_string();
    let inner = scan;
    let in_place = effects.changes_in_place(inner);
    // The first call fit to be worked out ahead: a call of the program's own function
    // that changes nothing, whose arguments read only `x` and names the body leaves alone.
    let mut calls = Vec::new();
    for s in inner.iter() {
        always_called(s, &mut calls);
        if skips_rest(s) {
            break;
        }
    }
    // What reads only `x` and names the body leaves alone, and changes nothing.
    let steady = |c: &Expr| {
        if !effects.expr_safe(c) {
            return false;
        }
        let reads = effects.reads_of(c);
        if reads.iter().any(|n| changes.contains(n)) {
            return false;
        }
        // A body that changes values in place may change one the call reads: only a
        // list made on the loop line, plain values read, and no outside names. A built
        // program (`checked`) may walk any list: it works ahead only over plain elements
        // and takes a value worked out ahead only while the element the loop reads is the
        // one it was worked out from (docs/DESIGN_V125.md).
        !in_place
            || (checked || fresh_list(iter)) && {
                let mut direct = BTreeSet::new();
                free_names(c, &BTreeSet::new(), &mut direct);
                reads.iter().all(|n| *n == elem || direct.contains(n))
            }
    };
    let fit_call = |c: &&Expr| {
        let Expr::Call { name, .. } = c else {
            return false;
        };
        effects.fns.contains_key(name.as_str()) && !name.starts_with("__") && steady(c)
    };
    // The first such call made on every pass; else the first made on every pass where an
    // `if` before it holds whose condition is just as steady. The condition is worked out
    // ahead too, and the call only where it holds, so no call is made the loop would not
    // make.
    let (guard, call, sites) = match calls.iter().position(fit_call) {
        Some(at) => {
            let whole = grown(&calls, at, &steady).clone();
            (None, whole.clone(), vec![whole])
        }
        None if guarded => guarded_call(rest, rest, &steady, &fit_call, 3)?,
        None => return None,
    };
    let bound: BTreeSet<String> = std::iter::once(elem.clone())
        .chain(derived.iter().cloned())
        .collect();
    let mut free = BTreeSet::new();
    free_names(&call, &bound, &mut free);
    if let Some(g) = &guard {
        free_names(g, &bound, &mut free);
    }
    let captured: Vec<String> = free.into_iter().collect();
    Some(LoopFit {
        elem,
        call,
        sites,
        guard,
        captured,
        in_place,
        values: None,
        derived: Vec::new(),
        over: None,
        place: None,
        index: None,
    })
}
