//! Passes that run on a parsed [`Program`] once the whole file is known: model methods,
//! first-assignment declarations, `a else b` fallbacks, dot calls (`xs.len`, `n.factorial`,
//! `a.gcd(b)`) and value lines that show.

use crate::ast::*;
use crate::stdlib;
use crate::LangError;
use ahsare_ast::CapabilityMask;
use std::collections::{BTreeSet, HashMap, HashSet};

/// Name the parser wraps around a value line; [`resolve_shows`] removes it.
pub(crate) const SHOW_MARK: &str = "__show";

/// Name the parser gives `a else b` (`Call{ELSE_MARK, [a, b]}`); [`lift_fallbacks`] turns it
/// into a call of a generated function.
pub(crate) const ELSE_MARK: &str = "__else";

/// Prefix of the functions generated for `a else b`.
const FALLBACK_FN_PREFIX: &str = "__else_";

/// A method declared inside a `model` block, before it becomes a function.
pub(crate) struct MethodDecl {
    /// The model that declares it.
    pub model: String,
    /// The method as parsed (its parameters exclude the receiver).
    pub decl: FnDecl,
    /// `fn name(...) = value`: returns a value and leaves the record unchanged. Otherwise the
    /// method is a block that updates the record.
    pub is_value: bool,
}

/// The switches the reading of a text without contract or loop lines depends on, as bits:
/// two readings of one such text with the same bits give the same program
/// (`parser::keep_read`). Whether contracts are checked and what was proved change only how
/// those lines are woven in.
pub(crate) fn reading_switches() -> u8 {
    u8::from(MARKS_KEPT.with(std::cell::Cell::get))
        | u8::from(STEPS_COUNTED.with(std::cell::Cell::get)) << 3
        | u8::from(crate::lookahead::wanted()) << 4
        | u8::from(crate::why::on()) << 5
}

/// Runs every pass, in order.
pub(crate) fn run(program: &mut Program, methods: Vec<MethodDecl>) -> Result<(), LangError> {
    let value_dispatchers = resolve_methods(program, methods)?;
    crate::lookahead::plan(program);
    declare_on_first_assign(program);
    lift_fallbacks(program);
    resolve_properties(program);
    resolve_shows(program, &value_dispatchers);
    if MARKS_KEPT.with(std::cell::Cell::get) {
        // For `ahsare prove`, which reads the contract and loop lines where they stand.
        return Ok(());
    }
    count_in_loops(program);
    tuples_once(program);
    zip_comprehensions(program);
    queues(program);
    set_adds(program);
    let checked = !CONTRACTS_OFF.with(std::cell::Cell::get);
    let proved = if checked
        && PROVED_SKIPPED.with(std::cell::Cell::get)
        && crate::prove_report::has_marks(program)
    {
        let known = PROVED_KNOWN.with(|k| {
            k.borrow()
                .as_deref()
                .and_then(crate::prove_report::ProvedLines::from_text)
        });
        match known {
            Some(known) => known,
            None => {
                let found = crate::prove_report::proved_lines(program);
                PROVED_FOUND.with(|f| *f.borrow_mut() = Some(found.to_text()));
                found
            }
        }
    } else {
        crate::prove_report::ProvedLines::default()
    };
    if checked && !proved.guards.is_empty() {
        weave_two_ways(program, &proved);
    } else {
        weave_loop_lines(program, checked, &proved);
        weave_contracts(program, &proved);
    }
    if STEPS_COUNTED.with(std::cell::Cell::get) {
        count_steps(program);
    }
    Ok(())
}

/// Lists used as queues: a name that is given values, `append`ed to and taken from the front
/// with `pop(0)` (Python's `deque.popleft()`) and nothing else (`len`, `q[0]`, a test of
/// whether anything is left) keeps a hidden place of its first item. `pop(0)` reads there and
/// moves the place on, instead of moving every other item down: a breadth-first walk takes
/// its queue item by item in constant time (docs/DESIGN_V170.md). Past 64 items taken, once
/// they are more than half the list, the list drops them.
fn queues(program: &mut Program) {
    let mut n = 0usize;
    let globals_used: Vec<HashSet<String>> = program
        .functions
        .iter()
        .map(|f| {
            let mut names = HashSet::new();
            let mut body = f.body.clone();
            walk_stmts(&mut body, &mut |e| {
                if let Expr::Var(v, _) = e {
                    names.insert(v.clone());
                }
            });
            names
        })
        .collect();
    let in_functions: HashSet<String> = globals_used.into_iter().flatten().collect();
    for f in &mut program.functions {
        let params: HashSet<String> = f.params.iter().map(|p| p.name.clone()).collect();
        queues_in(&mut f.body, &|q| !params.contains(q), &mut n);
    }
    queues_in(
        &mut program.top_stmts,
        &|q| !in_functions.contains(q),
        &mut n,
    );
}

/// [`queues`] in one body; `own` says whether a name is the body's alone.
fn queues_in(body: &mut Vec<Stmt>, own: &dyn Fn(&str) -> bool, n: &mut usize) {
    let mut names: Vec<String> = Vec::new();
    collect_front_pops(body, &mut names);
    names.sort();
    names.dedup();
    for q in names {
        if !own(&q) || !declared_in(body, &q) || !only_queue_uses(body, &q) {
            continue;
        }
        *n += 1;
        let head = format!("__queue_head_{n}");
        let line = body.first().map_or(0, Stmt::line);
        rewrite_queue(body, &q, &head);
        body.insert(
            0,
            Stmt::Let {
                name: head,
                ty: None,
                value: Expr::IntLit(0, line),
                line,
            },
        );
    }
}

/// `q.pop(0)`.
fn front_pop_of(e: &Expr) -> Option<&str> {
    match e {
        Expr::MethodCall {
            target,
            method,
            args,
            ..
        } if method == "pop" && matches!(args.as_slice(), [Expr::IntLit(0, _)]) => {
            match &**target {
                Expr::Var(q, _) => Some(q),
                _ => None,
            }
        }
        _ => None,
    }
}

/// `q.pop(0)` as a statement's whole value, or unpacked into names (`x, y = q.pop(0)`).
fn front_pop_in(e: &Expr) -> Option<&str> {
    match e {
        Expr::Call { name, args, .. } if name == stdlib::UNPACK_FN && args.len() == 2 => {
            front_pop_of(&args[0])
        }
        _ => front_pop_of(e),
    }
}

/// The names `pop(0)` takes from as a whole statement: `x = q.pop(0)` or `q.pop(0)`.
fn collect_front_pops(stmts: &[Stmt], out: &mut Vec<String>) {
    for s in stmts {
        match s {
            Stmt::Let { value, .. }
            | Stmt::Assign { value, .. }
            | Stmt::Expr { expr: value, .. } => {
                if let Some(q) = front_pop_in(value) {
                    out.push(q.to_string());
                }
            }
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                collect_front_pops(then_body, out);
                collect_front_pops(else_body, out);
            }
            Stmt::While { body, .. } | Stmt::For { body, .. } => collect_front_pops(body, out),
            Stmt::Try { body, handler, .. } => {
                collect_front_pops(body, out);
                collect_front_pops(handler, out);
            }
            _ => {}
        }
    }
}

/// Whether the body declares `q` with a `let` of its own, at any depth.
fn declared_in(stmts: &[Stmt], q: &str) -> bool {
    stmts.iter().any(|s| match s {
        Stmt::Let { name, .. } => name == q,
        Stmt::If {
            then_body,
            else_body,
            ..
        } => declared_in(then_body, q) || declared_in(else_body, q),
        Stmt::While { body, .. } | Stmt::For { body, .. } => declared_in(body, q),
        Stmt::Try { body, handler, .. } => declared_in(body, q) || declared_in(handler, q),
        _ => false,
    })
}

/// Whether every use of `q` in the body is a queue's: given a value that does not read it,
/// `q.append(v)`, `q.pop(0)` as a whole statement, `len(q)`, `q[0]`, and `q` or `not q` as the
/// whole test of an `if` or a `while`; and no loop names it.
fn only_queue_uses(stmts: &[Stmt], q: &str) -> bool {
    let mut total = 0usize;
    let mut fine = 0usize;
    let mut pops = 0usize;
    let mut copy = stmts.to_vec();
    walk_stmts(&mut copy, &mut |e| match e {
        Expr::Var(v, _) if v == q => total += 1,
        Expr::MethodCall {
            target,
            method,
            args,
            ..
        } if matches!(&**target, Expr::Var(v, _) if v == q) => {
            if method == "append" && args.len() == 1 {
                fine += 1;
            } else if front_pop_of(e).is_some() {
                fine += 1;
                pops += 1;
            }
        }
        Expr::Call { name, args, .. }
            if name == "len" && matches!(args.as_slice(), [Expr::Var(v, _)] if v == q) =>
        {
            fine += 1
        }
        Expr::Index { target, index, .. }
            if matches!(&**target, Expr::Var(v, _) if v == q)
                && matches!(**index, Expr::IntLit(0, _)) =>
        {
            fine += 1
        }
        _ => {}
    });
    let (tests, whole_pops, loops) = statement_uses(stmts, q);
    total > 0 && total == fine + tests && pops == whole_pops && !loops
}

/// How many `if`/`while` tests are `q` or `not q`, how many `pop(0)` of `q` are whole
/// statements, and whether a `for` names `q` or a value given to `q` reads it.
fn statement_uses(stmts: &[Stmt], q: &str) -> (usize, usize, bool) {
    let is_q = |e: &Expr| matches!(e, Expr::Var(v, _) if v == q);
    let tested =
        |e: &Expr| is_q(e) || matches!(e, Expr::Unary { op: UnaryOp::Not, expr, .. } if is_q(expr));
    let reads_q = |e: &Expr| {
        let mut found = false;
        walk_expr(&mut e.clone(), &mut |x| found |= is_q(x));
        found
    };
    let (mut tests, mut pops, mut bad) = (0, 0, false);
    for s in stmts {
        match s {
            Stmt::Let { name, value, .. } | Stmt::Assign { name, value, .. } => {
                if front_pop_in(value) == Some(q) {
                    pops += 1;
                } else if name == q && reads_q(value) {
                    bad = true;
                }
            }
            Stmt::Expr { expr, .. } if front_pop_of(expr) == Some(q) => pops += 1,
            Stmt::CompoundAssign { name, .. } if name == q => bad = true,
            Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                tests += usize::from(tested(cond));
                for part in [then_body, else_body] {
                    let (t, p, b) = statement_uses(part, q);
                    (tests, pops, bad) = (tests + t, pops + p, bad || b);
                }
            }
            Stmt::While { cond, body, .. } => {
                tests += usize::from(tested(cond));
                let (t, p, b) = statement_uses(body, q);
                (tests, pops, bad) = (tests + t, pops + p, bad || b);
            }
            Stmt::For { var, body, .. } => {
                bad |= var == q;
                let (t, p, b) = statement_uses(body, q);
                (tests, pops, bad) = (tests + t, pops + p, bad || b);
            }
            Stmt::Try {
                body,
                handler,
                err_name,
                ..
            } => {
                bad |= err_name.as_deref() == Some(q);
                for part in [body, handler] {
                    let (t, p, b) = statement_uses(part, q);
                    (tests, pops, bad) = (tests + t, pops + p, bad || b);
                }
            }
            _ => {}
        }
    }
    (tests, pops, bad)
}

/// [`queues_in`]'s rewrite of `q`'s uses, with `head` the place of its first item.
fn rewrite_queue(stmts: &mut Vec<Stmt>, q: &str, head: &str) {
    let var = |n: &str, line: usize| Expr::Var(n.to_string(), line);
    let bin = |op: BinOp, a: Expr, b: Expr, line: usize| Expr::Binary {
        op,
        left: Box::new(a),
        right: Box::new(b),
        line,
    };
    let len_q = |line: usize| Expr::Call {
        name: "len".to_string(),
        args: vec![var(q, line)],
        line,
    };
    let is_q = |e: &Expr| matches!(e, Expr::Var(v, _) if v == q);
    let test = |cond: &mut Expr| {
        let line = 0;
        if is_q(cond) {
            *cond = bin(BinOp::Gt, len_q(line), var(head, line), line);
        } else if matches!(cond, Expr::Unary { op: UnaryOp::Not, expr, .. } if is_q(expr)) {
            *cond = bin(BinOp::Le, len_q(line), var(head, line), line);
        }
    };
    let old = std::mem::take(stmts);
    for mut s in old {
        let line = s.line();
        // `x = q.pop(0)` / `q.pop(0)`.
        let popped = match &s {
            Stmt::Let { value, .. }
            | Stmt::Assign { value, .. }
            | Stmt::Expr { expr: value, .. } => front_pop_in(value) == Some(q),
            _ => false,
        };
        if popped {
            // An empty queue: the error `pop(0)` of an empty list gives.
            stmts.push(Stmt::If {
                cond: bin(BinOp::Ge, var(head, line), len_q(line), line),
                then_body: vec![Stmt::Expr {
                    expr: Expr::MethodCall {
                        target: Box::new(Expr::ListLit(Vec::new(), line)),
                        method: "pop".to_string(),
                        args: vec![Expr::IntLit(0, line)],
                        line,
                    },
                    line,
                }],
                else_body: Vec::new(),
                line,
            });
            let first = Expr::Index {
                target: Box::new(var(q, line)),
                index: Box::new(var(head, line)),
                line,
            };
            // `x, y = q.pop(0)` keeps its unpacking around the first item.
            let first = match &s {
                Stmt::Let {
                    value: Expr::Call { name, args, line },
                    ..
                }
                | Stmt::Assign {
                    value: Expr::Call { name, args, line },
                    ..
                } if name == stdlib::UNPACK_FN => {
                    let mut args = args.clone();
                    args[0] = first;
                    Expr::Call {
                        name: name.clone(),
                        args,
                        line: *line,
                    }
                }
                _ => first,
            };
            match s {
                Stmt::Let { name, ty, .. } => stmts.push(Stmt::Let {
                    name,
                    ty,
                    value: first,
                    line,
                }),
                Stmt::Assign { name, .. } => stmts.push(Stmt::Assign {
                    name,
                    value: first,
                    line,
                }),
                _ => {}
            }
            stmts.push(Stmt::Assign {
                name: head.to_string(),
                value: bin(BinOp::Add, var(head, line), Expr::IntLit(1, line), line),
                line,
            });
            stmts.push(Stmt::If {
                cond: bin(
                    BinOp::And,
                    bin(BinOp::Ge, var(head, line), Expr::IntLit(64, line), line),
                    bin(
                        BinOp::Gt,
                        bin(BinOp::Add, var(head, line), var(head, line), line),
                        len_q(line),
                        line,
                    ),
                    line,
                ),
                then_body: vec![
                    Stmt::Assign {
                        name: q.to_string(),
                        value: Expr::MethodCall {
                            target: Box::new(var(q, line)),
                            method: "slice".to_string(),
                            args: vec![var(head, line), Expr::UnitLit(line)],
                            line,
                        },
                        line,
                    },
                    Stmt::Assign {
                        name: head.to_string(),
                        value: Expr::IntLit(0, line),
                        line,
                    },
                ],
                else_body: Vec::new(),
                line,
            });
            continue;
        }
        // `len(q)` and `q[0]` wherever they stand.
        let fix = &mut |e: &mut Expr| match e {
            Expr::Call { name, args, line }
                if name == "len" && matches!(args.as_slice(), [Expr::Var(v, _)] if v == q) =>
            {
                let line = *line;
                *e = bin(BinOp::Sub, len_q(line), var(head, line), line);
            }
            Expr::Index {
                target,
                index,
                line,
            } if matches!(&**target, Expr::Var(v, _) if v == q)
                && matches!(**index, Expr::IntLit(0, _)) =>
            {
                **index = var(head, *line);
            }
            _ => {}
        };
        let given = matches!(&s, Stmt::Let { name, .. } | Stmt::Assign { name, .. } if name == q);
        match &mut s {
            Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                // The test's own `len(q)` is the new one: it is written after the walk.
                walk_expr(cond, fix);
                test(cond);
                rewrite_queue(then_body, q, head);
                rewrite_queue(else_body, q, head);
            }
            Stmt::While { cond, body, .. } => {
                walk_expr(cond, fix);
                test(cond);
                rewrite_queue(body, q, head);
            }
            Stmt::For { iter, body, .. } => {
                walk_expr(iter, fix);
                rewrite_queue(body, q, head);
            }
            Stmt::Try { body, handler, .. } => {
                rewrite_queue(body, q, head);
                rewrite_queue(handler, q, head);
            }
            other => walk_stmts(std::slice::from_mut(other), fix),
        }
        stmts.push(s);
        // A new value of the queue starts at its first item.
        if given {
            stmts.push(Stmt::Assign {
                name: head.to_string(),
                value: Expr::IntLit(0, line),
                line,
            });
        }
    }
}

/// Weaves every contract and loop line of a program that still holds its marker calls (the
/// form [`set_marks_kept`] gives) into run-time checks, as the last passes of [`run`] do: the
/// program can run afterwards. Used to run a body `ahsare prove --faults` has changed.
pub(crate) fn weave(program: &mut Program) {
    let none = crate::prove_report::ProvedLines::default();
    weave_loop_lines(program, true, &none);
    weave_contracts(program, &none);
    if STEPS_COUNTED.with(std::cell::Cell::get) {
        count_steps(program);
    }
}

/// Name of the marker call the parser leaves for a `requires` / `gerektirir` line
/// (`Call{REQUIRES_MARK, [condition, text]}`, a statement at the top of a function body);
/// [`weave_contracts`] turns it into the check.
pub(crate) const REQUIRES_MARK: &str = "__requires";
/// The same for an `ensures` / `sağlar` line.
pub(crate) const ENSURES_MARK: &str = "__ensures";
/// Prefix of the functions that evaluate `example` lines.
pub(crate) const EXAMPLE_FN_PREFIX: &str = "__example_";
/// Prefix of the function that tells whether arguments meet every `requires` line of a
/// function (`__pre_f(args)`); `ahsare test` asks it before it calls `f` with made-up input.
pub(crate) const PRE_FN_PREFIX: &str = "__pre_";
/// Most names a contract message shows with their values.
const CONTRACT_NAMES_SHOWN: usize = 6;

thread_local! {
    /// Whether contract lines are left out of the programs parsed on this thread
    /// (`ahsare run --no-contracts`).
    static CONTRACTS_OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Chooses whether the programs parsed on this thread from now on check their contract
/// lines (they do unless this is called with `false`).
pub fn set_contracts_checked(checked: bool) {
    CONTRACTS_OFF.with(|off| off.set(!checked));
}

thread_local! {
    /// Whether the marker calls of contract and loop lines are left where the parser put
    /// them, with nothing woven in (the form `ahsare prove` reads).
    static MARKS_KEPT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Whether the lines `ahsare prove` can prove are left out of the run-time checks.
    static PROVED_SKIPPED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Chooses whether the programs parsed on this thread from now on keep the marker calls of
/// their contract and loop lines instead of the checks. Such a program is for
/// [`crate::prove`] only: it does not pass the checker and cannot run.
pub(crate) fn set_marks_kept(kept: bool) {
    MARKS_KEPT.with(|k| k.set(kept));
}

thread_local! {
    /// The proved lines of the next program, when a caller kept them from an earlier run.
    static PROVED_KNOWN: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
    /// The proved lines worked out for the program parsed last, for a caller to keep.
    static PROVED_FOUND: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// Gives the proved lines of the programs parsed on this thread from now on, as
/// [`take_proved_found`] returned them for the same source text, so they are not worked out
/// again; `None` takes them back. Only read while [`set_proved_skipped`] is on. The text is
/// trusted: lines it names lose their run-time check.
pub fn set_proved_known(lines: Option<String>) {
    PROVED_KNOWN.with(|k| *k.borrow_mut() = lines);
}

/// The proved lines worked out for the program parsed last on this thread, once.
pub fn take_proved_found() -> Option<String> {
    PROVED_FOUND.with(|f| f.borrow_mut().take())
}

/// Chooses whether the programs parsed on this thread from now on leave out the run-time
/// check of every contract and loop line that is proved to hold (see `docs/DESIGN_V15.md`).
/// A line that is not proved keeps its check, so a program behaves the same either way.
pub fn set_proved_skipped(skipped: bool) {
    PROVED_SKIPPED.with(|p| p.set(skipped));
}

thread_local! {
    /// Whether the programs parsed on this thread count their steps (`ahsare test`).
    static STEPS_COUNTED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Chooses whether the programs parsed on this thread from now on take one step from the
/// budget of [`stdlib::FUEL_FN`] at every function entry and loop pass.
pub(crate) fn set_steps_counted(counted: bool) {
    STEPS_COUNTED.with(|c| c.set(counted));
}

/// Whether the compiler made this function: the program did not write it, so it is never the
/// entry function and no report lists it.
pub(crate) fn generated_fn(name: &str) -> bool {
    name.starts_with(EXAMPLE_FN_PREFIX) || name.starts_with(PRE_FN_PREFIX)
}

/// Whether a function is a method or a lifted `else` branch: neither is called by name.
pub(crate) fn hidden_fn(name: &str) -> bool {
    name.starts_with("__m_") || name.starts_with(FALLBACK_FN_PREFIX)
}

/// The checks of a function's `requires` lines, as statements for the top of its body.
/// `blamed` is false where there is no caller to point at.
pub(crate) fn requires_checks(contract: &FnContract, shown_name: &str, blamed: bool) -> Vec<Stmt> {
    contract
        .requires
        .iter()
        .map(|r| {
            let head = format!(
                "{}: `{shown_name}` requires {} (line {})",
                crate::error::REQUIRES_FAILED,
                r.text,
                r.line
            );
            let shown = names_read(&r.cond, &r.text)
                .into_iter()
                .map(|n| (n.clone(), Expr::Var(n, r.line)))
                .collect();
            let blame = if blamed { r.line } else { 0 };
            contract_check(r.cond.clone(), head, blame, shown, r.line)
        })
        .collect()
}

/// Weaves the step counter of `ahsare test` into every function, loop body and
/// comprehension.
fn count_steps(program: &mut Program) {
    let step = |line: usize| Stmt::Expr {
        expr: Expr::Call {
            name: stdlib::FUEL_FN.to_string(),
            args: Vec::new(),
            line,
        },
        line,
    };
    walk_program_stmts(program, &mut |s| {
        if let Stmt::While { body, line, .. } | Stmt::For { body, line, .. } = s {
            body.insert(0, step(*line));
        }
    });
    for f in &mut program.functions {
        f.body.insert(0, step(f.line));
    }
    // A comprehension is a loop too: `all([.. for j in 0..n])` in a contract line walks a
    // whole list on every call. Each item it looks at is a step (the counter answers `true`).
    walk_program_exprs(program, &mut |e| {
        if let Expr::ListComp { cond, line, .. } = e {
            let line = *line;
            let counted = Expr::Call {
                name: stdlib::FUEL_FN.to_string(),
                args: Vec::new(),
                line,
            };
            *cond = Some(Box::new(match cond.take() {
                Some(c) => Expr::Binary {
                    op: BinOp::And,
                    left: Box::new(counted),
                    right: c,
                    line,
                },
                None => counted,
            }));
        }
    });
}

/// A function as a message names it: a method is `Model.method`.
fn shown_fn_name(name: &str, models: &[ModelDecl]) -> String {
    if let Some(rest) = name.strip_prefix("__m_") {
        for m in models {
            if let Some(method) = rest
                .strip_prefix(m.name.as_str())
                .and_then(|r| r.strip_prefix('_'))
            {
                return format!("{}.{method}", m.name);
            }
        }
    }
    name.to_string()
}

/// The names `cond` reads, in the order `text` mentions them.
fn names_read(cond: &Expr, text: &str) -> Vec<String> {
    let mut free = BTreeSet::new();
    collect_free_vars(cond, &HashSet::new(), &mut free);
    let mut names: Vec<String> = free.into_iter().collect();
    names.sort_by_key(|n| text.find(n.as_str()).unwrap_or(usize::MAX));
    names.truncate(CONTRACT_NAMES_SHOWN);
    names
}

/// Name of the local that says whether a function was entered with arguments of the kinds
/// its parameters declare (see [`crate::prove_report::ProvedLines::guards`]).
pub(crate) const TRUSTED_NAME: &str = "__trusted";

/// `__trusted = type(a) == "Int" and __int_list(xs) ...`, for the parameters of a function
/// with guarded lines.
fn trust_test(params: &[(String, String)], line: usize) -> Stmt {
    let is = |value: Expr, kind: &str| Expr::Binary {
        op: BinOp::Eq,
        left: Box::new(Expr::Call {
            name: "type".to_string(),
            args: vec![value],
            line,
        }),
        right: Box::new(Expr::StrLit(kind.to_string(), line)),
        line,
    };
    let mut test = Expr::BoolLit(true, line);
    for (name, kind) in params {
        let var = Expr::Var(name.clone(), line);
        let mut parts = Vec::new();
        match kind.as_str() {
            "Int" => parts.push(is(var, "Int")),
            "Bool" => parts.push(is(var, "Bool")),
            "String" => parts.push(is(var, "String")),
            "List" => parts.push(is(var, "List")),
            "List[Int]" => parts.push(Expr::Call {
                name: stdlib::INT_LIST_FN.to_string(),
                args: vec![var],
                line,
            }),
            _ => {}
        }
        for part in parts {
            test = match test {
                Expr::BoolLit(true, _) => part,
                other => Expr::Binary {
                    op: BinOp::And,
                    left: Box::new(other),
                    right: Box::new(part),
                    line,
                },
            };
        }
    }
    Stmt::Let {
        name: TRUSTED_NAME.to_string(),
        ty: None,
        value: test,
        line,
    }
}

/// Weaves a program with guarded lines (see [`crate::prove_report::ProvedLines::guards`]) so
/// that every function with such lines has two bodies: one with the guarded lines left out,
/// taken when [`trust_test`] says the function was entered with the kinds its parameters
/// declare, and one with every unproved line checked. The first is the body `--no-contracts`
/// would give for those lines, so a loop in it runs as fast as a loop without lines.
fn weave_two_ways(program: &mut Program, proved: &crate::prove_report::ProvedLines) {
    let mut checked_view = proved.clone();
    checked_view.guarded_ensures.clear();
    checked_view.guarded_loops.clear();
    checked_view.guards.clear();
    let mut plain_view = checked_view.clone();
    plain_view
        .ensures
        .extend(proved.guarded_ensures.iter().cloned());
    plain_view
        .loops
        .extend(proved.guarded_loops.iter().copied());
    let mut plain = program.clone();
    weave_loop_lines(program, true, &checked_view);
    weave_contracts(program, &checked_view);
    weave_loop_lines(&mut plain, true, &plain_view);
    weave_contracts(&mut plain, &plain_view);
    let mut plain_bodies: HashMap<String, Vec<Stmt>> = plain
        .functions
        .into_iter()
        .filter(|f| proved.guards.contains_key(&f.name))
        .map(|f| (f.name, f.body))
        .collect();
    for f in &mut program.functions {
        let (Some(params), Some(fast)) = (proved.guards.get(&f.name), plain_bodies.remove(&f.name))
        else {
            continue;
        };
        let checked_body = std::mem::take(&mut f.body);
        f.body = vec![
            trust_test(params, f.line),
            Stmt::If {
                cond: Expr::Var(TRUSTED_NAME.to_string(), f.line),
                then_body: fast,
                else_body: checked_body,
                line: f.line,
            },
        ];
    }
}

/// `if not cond: __contract(head, line, [names], [values])`.
fn contract_check(
    cond: Expr,
    head: String,
    blame: usize,
    shown: Vec<(String, Expr)>,
    line: usize,
) -> Stmt {
    let (names, values): (Vec<Expr>, Vec<Expr>) = shown
        .into_iter()
        .map(|(n, v)| (Expr::StrLit(n, line), v))
        .unzip();
    Stmt::If {
        cond: Expr::Unary {
            op: UnaryOp::Not,
            expr: Box::new(cond),
            line,
        },
        then_body: vec![Stmt::Expr {
            expr: Expr::Call {
                name: stdlib::CONTRACT_FN.to_string(),
                args: vec![
                    Expr::StrLit(head, line),
                    Expr::IntLit(blame as i64, line),
                    Expr::ListLit(names, line),
                    Expr::ListLit(values, line),
                ],
                line,
            },
            line,
        }],
        else_body: Vec::new(),
        line,
    }
}

/// The text inside the `n`-th `old(` / `eski(` of an `ensures` line, with the call around it.
fn old_text(text: &str, n: usize) -> Option<String> {
    let mut starts: Vec<usize> = Vec::new();
    for word in ["old(", "eski("] {
        let mut from = 0;
        while let Some(at) = text[from..].find(word) {
            let at = from + at;
            let alone = text[..at]
                .chars()
                .next_back()
                .is_none_or(|c| !(c.is_alphanumeric() || c == '_'));
            if alone {
                starts.push(at);
            }
            from = at + word.len();
        }
    }
    starts.sort_unstable();
    let at = *starts.get(n)?;
    let mut depth = 0usize;
    for (i, c) in text[at..].char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(text[at..at + i + 1].to_string());
                }
            }
            _ => {}
        }
    }
    None
}

/// One `ensures` line, ready to be checked wherever the function ends.
struct Guarantee {
    /// The condition; it reads the returned value as [`RESULT_SLOT`] and entry values as
    /// hidden names.
    cond: Expr,
    head: String,
    /// What the message shows: the name as written, and the hidden name that holds it.
    shown: Vec<(String, String)>,
}

/// Stands for the returned value in a prepared guarantee, until an exit names its own.
const RESULT_SLOT: &str = "__result";

struct Exits<'a> {
    guarantees: &'a [Guarantee],
    count: usize,
    fn_line: usize,
}

impl Exits<'_> {
    /// The statements of one way out: the value is kept, every guarantee is checked, and the
    /// function ends as it did (`ends` builds the last statement from the kept value).
    fn leave(
        &mut self,
        value: Option<Expr>,
        line: usize,
        ends: Option<fn(Expr, usize) -> Stmt>,
    ) -> Vec<Stmt> {
        self.count += 1;
        let slot = format!("{RESULT_SLOT}_{}", self.count);
        let mut out = vec![Stmt::Let {
            name: slot.clone(),
            ty: None,
            value: value.unwrap_or(Expr::UnitLit(line)),
            line,
        }];
        for g in self.guarantees {
            let mut cond = g.cond.clone();
            walk_expr(&mut cond, &mut |e| {
                if matches!(e, Expr::Var(n, _) if n == RESULT_SLOT) {
                    *e = Expr::Var(slot.clone(), line);
                }
            });
            let shown = g
                .shown
                .iter()
                .map(|(name, hidden)| {
                    let hidden = if hidden == RESULT_SLOT { &slot } else { hidden };
                    (name.clone(), Expr::Var(hidden.clone(), line))
                })
                .collect();
            out.push(contract_check(cond, g.head.clone(), 0, shown, line));
        }
        if let Some(ends) = ends {
            out.push(ends(Expr::Var(slot, line), line));
        }
        out
    }

    /// Weaves the guarantees into every way out of `stmts`. `tail`: the block ends the
    /// function, so its last expression is the returned value and running off its end
    /// returns nothing.
    fn weave(&mut self, stmts: &mut Vec<Stmt>, tail: bool) {
        let mut i = 0;
        while i < stmts.len() {
            let last = i + 1 == stmts.len();
            let replaced = match &mut stmts[i] {
                Stmt::Return { value, line } => {
                    let line = *line;
                    Some(match value.take() {
                        Some(v) => self.leave(
                            Some(v),
                            line,
                            Some(|v, line| Stmt::Return {
                                value: Some(v),
                                line,
                            }),
                        ),
                        None => self.leave(
                            None,
                            line,
                            Some(|_, line| Stmt::Return { value: None, line }),
                        ),
                    })
                }
                Stmt::Expr { expr, line }
                    if tail && last && !matches!(expr, Expr::Print { .. }) =>
                {
                    let line = *line;
                    let value = std::mem::replace(expr, Expr::UnitLit(line));
                    Some(self.leave(
                        Some(value),
                        line,
                        Some(|v, line| Stmt::Expr { expr: v, line }),
                    ))
                }
                Stmt::If {
                    then_body,
                    else_body,
                    ..
                } => {
                    self.weave(then_body, tail && last);
                    self.weave(else_body, tail && last);
                    None
                }
                Stmt::Try { body, handler, .. } => {
                    self.weave(body, tail && last);
                    self.weave(handler, tail && last);
                    None
                }
                Stmt::While { body, .. } | Stmt::For { body, .. } => {
                    self.weave(body, false);
                    None
                }
                _ => None,
            };
            match replaced {
                Some(new) => {
                    let n = new.len();
                    stmts.splice(i..=i, new);
                    i += n;
                }
                None => i += 1,
            }
        }
        if !tail {
            return;
        }
        // Running off the end of the block returns nothing.
        let ended = match stmts.last() {
            Some(Stmt::Return { .. } | Stmt::Raise { .. } | Stmt::If { .. } | Stmt::Try { .. }) => {
                true
            }
            Some(Stmt::Expr {
                expr: Expr::Var(name, _),
                ..
            }) => name.starts_with(RESULT_SLOT),
            _ => false,
        };
        if !ended {
            let line = stmts.last().map_or(self.fn_line, Stmt::line);
            let checks = self.leave(None, line, None);
            stmts.extend(checks);
        }
    }
}

/// Whether `stmts` leave the loop they are the body of with a `break` (one of this loop, not
/// of a loop inside it).
fn has_own_break(stmts: &[Stmt]) -> bool {
    stmts.iter().any(|s| match s {
        Stmt::Break { .. } => true,
        Stmt::If {
            then_body,
            else_body,
            ..
        } => has_own_break(then_body) || has_own_break(else_body),
        Stmt::Try { body, handler, .. } => has_own_break(body) || has_own_break(handler),
        _ => false,
    })
}

/// Sets `flag` before every `break` of the loop `stmts` are the body of.
fn flag_own_breaks(stmts: &mut Vec<Stmt>, flag: &str) {
    let mut i = 0;
    while i < stmts.len() {
        match &mut stmts[i] {
            Stmt::Break { line } => {
                let line = *line;
                stmts.insert(
                    i,
                    Stmt::Assign {
                        name: flag.to_string(),
                        value: Expr::BoolLit(true, line),
                        line,
                    },
                );
                i += 1;
            }
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                flag_own_breaks(then_body, flag);
                flag_own_breaks(else_body, flag);
            }
            Stmt::Try { body, handler, .. } => {
                flag_own_breaks(body, flag);
                flag_own_breaks(handler, flag);
            }
            _ => {}
        }
        i += 1;
    }
}

/// Whether `e` reads the name `var`.
fn reads_name(e: &Expr, var: &str) -> bool {
    let mut free = BTreeSet::new();
    collect_free_vars(e, &HashSet::new(), &mut free);
    free.contains(var)
}

/// The loop lines of one loop, turned into checks.
struct LoopLines<'a> {
    proved: &'a crate::prove_report::ProvedLines,
    count: usize,
}

impl LoopLines<'_> {
    /// Weaves the lines of every loop in `stmts`, innermost first. With `checked` false the
    /// lines are only taken out.
    fn weave(&mut self, stmts: &mut Vec<Stmt>, checked: bool) {
        let mut i = 0;
        while i < stmts.len() {
            match &mut stmts[i] {
                Stmt::If {
                    then_body,
                    else_body,
                    ..
                } => {
                    self.weave(then_body, checked);
                    self.weave(else_body, checked);
                }
                Stmt::Try { body, handler, .. } => {
                    self.weave(body, checked);
                    self.weave(handler, checked);
                }
                Stmt::While { body, .. } | Stmt::For { body, .. } => {
                    self.weave(body, checked);
                }
                _ => {}
            }
            let marked = |s: &Stmt| {
                matches!(s, Stmt::Expr { expr: Expr::Call { name, .. }, .. }
                    if name == crate::prove::INVARIANT_MARK || name == crate::prove::DECREASES_MARK)
            };
            let has_lines = match &stmts[i] {
                Stmt::While { body, .. } | Stmt::For { body, .. } => {
                    body.first().is_some_and(marked)
                }
                _ => false,
            };
            if !has_lines {
                i += 1;
                continue;
            }
            let (before, after) = self.one(&mut stmts[i], checked);
            let (b, a) = (before.len(), after.len());
            stmts.splice(i..i, before);
            let at = i + b + 1;
            stmts.splice(at..at, after);
            i = at + a;
        }
    }

    /// Takes the lines out of one loop and puts their checks in; returns the statements
    /// that go before and after the loop.
    fn one(&mut self, lp: &mut Stmt, checked: bool) -> (Vec<Stmt>, Vec<Stmt>) {
        let loop_line = lp.line();
        let (Stmt::While { body, .. } | Stmt::For { body, .. }) = lp else {
            return (Vec::new(), Vec::new());
        };
        let mut invariants: Vec<ContractLine> = Vec::new();
        let mut measures: Vec<ContractLine> = Vec::new();
        let mut rest = Vec::with_capacity(body.len());
        let mut at_head = true;
        for s in std::mem::take(body) {
            match s {
                Stmt::Expr {
                    expr: Expr::Call { name, mut args, .. },
                    line,
                } if at_head
                    && (name == crate::prove::INVARIANT_MARK
                        || name == crate::prove::DECREASES_MARK) =>
                {
                    let text = match args.pop() {
                        Some(Expr::StrLit(text, _)) => text,
                        _ => String::new(),
                    };
                    let cond = args.pop().unwrap_or(Expr::BoolLit(true, line));
                    let entry = ContractLine { cond, text, line };
                    if name == crate::prove::INVARIANT_MARK {
                        invariants.push(entry);
                    } else {
                        measures.push(entry);
                    }
                }
                other => {
                    at_head = false;
                    rest.push(other);
                }
            }
        }
        *body = rest;
        if !checked {
            return (Vec::new(), Vec::new());
        }
        invariants.retain(|l| !self.proved.loops.contains(&l.line));
        measures.retain(|l| !self.proved.loops.contains(&l.line));
        if invariants.is_empty() && measures.is_empty() {
            return (Vec::new(), Vec::new());
        }
        self.count += 1;
        let n = self.count;
        let var = |name: String, line: usize| Expr::Var(name, line);
        let check = |l: &ContractLine, cond: Expr, shown: Vec<(String, Expr)>| {
            let head = format!(
                "{}: the loop on line {loop_line} keeps {} (line {})",
                crate::error::INVARIANT_FAILED,
                l.text,
                l.line
            );
            contract_check(cond, head, 0, shown, l.line)
        };
        let shown_of = |l: &ContractLine| -> Vec<(String, Expr)> {
            names_read(&l.cond, &l.text)
                .into_iter()
                .map(|name| (name.clone(), Expr::Var(name, l.line)))
                .collect()
        };
        let mut before = Vec::new();
        let mut head: Vec<Stmt> = Vec::new();
        let mut after_checks: Vec<Stmt> = Vec::new();
        // The loop variable, and the value it has where the loop ends.
        let mut loop_var: Option<(String, Option<Expr>)> = None;
        if let Stmt::For { var: v, iter, .. } = lp {
            let exit = match iter {
                Expr::Range { start, .. } if !invariants.is_empty() => {
                    // `for i in a..b`: where the loop ends `i` is one past the last pass,
                    // or `a` when there was none.
                    let line = loop_line;
                    let lo = format!("__loop_from_{n}");
                    let last = format!("__loop_next_{n}");
                    before.push(Stmt::Let {
                        name: lo.clone(),
                        ty: None,
                        value: std::mem::replace(&mut **start, var(lo.clone(), line)),
                        line,
                    });
                    before.push(Stmt::Let {
                        name: last.clone(),
                        ty: None,
                        value: var(lo, line),
                        line,
                    });
                    head.push(Stmt::Assign {
                        name: last.clone(),
                        value: Expr::Binary {
                            op: BinOp::Add,
                            left: Box::new(var(v.clone(), line)),
                            right: Box::new(Expr::IntLit(1, line)),
                            line,
                        },
                        line,
                    });
                    Some(var(last, line))
                }
                _ => None,
            };
            loop_var = Some((v.clone(), exit));
        }
        for l in &invariants {
            head.push(check(l, l.cond.clone(), shown_of(l)));
            // Where the loop ends the line is checked once more, with the loop variable at
            // its last value; a line about the element of a `for x in list` loop has no
            // meaning there.
            match &loop_var {
                None => after_checks.push(check(l, l.cond.clone(), shown_of(l))),
                Some((v, exit)) => {
                    if !reads_name(&l.cond, v) {
                        after_checks.push(check(l, l.cond.clone(), shown_of(l)));
                    } else if let Some(exit) = exit {
                        let mut cond = l.cond.clone();
                        walk_expr(&mut cond, &mut |e| {
                            if matches!(e, Expr::Var(name, _) if name == v) {
                                *e = exit.clone();
                            }
                        });
                        let shown = shown_of(l)
                            .into_iter()
                            .map(|(name, value)| {
                                if name == *v {
                                    (name, exit.clone())
                                } else {
                                    (name, value)
                                }
                            })
                            .collect();
                        after_checks.push(check(l, cond, shown));
                    }
                }
            }
        }
        for (j, m) in measures.iter().enumerate() {
            let line = m.line;
            let first = format!("__loop_first_{n}_{j}");
            let prev = format!("__loop_before_{n}_{j}");
            let now = format!("__loop_now_{n}_{j}");
            before.push(Stmt::Let {
                name: first.clone(),
                ty: None,
                value: Expr::BoolLit(true, line),
                line,
            });
            before.push(Stmt::Let {
                name: prev.clone(),
                ty: None,
                value: Expr::IntLit(0, line),
                line,
            });
            head.push(Stmt::Let {
                name: now.clone(),
                ty: None,
                value: m.cond.clone(),
                line,
            });
            let fail = |what: &str| {
                format!(
                    "{}: the loop on line {loop_line} has `decreases {}` (line {}), and that amount {what}",
                    crate::error::DECREASES_FAILED,
                    m.text,
                    m.line
                )
            };
            let cmp = |op: BinOp, l: Expr, r: Expr| Expr::Binary {
                op,
                left: Box::new(l),
                right: Box::new(r),
                line,
            };
            head.push(contract_check(
                cmp(BinOp::Ge, var(now.clone(), line), Expr::IntLit(0, line)),
                fail("is below zero at the start of a pass"),
                0,
                vec![(m.text.clone(), var(now.clone(), line))],
                line,
            ));
            head.push(contract_check(
                cmp(
                    BinOp::Or,
                    var(first.clone(), line),
                    cmp(BinOp::Lt, var(now.clone(), line), var(prev.clone(), line)),
                ),
                fail("did not get smaller in the last pass"),
                0,
                vec![
                    ("before the pass".to_string(), var(prev.clone(), line)),
                    ("after it".to_string(), var(now.clone(), line)),
                ],
                line,
            ));
            head.push(Stmt::Assign {
                name: prev,
                value: var(now, line),
                line,
            });
            head.push(Stmt::Assign {
                name: first,
                value: Expr::BoolLit(false, line),
                line,
            });
        }
        let (Stmt::While { body, .. } | Stmt::For { body, .. }) = lp else {
            return (before, Vec::new());
        };
        let mut after = Vec::new();
        if !after_checks.is_empty() {
            if has_own_break(body) {
                let flag = format!("__loop_left_{n}");
                before.push(Stmt::Let {
                    name: flag.clone(),
                    ty: None,
                    value: Expr::BoolLit(false, loop_line),
                    line: loop_line,
                });
                flag_own_breaks(body, &flag);
                after.push(Stmt::If {
                    cond: Expr::Unary {
                        op: UnaryOp::Not,
                        expr: Box::new(var(flag, loop_line)),
                        line: loop_line,
                    },
                    then_body: after_checks,
                    else_body: Vec::new(),
                    line: loop_line,
                });
            } else {
                after = after_checks;
            }
        }
        head.append(body);
        *body = head;
        (before, after)
    }
}

/// Takes the `invariant` / `decreases` lines out of every loop and, unless checks are off
/// or the line is proved, weaves in their checks: an `invariant` line is tested at the start
/// of every pass and where the loop ends without `break`; a `decreases` amount must be 0 or
/// more at the start of a pass and smaller than at the start of the pass before.
fn weave_loop_lines(
    program: &mut Program,
    checked: bool,
    proved: &crate::prove_report::ProvedLines,
) {
    let mut lines = LoopLines { proved, count: 0 };
    for f in &mut program.functions {
        lines.weave(&mut f.body, checked);
    }
    for r in &mut program.routes {
        lines.weave(&mut r.body, checked);
    }
    lines.weave(&mut program.top_stmts, checked);
}

/// Turns the contract lines of every function into checks: a `requires` line is tested when
/// the function is entered, an `ensures` line wherever it ends (`result` is the value it
/// returns, `old(x)` the value `x` had on entry). A failed check calls
/// [`stdlib::CONTRACT_FN`], whose error no handler takes. With checks switched off the lines
/// are dropped. Either way the lines are recorded in [`Program::contracts`].
fn weave_contracts(program: &mut Program, proved: &crate::prove_report::ProvedLines) {
    let checked = !CONTRACTS_OFF.with(std::cell::Cell::get);
    let mut contracts = Vec::new();
    let mut pre_fns = Vec::new();
    for f in &mut program.functions {
        let marked = |s: &Stmt| {
            matches!(s, Stmt::Expr { expr: Expr::Call { name, .. }, .. }
                if name == REQUIRES_MARK || name == ENSURES_MARK)
        };
        if !f.body.iter().any(marked) {
            continue;
        }
        let mut contract = FnContract {
            fn_name: f.name.clone(),
            requires: Vec::new(),
            ensures: Vec::new(),
        };
        let mut body = Vec::with_capacity(f.body.len());
        for s in std::mem::take(&mut f.body) {
            match s {
                Stmt::Expr {
                    expr: Expr::Call { name, mut args, .. },
                    line,
                } if name == REQUIRES_MARK || name == ENSURES_MARK => {
                    let text = match args.pop() {
                        Some(Expr::StrLit(text, _)) => text,
                        _ => String::new(),
                    };
                    let cond = args.pop().unwrap_or(Expr::BoolLit(true, line));
                    let entry = ContractLine { cond, text, line };
                    if name == REQUIRES_MARK {
                        contract.requires.push(entry);
                    } else {
                        contract.ensures.push(entry);
                    }
                }
                other => body.push(other),
            }
        }
        f.body = body;
        if !checked {
            contracts.push(contract);
            continue;
        }
        let shown_name = shown_fn_name(&f.name, &program.models);
        // A line that is proved to hold needs no check when the program runs.
        let unproved = FnContract {
            fn_name: contract.fn_name.clone(),
            requires: contract
                .requires
                .iter()
                .filter(|r| !proved.requires.contains(&(f.name.clone(), r.line)))
                .cloned()
                .collect(),
            ensures: Vec::new(),
        };
        let mut entry: Vec<Stmt> = requires_checks(&unproved, &shown_name, true);
        let mut guarantees = Vec::new();
        let mut olds = 0usize;
        for g in &contract.ensures {
            if proved.ensures.contains(&(f.name.clone(), g.line)) {
                continue;
            }
            let mut cond = g.cond.clone();
            let mut hidden_names: Vec<(String, String)> = Vec::new();
            let mut result_word = None;
            let mut seen_here = 0usize;
            walk_expr(&mut cond, &mut |e| match e {
                Expr::Call { name, args, line }
                    if (name == "old" || name == "eski") && args.len() == 1 =>
                {
                    let line = *line;
                    olds += 1;
                    let hidden = format!("__old_{olds}");
                    let value = args.pop().unwrap_or(Expr::UnitLit(line));
                    let label =
                        old_text(&g.text, seen_here).unwrap_or_else(|| "old(..)".to_string());
                    seen_here += 1;
                    entry.push(Stmt::Let {
                        name: hidden.clone(),
                        ty: None,
                        value,
                        line: g.line,
                    });
                    hidden_names.push((hidden.clone(), label));
                    *e = Expr::Var(hidden, line);
                }
                Expr::Var(name, _) if name == "result" || name == "sonuç" => {
                    result_word = Some(name.clone());
                    *name = RESULT_SLOT.to_string();
                }
                _ => {}
            });
            if let Some(word) = result_word {
                hidden_names.push((RESULT_SLOT.to_string(), word));
            }
            // What the message shows, in the order the line mentions it.
            let mut free = BTreeSet::new();
            collect_free_vars(&cond, &HashSet::new(), &mut free);
            let mut shown: Vec<(String, String)> = free
                .into_iter()
                .map(|hidden| {
                    let name = hidden_names
                        .iter()
                        .find(|(h, _)| *h == hidden)
                        .map_or_else(|| hidden.clone(), |(_, label)| label.clone());
                    (name, hidden)
                })
                .collect();
            shown.sort_by_key(|(name, _)| g.text.find(name.as_str()).unwrap_or(usize::MAX));
            shown.truncate(CONTRACT_NAMES_SHOWN);
            guarantees.push(Guarantee {
                cond,
                head: format!(
                    "{}: `{shown_name}` ensures {} (line {})",
                    crate::error::ENSURES_FAILED,
                    g.text,
                    g.line
                ),
                shown,
            });
        }
        if !guarantees.is_empty() {
            Exits {
                guarantees: &guarantees,
                count: 0,
                fn_line: f.line,
            }
            .weave(&mut f.body, true);
        }
        entry.append(&mut f.body);
        f.body = entry;
        if !contract.requires.is_empty() && !hidden_fn(&f.name) {
            let line = f.line;
            let mut pre_body: Vec<Stmt> = contract
                .requires
                .iter()
                .map(|r| Stmt::If {
                    cond: Expr::Unary {
                        op: UnaryOp::Not,
                        expr: Box::new(r.cond.clone()),
                        line: r.line,
                    },
                    then_body: vec![Stmt::Return {
                        value: Some(Expr::BoolLit(false, r.line)),
                        line: r.line,
                    }],
                    else_body: Vec::new(),
                    line: r.line,
                })
                .collect();
            pre_body.push(Stmt::Return {
                value: Some(Expr::BoolLit(true, line)),
                line,
            });
            pre_fns.push(FnDecl {
                name: format!("{PRE_FN_PREFIX}{}", f.name),
                params: f.params.clone(),
                return_type: None,
                capabilities: f.capabilities,
                body: pre_body,
                line,
            });
        }
        contracts.push(contract);
    }
    program.functions.extend(pre_fns);
    program.contracts = contracts;
    if !checked {
        // `example` lines are for `ahsare test`; with the checks off nothing is left of them.
        program
            .functions
            .retain(|f| !f.name.starts_with(EXAMPLE_FN_PREFIX));
    }
}

/// Built-in functions whose result a call line shows (pure library functions). Effects are not
/// here: reading a file and printing it are separate decisions (`print(file_read(p))`).
const SHOWN_BUILTINS: &[&str] = &[
    "abs",
    "min",
    "max",
    "json_encode",
    "json_decode",
    "json_decode_exact",
];

/// Whether `stmts` contain a `return <value>` anywhere (nested blocks included).
fn returns_a_value(stmts: &[Stmt]) -> bool {
    stmts.iter().any(|s| match s {
        Stmt::Return { value, .. } => value.is_some(),
        Stmt::If {
            then_body,
            else_body,
            ..
        } => returns_a_value(then_body) || returns_a_value(else_body),
        Stmt::While { body, .. } | Stmt::For { body, .. } => returns_a_value(body),
        Stmt::Try { body, handler, .. } => returns_a_value(body) || returns_a_value(handler),
        _ => false,
    })
}

/// Functions whose run writes to standard output, directly (a `print` or a value line that
/// prints) or through a function they call. `returns` are the functions that return a value:
/// a value line calling one of them prints its result.
fn output_writers(program: &Program, returns: &HashSet<String>) -> HashSet<String> {
    struct Facts {
        direct: bool,
        callees: HashSet<String>,
        shown_calls: HashSet<String>,
    }
    let mut facts: HashMap<String, Facts> = HashMap::new();
    for func in &program.functions {
        let mut body = func.body.clone();
        let mut direct = false;
        let mut callees = HashSet::new();
        let mut shown_calls = HashSet::new();
        walk_stmts(&mut body, &mut |e| match e {
            Expr::Print { .. } => direct = true,
            Expr::Call { name, args, .. } if name == SHOW_MARK => match args.first() {
                Some(Expr::Call { name: inner, .. }) => {
                    shown_calls.insert(inner.clone());
                    if stdlib::is_stdlib_function(inner) || SHOWN_BUILTINS.contains(&inner.as_str())
                    {
                        direct = true;
                    }
                }
                Some(Expr::MethodCall { method, .. }) => {
                    if !stdlib::is_mutating_list_method(method) {
                        direct = true;
                    }
                }
                Some(_) => direct = true,
                None => {}
            },
            Expr::Call { name, .. } => {
                if matches!(name.as_str(), "print" | "yaz") {
                    direct = true;
                }
                callees.insert(name.clone());
            }
            _ => {}
        });
        facts.insert(
            func.name.clone(),
            Facts {
                direct,
                callees,
                shown_calls,
            },
        );
    }
    let mut writers: HashSet<String> = facts
        .iter()
        .filter(|(_, f)| f.direct)
        .map(|(n, _)| n.clone())
        .collect();
    loop {
        let more: Vec<String> = facts
            .iter()
            .filter(|(n, _)| !writers.contains(*n))
            .filter(|(_, f)| {
                f.callees.iter().any(|c| writers.contains(c))
                    || f.shown_calls.iter().any(|c| returns.contains(c))
            })
            .map(|(n, _)| n.clone())
            .collect();
        if more.is_empty() {
            return writers;
        }
        writers.extend(more);
    }
}

/// Decides for every value line whether it prints. Anything but a call does. So does a call of
/// a pure built-in function or method, or of a value function: one that returns a value
/// (`f(x) = value`, or a block with `return value`) and writes no output of its own. The
/// decision depends on the function's contract, not on the shape of its body, so a
/// behaviour-preserving refactor of the body (adding a local, splitting a line, an early
/// return) never changes what the calling line prints. A call of a procedure (no
/// `return value`, or one that prints), `print`, an effect (files, network, tables) or a list
/// mutation (`push`, `pop`, ...) runs without printing its result.
fn resolve_shows(program: &mut Program, value_dispatchers: &HashSet<String>) {
    let user_fns: HashSet<String> = program.functions.iter().map(|f| f.name.clone()).collect();
    let returns: HashSet<String> = program
        .functions
        .iter()
        .filter(|f| {
            if f.name.starts_with("__m_") {
                // Methods: value methods (`name(..) = value`) compute a value; block methods
                // return the updated record and their calls are assignments.
                matches!(f.body.as_slice(), [Stmt::Return { value: Some(_), .. }])
            } else {
                returns_a_value(&f.body)
            }
        })
        .map(|f| f.name.clone())
        .chain(value_dispatchers.iter().cloned())
        .collect();
    let writers = output_writers(program, &returns);
    let value_fns: HashSet<String> = returns.difference(&writers).cloned().collect();
    let decide = |stmt: &mut Stmt| {
        let Stmt::Expr { expr, line } = stmt else {
            return;
        };
        let Expr::Call { name, args, .. } = expr else {
            return;
        };
        if name != SHOW_MARK || args.len() != 1 {
            return;
        }
        let inner = args.pop().unwrap_or(Expr::UnitLit(*line));
        let shown = match &inner {
            Expr::Call { name, .. } if user_fns.contains(name) => value_fns.contains(name),
            Expr::Call { name, .. } => {
                name != stdlib::UNPACK_FN
                    && (stdlib::is_stdlib_function(name) || SHOWN_BUILTINS.contains(&name.as_str()))
            }
            Expr::MethodCall { method, .. } => !stdlib::is_mutating_list_method(method),
            _ => true,
        };
        *expr = if shown {
            Expr::Print {
                args: vec![inner],
                line: *line,
            }
        } else {
            inner
        };
    };
    walk_program_stmts(program, &mut { decide });
}

/// Applies `f` to every statement of the program (functions, routes and the script), outer
/// statements before the blocks they contain.
/// `s.add(v)` on a name whose kind the program does not settle (a parameter, say) is a call
/// of the prelude's `__py_set_add(s, v)`: a whole function call, with `s` lent to it and
/// given back, for one map write. The call as a statement on its own becomes the function's
/// body where it stands (docs/DESIGN_V177.md):
///
/// ```text
/// if __py_what(s) != "set":
///     raise "AttributeError: '" + __py_what(s) + "' object has no attribute 'add'"
/// s[v] = true
/// ```
///
/// with `v` first held in a hidden name when reading it twice could differ or cost (it is read
/// once either way: only the write reads it).
fn set_adds(program: &mut Program) {
    fn plain(e: &Expr) -> bool {
        match e {
            Expr::Var(..)
            | Expr::IntLit(..)
            | Expr::FloatLit(..)
            | Expr::StrLit(..)
            | Expr::BoolLit(..)
            | Expr::UnitLit(..) => true,
            Expr::ListLit(items, _) => items.iter().all(plain),
            _ => false,
        }
    }
    fn what(name: &str, line: usize) -> Expr {
        Expr::Call {
            name: crate::pyrt::WHAT_FN.to_string(),
            args: vec![Expr::Var(name.to_string(), line)],
            line,
        }
    }
    fn inline(s: &str, v: Expr, n: &mut usize, line: usize) -> Vec<Stmt> {
        let mut out = Vec::new();
        // The value comes first, as it does in the call.
        let v = if plain(&v) {
            v
        } else {
            *n += 1;
            let held = format!("__set_item_{n}");
            out.push(Stmt::Let {
                name: held.clone(),
                ty: None,
                value: v,
                line,
            });
            Expr::Var(held, line)
        };
        let text = |t: &str| Expr::StrLit(t.to_string(), line);
        let plus = |a: Expr, b: Expr| Expr::Binary {
            op: BinOp::Add,
            left: Box::new(a),
            right: Box::new(b),
            line,
        };
        let message = plus(
            plus(text("AttributeError: '"), what(s, line)),
            text("' object has no attribute 'add'"),
        );
        out.push(Stmt::If {
            cond: Expr::Binary {
                op: BinOp::Ne,
                left: Box::new(what(s, line)),
                right: Box::new(text("set")),
                line,
            },
            then_body: vec![Stmt::Raise {
                value: message,
                line,
            }],
            else_body: Vec::new(),
            line,
        });
        out.push(Stmt::IndexAssign {
            target: Expr::Var(s.to_string(), line),
            index: v,
            op: None,
            value: Expr::BoolLit(true, line),
            line,
        });
        out
    }
    fn walk(stmts: &mut Vec<Stmt>, n: &mut usize) {
        let mut at = 0;
        while at < stmts.len() {
            match &mut stmts[at] {
                Stmt::Expr {
                    expr: Expr::Call { name, args, .. },
                    line,
                } if name == "__py_set_add"
                    && args.len() == 2
                    && matches!(args[0], Expr::Var(..)) =>
                {
                    let line = *line;
                    let v = args.pop().unwrap_or(Expr::UnitLit(line));
                    let Some(Expr::Var(s, _)) = args.pop() else {
                        at += 1;
                        continue;
                    };
                    let made = inline(&s, v, n, line);
                    let k = made.len();
                    stmts.splice(at..=at, made);
                    at += k;
                    continue;
                }
                Stmt::If {
                    then_body,
                    else_body,
                    ..
                } => {
                    walk(then_body, n);
                    walk(else_body, n);
                }
                Stmt::While { body, .. } | Stmt::For { body, .. } => walk(body, n),
                Stmt::Try { body, handler, .. } => {
                    walk(body, n);
                    walk(handler, n);
                }
                _ => {}
            }
            at += 1;
        }
    }
    // Only the helper of a program read by Python's rules, the one written above (an Ahsare
    // program's helper keeps a set as a list of distinct values).
    let python_helper = program.functions.iter().any(|f| {
        f.name == "__py_set_add"
            && matches!(
                f.body.as_slice(),
                [Stmt::If { .. }, Stmt::IndexAssign { .. }]
            )
    });
    if !python_helper {
        return;
    }
    let mut n = 0;
    for func in &mut program.functions {
        if func.name != "__py_set_add" {
            walk(&mut func.body, &mut n);
        }
    }
    for r in &mut program.routes {
        walk(&mut r.body, &mut n);
    }
    walk(&mut program.top_stmts, &mut n);
}

pub(crate) fn walk_program_stmts(program: &mut Program, f: &mut dyn FnMut(&mut Stmt)) {
    fn walk(stmts: &mut [Stmt], f: &mut dyn FnMut(&mut Stmt)) {
        for s in stmts {
            f(s);
            match s {
                Stmt::If {
                    then_body,
                    else_body,
                    ..
                } => {
                    walk(then_body, f);
                    walk(else_body, f);
                }
                Stmt::While { body, .. } | Stmt::For { body, .. } => walk(body, f),
                Stmt::Try { body, handler, .. } => {
                    walk(body, f);
                    walk(handler, f);
                }
                _ => {}
            }
        }
    }
    for func in &mut program.functions {
        walk(&mut func.body, f);
    }
    for r in &mut program.routes {
        walk(&mut r.body, f);
    }
    walk(&mut program.top_stmts, f);
}

/// `for i, x in enumerate(items):` without the list of pairs: the loop walks `items` itself
/// and a hidden counter, set to 0 before the loop, gives `i`:
///
/// ```text
/// __enum_count_1 = 0
/// for __for_item_1 in items:
///     i = __enum_count_1
///     __enum_count_1 += 1
///     x = __for_item_1
///     ...
/// ```
///
/// `enumerate` walks a value as `for` does (`iteration_items`: list items, characters, map
/// keys, the same error for anything else), so the names take the same values in the same
/// order. Only the parser's own form of the loop is changed, and not in a program that has a
/// function of its own named `enumerate`.
/// `[f(x, y) for x, y in zip(xs, ys)]` (and `sum(... for x, y in zip(xs, ys))`) over two
/// names: when both hold lists, the comprehension walks the places up to the shorter one's
/// length and reads `xs[i]` and `ys[i]` where it read `x` and `y`, with no list of pairs
/// made (docs/DESIGN_V162.md). For anything else, the comprehension as it was written.
fn zip_comprehensions(program: &mut Program) {
    let own = program.functions.iter().any(|f| {
        matches!(
            f.name.as_str(),
            "zip" | "len" | "min" | "type" | "abs" | "max" | "int" | "float" | "round" | "pow"
        )
    });
    if own {
        return;
    }
    /// Whether an item could see a name of its own or change a list it walks: a nested
    /// comprehension or lambda, or any call but of a few built-ins that only read numbers.
    fn names_bound(e: &mut Expr, names: &[&str]) -> bool {
        const READS: &[&str] = &["abs", "min", "max", "len", "int", "float", "round", "pow"];
        let reads = |name: &str| {
            READS.contains(&name)
                || [
                    crate::pyrt::MOD_FN,
                    crate::pyrt::FDIV_FN,
                    crate::pyrt::STR_FN,
                    crate::habit_calls::FLOOR_DIV_FN,
                ]
                .contains(&name)
        };
        let mut found = false;
        walk_expr(e, &mut |x| match x {
            Expr::ListComp { vars, .. } if vars.iter().any(|v| names.contains(&v.as_str())) => {
                found = true;
            }
            Expr::Call { name, .. } if !reads(name) => found = true,
            Expr::MethodCall { .. } => found = true,
            _ => {}
        });
        found
    }
    fn put(e: &mut Expr, from: &str, to: &Expr) {
        walk_expr(e, &mut |x| {
            if matches!(x, Expr::Var(v, _) if v == from) {
                *x = to.clone();
            }
        });
    }
    let mut n = 0;
    walk_program_exprs(program, &mut |e| {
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
        let (Some(x), Some(y), 2) = (vars.first(), vars.get(1), vars.len()) else {
            return;
        };
        // The parser's `for x, y in ...` walks `__pairs(...)`.
        let iter = match &**iter {
            Expr::Call { name, args, .. } if name == stdlib::PAIRS_FN && args.len() == 1 => {
                &args[0]
            }
            other => other,
        };
        let Expr::Call { name, args, .. } = iter else {
            return;
        };
        let (Some(Expr::Var(xs, _)), Some(Expr::Var(ys, _)), 2) =
            (args.first(), args.get(1), args.len())
        else {
            return;
        };
        let (xs, ys) = (xs.clone(), ys.clone());
        let (x, y) = (x.clone(), y.clone());
        let (xs, ys, x, y) = (xs.as_str(), ys.as_str(), x.as_str(), y.as_str());
        if name != "zip" || x == y {
            return;
        }
        let bound = [x, y];
        if bound.contains(&xs) || bound.contains(&ys) {
            return;
        }
        let mut item2 = (**item).clone();
        let mut cond2 = cond.as_deref().cloned();
        if names_bound(&mut item2, &bound) || cond2.as_mut().is_some_and(|c| names_bound(c, &bound))
        {
            return;
        }
        n += 1;
        let at = format!("__zip_at_{n}");
        let index = |list: &str| Expr::Index {
            target: Box::new(Expr::Var(list.to_string(), line)),
            index: Box::new(Expr::Var(at.clone(), line)),
            line,
        };
        let (ix, iy) = (index(xs), index(ys));
        put(&mut item2, x, &ix);
        put(&mut item2, y, &iy);
        if let Some(c) = cond2.as_mut() {
            put(c, x, &ix);
            put(c, y, &iy);
        }
        let call = |name: &str, args: Vec<Expr>| Expr::Call {
            name: name.to_string(),
            args,
            line,
        };
        let len_of = |v: &str| call("len", vec![Expr::Var(v.to_string(), line)]);
        let is_list = |v: &str| Expr::Binary {
            op: BinOp::Eq,
            left: Box::new(call("type", vec![Expr::Var(v.to_string(), line)])),
            right: Box::new(Expr::StrLit("List".into(), line)),
            line,
        };
        let fast = Expr::ListComp {
            item: Box::new(item2),
            vars: vec![at.clone()],
            iter: Box::new(Expr::Range {
                start: Box::new(Expr::IntLit(0, line)),
                end: Box::new(call("min", vec![len_of(xs), len_of(ys)])),
                line,
            }),
            cond: cond2.map(Box::new),
            line,
        };
        let written = std::mem::replace(e, Expr::UnitLit(line));
        *e = Expr::Cond {
            cond: Box::new(Expr::Binary {
                op: BinOp::And,
                left: Box::new(is_list(xs)),
                right: Box::new(is_list(ys)),
                line,
            }),
            then_expr: Box::new(fast),
            else_expr: Box::new(written),
            line,
        };
    });
}

/// `if ... (x, y) ...:` that uses the same tuple of names again in its condition or blocks,
/// as `(nx, ny) not in seen` and `seen.add((nx, ny))` do: the tuple is made once, before the
/// `if`, and every use reads it (docs/DESIGN_V160.md). Only where each name was set by an
/// earlier statement of the same block and nothing in the `if` sets it again, so the tuple
/// is made from the same values, and making it can neither fail nor change anything.
fn tuples_once(program: &mut Program) {
    fn names_of(e: &Expr) -> Option<Vec<String>> {
        match e {
            Expr::ListLit(items, line) if crate::ast::is_tuple_line(*line) && !items.is_empty() => {
                items
                    .iter()
                    .map(|x| match x {
                        Expr::Var(n, _) => Some(n.clone()),
                        _ => None,
                    })
                    .collect()
            }
            _ => None,
        }
    }
    fn sets_any(stmts: &[Stmt], names: &[String]) -> bool {
        stmts.iter().any(|st| match st {
            Stmt::Let { name, .. }
            | Stmt::Assign { name, .. }
            | Stmt::CompoundAssign { name, .. } => names.contains(name),
            Stmt::For { var, body, .. } => names.contains(var) || sets_any(body, names),
            Stmt::While { body, .. } => sets_any(body, names),
            Stmt::If {
                then_body,
                else_body,
                ..
            } => sets_any(then_body, names) || sets_any(else_body, names),
            Stmt::Try {
                body,
                handler,
                err_name,
                ..
            } => {
                err_name.as_ref().is_some_and(|e| names.contains(e))
                    || sets_any(body, names)
                    || sets_any(handler, names)
            }
            _ => false,
        })
    }
    /// Whether an expression of the `if` binds names of its own: a comprehension or a lambda.
    fn binds(st: &mut Stmt) -> bool {
        let mut found = false;
        let mut look = |e: &mut Expr| {
            if matches!(e, Expr::ListComp { .. })
                || matches!(e, Expr::Call { name, .. }
                    if name == "__lambda" || name == crate::pyrt::IS_FN)
            {
                found = true;
            }
        };
        walk_stmts(std::slice::from_mut(st), &mut look);
        found
    }
    fn block(stmts: &mut Vec<Stmt>, n: &mut usize) {
        let mut set: HashSet<String> = HashSet::new();
        let mut i = 0;
        while i < stmts.len() {
            match &mut stmts[i] {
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
            let mut before = Vec::new();
            if let Stmt::If {
                cond,
                then_body,
                else_body,
                line,
            } = &stmts[i]
            {
                let mut found: Vec<Vec<String>> = Vec::new();
                let mut cond = cond.clone();
                walk_expr(&mut cond, &mut |e: &mut Expr| {
                    if let Some(names) = names_of(e) {
                        if !found.contains(&names) {
                            found.push(names);
                        }
                    }
                });
                let line = *line;
                let free = |names: &Vec<String>| {
                    names.iter().all(|x| set.contains(x))
                        && !sets_any(then_body, names)
                        && !sets_any(else_body, names)
                };
                let found: Vec<Vec<String>> = found.into_iter().filter(free).collect();
                if !found.is_empty() && !binds(&mut stmts[i].clone()) {
                    for names in found {
                        let mut uses = 0;
                        walk_stmts(std::slice::from_mut(&mut stmts[i].clone()), &mut |e| {
                            if names_of(e).as_ref() == Some(&names) {
                                uses += 1;
                            }
                        });
                        if uses < 2 {
                            continue;
                        }
                        *n += 1;
                        let held = format!("__tuple_once_{n}");
                        walk_stmts(std::slice::from_mut(&mut stmts[i]), &mut |e| {
                            if names_of(e).as_ref() == Some(&names) {
                                let at = match e {
                                    Expr::ListLit(_, l) => *l,
                                    _ => line,
                                };
                                *e = Expr::Var(held.clone(), at);
                            }
                        });
                        before.push(Stmt::Let {
                            name: held,
                            ty: None,
                            value: Expr::ListLit(
                                names.iter().map(|x| Expr::Var(x.clone(), line)).collect(),
                                crate::ast::tuple_line(line),
                            ),
                            line,
                        });
                    }
                }
            }
            match &stmts[i] {
                Stmt::Let { name, .. } | Stmt::Assign { name, .. } => {
                    set.insert(name.clone());
                }
                other => {
                    // A name set inside a block of it is not set for certain.
                    let names: Vec<String> = set.iter().cloned().collect();
                    if sets_any(std::slice::from_ref(other), &names) {
                        set.retain(|x| {
                            !sets_any(std::slice::from_ref(other), std::slice::from_ref(x))
                        });
                    }
                }
            }
            let k = before.len();
            stmts.splice(i..i, before);
            i += k + 1;
        }
    }
    let mut n = 0;
    for func in &mut program.functions {
        block(&mut func.body, &mut n);
    }
    for r in &mut program.routes {
        block(&mut r.body, &mut n);
    }
    block(&mut program.top_stmts, &mut n);
}

/// The most items of a written-out list that a loop walks with no list made: each item is
/// then chosen by comparisons of the place (docs/DESIGN_V158.md).
const LITERAL_MOST: usize = 8;

fn count_in_loops(program: &mut Program) {
    let own_enumerate = program.functions.iter().any(|f| f.name == "enumerate");
    // The loop over `zip` reads `len` and `min`: a program's own function of any of the three
    // names keeps its loops as they are.
    let own_zip = program
        .functions
        .iter()
        .any(|f| matches!(f.name.as_str(), "zip" | "len" | "min"));
    let own_type = program.functions.iter().any(|f| f.name == "type");
    if own_enumerate && own_zip && own_type {
        return;
    }
    /// A loop name set to `value`: `let` for a name of the loop's own, a plain assignment
    /// for one set before the loop (which the loop updates).
    fn put_name(set: bool, name: String, value: Expr, line: usize) -> Stmt {
        if set {
            Stmt::Assign { name, value, line }
        } else {
            Stmt::Let {
                name,
                ty: None,
                value,
                line,
            }
        }
    }
    fn unpacked(e: &Expr, item: &str, at: i64) -> bool {
        match e {
            Expr::Index { target, index, .. } => {
                matches!(&**index, Expr::IntLit(k, _) if *k == at)
                    && matches!(&**target, Expr::Call { name, args, .. }
                        if name == stdlib::UNPACK_FN
                            && matches!(args.as_slice(),
                                [Expr::Var(v, _), Expr::IntLit(2, _)] if v == item))
            }
            _ => false,
        }
    }
    /// The statements that go before the loop, when `st` is such a loop (which it then
    /// changes).
    fn rewrite(st: &mut Stmt, n: &mut usize, flags: (bool, bool, bool)) -> Option<Vec<Stmt>> {
        let (enumerate, zip, maps) = flags;
        let Stmt::For {
            var,
            iter,
            body,
            line,
        } = st
        else {
            return None;
        };
        if let Expr::ListLit(items, _) = iter {
            if (1..=LITERAL_MOST).contains(&items.len()) {
                *n += 1;
                let line = *line;
                let items = std::mem::take(items);
                let (before, chain) = literal_parts(items.into_iter().map(|e| vec![e]), *n, line);
                let index = format!("__lit_at_{n}");
                let name = std::mem::replace(var, index.clone());
                *iter = Expr::Range {
                    start: Box::new(Expr::IntLit(0, line)),
                    end: Box::new(Expr::IntLit(chain.len() as i64, line)),
                    line,
                };
                body.insert(
                    0,
                    Stmt::Let {
                        name,
                        ty: None,
                        value: pick(&index, chain.iter().map(|parts| parts[0].clone()), line),
                        line,
                    },
                );
                return Some(before);
            }
        }
        let inner = match iter {
            Expr::Call { name, args, .. } if name == stdlib::PAIRS_FN && args.len() == 1 => {
                match &args[0] {
                    Expr::Call { name, args, .. }
                        if (enumerate && name == "enumerate" && args.len() == 1)
                            // `enumerate(xs, 1)`: the counter starts at a number or a name's
                            // value, worked out once before the loop (docs/DESIGN_V180.md).
                            || (enumerate
                                && name == "__py_enumerate"
                                && args.len() == 2
                                && matches!(args[1], Expr::IntLit(..) | Expr::Var(..)))
                            || (zip && name == "zip" && args.len() == 2) =>
                    {
                        (name.clone(), args.clone())
                    }
                    other if maps && !has_pair_loop(body) => (String::new(), vec![other.clone()]),
                    _ => return None,
                }
            }
            _ => return None,
        };
        // The two names: `let`s of the loop's own, or names set before it, which the loop
        // only updates (each keeps its kind in what the loop becomes).
        let named = |st: &Stmt| match st {
            Stmt::Let { name, value, .. } => Some((name.clone(), value.clone(), false)),
            Stmt::Assign { name, value, .. } => Some((name.clone(), value.clone(), true)),
            _ => None,
        };
        let (index_name, item_name, index_set, item_set) =
            match (body.first().and_then(named), body.get(1).and_then(named)) {
                (Some((a, va, sa)), Some((b, vb, sb)))
                    if unpacked(&va, var, 0) && unpacked(&vb, var, 1) =>
                {
                    (a, b, sa, sb)
                }
                _ => return None,
            };
        *n += 1;
        let line = *line;
        if inner.0 == "zip" {
            return Some(zip_loop(
                var,
                iter,
                body,
                line,
                *n,
                inner.1,
                (index_name, index_set),
                (item_name, item_set),
            ));
        }
        if inner.0.is_empty() {
            let pairs = inner.1.into_iter().next().unwrap_or(Expr::UnitLit(line));
            // A written-out list of pairs is no map: its pairs taken apart before the loop.
            if let Expr::ListLit(items, _) = &pairs {
                let all_pairs = items
                    .iter()
                    .all(|e| matches!(e, Expr::ListLit(two, _) if two.len() == 2));
                if all_pairs && (1..=LITERAL_MOST).contains(&items.len()) {
                    let parts = items.iter().map(|e| match e {
                        Expr::ListLit(two, _) => two.clone(),
                        _ => Vec::new(),
                    });
                    let (before, chain) = literal_parts(parts, *n, line);
                    *iter = Expr::Range {
                        start: Box::new(Expr::IntLit(0, line)),
                        end: Box::new(Expr::IntLit(chain.len() as i64, line)),
                        line,
                    };
                    body.drain(..2);
                    for (k, (name, set)) in [(index_name, index_set), (item_name, item_set)]
                        .into_iter()
                        .enumerate()
                    {
                        let value = pick(var, chain.iter().map(|parts| parts[k].clone()), line);
                        body.insert(k, put_name(set, name, value, line));
                    }
                    return Some(before);
                }
            }
            return Some(map_loop(
                st,
                *n,
                line,
                pairs,
                (index_name, index_set),
                (item_name, item_set),
            ));
        }
        let items = inner.1[0].clone();
        let counter = format!("__enum_count_{n}");
        body.drain(..2);
        body.insert(
            0,
            put_name(
                index_set,
                index_name,
                Expr::Var(counter.clone(), line),
                line,
            ),
        );
        body.insert(
            1,
            Stmt::CompoundAssign {
                name: counter.clone(),
                op: CompoundOp::AddAssign,
                value: Expr::IntLit(1, line),
                line,
            },
        );
        // The loop's own name stays the hidden one, so an error report lists the names as
        // it did before (an item name with no value yet is not shown).
        body.insert(
            2,
            put_name(item_set, item_name, Expr::Var(var.clone(), line), line),
        );
        *iter = items;
        let start = inner.1.get(1).cloned().unwrap_or(Expr::IntLit(0, line));
        Some(vec![Stmt::Let {
            name: counter,
            ty: None,
            value: start,
            line,
        }])
    }
    /// Whether a loop over pairs stands anywhere in `stmts`: only the innermost such loop is
    /// written twice by [`map_loop`], so no body is copied more than once.
    fn has_pair_loop(stmts: &[Stmt]) -> bool {
        stmts.iter().any(|st| match st {
            Stmt::For { iter, body, .. } => {
                matches!(iter, Expr::Call { name, .. } if name == stdlib::PAIRS_FN)
                    || has_pair_loop(body)
            }
            Stmt::While { body, .. } => has_pair_loop(body),
            Stmt::If {
                then_body,
                else_body,
                ..
            } => has_pair_loop(then_body) || has_pair_loop(else_body),
            Stmt::Try { body, handler, .. } => has_pair_loop(body) || has_pair_loop(handler),
            _ => false,
        })
    }
    /// `for k, v in pairs:` as
    ///
    /// ```text
    /// __pairs_of_1 = pairs
    /// if type(__pairs_of_1) == "Map":
    ///     for __for_item_1 in __pairs_of_1:
    ///         k = __for_item_1
    ///         v = __pairs_of_1[__for_item_1]
    ///         ...
    /// else:
    ///     (the loop as the parser wrote it, over __pairs_of_1)
    /// ```
    ///
    /// A map is walked by its keys (in the order `__pairs` gives them) and each value is read
    /// from the same map, held under a hidden name, so changes the body makes to the map's own
    /// name do not reach the values the loop reads, as with the list of pairs; no pair is
    /// built. Anything else takes the loop unchanged.
    fn map_loop(
        st: &mut Stmt,
        n: usize,
        line: usize,
        pairs: Expr,
        (key_name, key_set): (String, bool),
        (value_name, value_set): (String, bool),
    ) -> Vec<Stmt> {
        let held = format!("__pairs_of_{n}");
        let Stmt::For {
            var, iter, body, ..
        } = st
        else {
            return Vec::new();
        };
        *iter = Expr::Call {
            name: stdlib::PAIRS_FN.to_string(),
            args: vec![Expr::Var(held.clone(), line)],
            line,
        };
        let mut map_body = body.clone();
        map_body.drain(..2);
        map_body.insert(
            0,
            put_name(key_set, key_name, Expr::Var(var.clone(), line), line),
        );
        let value_at = Expr::Index {
            target: Box::new(Expr::Var(held.clone(), line)),
            index: Box::new(Expr::Var(var.clone(), line)),
            line,
        };
        map_body.insert(1, put_name(value_set, value_name, value_at, line));
        let map_for = Stmt::For {
            var: var.clone(),
            iter: Expr::Var(held.clone(), line),
            body: map_body,
            line,
        };
        let list_for = std::mem::replace(st, Stmt::Break { line });
        *st = Stmt::If {
            cond: Expr::Binary {
                op: BinOp::Eq,
                left: Box::new(Expr::Call {
                    name: "type".into(),
                    args: vec![Expr::Var(held.clone(), line)],
                    line,
                }),
                right: Box::new(Expr::StrLit("Map".into(), line)),
                line,
            },
            then_body: vec![map_for],
            else_body: vec![list_for],
            line,
        };
        vec![Stmt::Let {
            name: held,
            ty: None,
            value: pairs,
            line,
        }]
    }
    /// `for a, b in zip(xs, ys):` as
    ///
    /// ```text
    /// __zip_left_1 = [__zip_item_1 for __zip_item_1 in xs]
    /// __zip_right_1 = [__zip_item_1 for __zip_item_1 in ys]
    /// for __for_item_1 in 0..min(len(__zip_left_1), len(__zip_right_1)):
    ///     a = __zip_left_1[__for_item_1]
    ///     b = __zip_right_1[__for_item_1]
    ///     ...
    /// ```
    ///
    /// The two lists are what `zip` reads (`iteration_items` of each, the left one first, so
    /// the same error comes first), and the loop takes them up to the shorter one's length.
    #[allow(clippy::too_many_arguments)]
    fn zip_loop(
        var: &str,
        iter: &mut Expr,
        body: &mut Vec<Stmt>,
        line: usize,
        n: usize,
        args: Vec<Expr>,
        (left_name, left_set): (String, bool),
        (right_name, right_set): (String, bool),
    ) -> Vec<Stmt> {
        let left = format!("__zip_left_{n}");
        let right = format!("__zip_right_{n}");
        let each = format!("__zip_item_{n}");
        let items_of = |e: Expr| Expr::ListComp {
            item: Box::new(Expr::Var(each.clone(), line)),
            vars: vec![each.clone()],
            iter: Box::new(e),
            cond: None,
            line,
        };
        let mut args = args.into_iter();
        let (xs, ys) = match (args.next(), args.next()) {
            (Some(xs), Some(ys)) => (xs, ys),
            _ => (Expr::UnitLit(line), Expr::UnitLit(line)),
        };
        let before = vec![
            Stmt::Let {
                name: left.clone(),
                ty: None,
                value: items_of(xs),
                line,
            },
            Stmt::Let {
                name: right.clone(),
                ty: None,
                value: items_of(ys),
                line,
            },
        ];
        let len_of = |name: &str| Expr::Call {
            name: "len".into(),
            args: vec![Expr::Var(name.to_string(), line)],
            line,
        };
        *iter = Expr::Range {
            start: Box::new(Expr::IntLit(0, line)),
            end: Box::new(Expr::Call {
                name: "min".into(),
                args: vec![len_of(&left), len_of(&right)],
                line,
            }),
            line,
        };
        let at = |name: &str| Expr::Index {
            target: Box::new(Expr::Var(name.to_string(), line)),
            index: Box::new(Expr::Var(var.to_string(), line)),
            line,
        };
        body.drain(..2);
        body.insert(0, put_name(left_set, left_name, at(&left), line));
        body.insert(1, put_name(right_set, right_name, at(&right), line));
        before
    }
    /// The parts of the items of a written-out list a loop walks, each worked out before
    /// the loop in the order Python works them out: a literal stays where it is, anything
    /// else is held in a hidden name set before the loop. The statements that set them, and
    /// for each item its parts as they are then read.
    fn literal_parts(
        items: impl Iterator<Item = Vec<Expr>>,
        n: usize,
        line: usize,
    ) -> (Vec<Stmt>, Vec<Vec<Expr>>) {
        let literal = |e: &Expr| match e {
            Expr::IntLit(..)
            | Expr::FloatLit(..)
            | Expr::StrLit(..)
            | Expr::BoolLit(..)
            | Expr::UnitLit(..) => true,
            Expr::Unary {
                op: crate::ast::UnaryOp::Neg,
                expr,
                ..
            } => matches!(**expr, Expr::IntLit(..) | Expr::FloatLit(..)),
            _ => false,
        };
        let mut before = Vec::new();
        let mut chain = Vec::new();
        for (k, parts) in items.enumerate() {
            let mut read = Vec::new();
            for (j, e) in parts.into_iter().enumerate() {
                if literal(&e) {
                    read.push(e);
                } else {
                    let name = format!("__lit_{n}_{k}_{j}");
                    before.push(Stmt::Let {
                        name: name.clone(),
                        ty: None,
                        value: e,
                        line,
                    });
                    read.push(Expr::Var(name, line));
                }
            }
            chain.push(read);
        }
        (before, chain)
    }
    /// The value at place `index` of `values`, chosen by comparisons: no list is made.
    fn pick(index: &str, values: impl DoubleEndedIterator<Item = Expr>, line: usize) -> Expr {
        let mut values: Vec<Expr> = values.collect();
        let mut out = values.pop().unwrap_or(Expr::UnitLit(line));
        for (k, v) in values.into_iter().enumerate().rev() {
            out = Expr::Cond {
                cond: Box::new(Expr::Binary {
                    op: BinOp::Eq,
                    left: Box::new(Expr::Var(index.to_string(), line)),
                    right: Box::new(Expr::IntLit(k as i64, line)),
                    line,
                }),
                then_expr: Box::new(v),
                else_expr: Box::new(out),
                line,
            };
        }
        out
    }
    fn block(stmts: &mut Vec<Stmt>, n: &mut usize, flags: (bool, bool, bool)) {
        let mut i = 0;
        while i < stmts.len() {
            match &mut stmts[i] {
                Stmt::If {
                    then_body,
                    else_body,
                    ..
                } => {
                    block(then_body, n, flags);
                    block(else_body, n, flags);
                }
                Stmt::While { body, .. } | Stmt::For { body, .. } => block(body, n, flags),
                Stmt::Try { body, handler, .. } => {
                    block(body, n, flags);
                    block(handler, n, flags);
                }
                _ => {}
            }
            if let Some(before) = rewrite(&mut stmts[i], n, flags) {
                let k = before.len();
                stmts.splice(i..i, before);
                i += k;
            }
            i += 1;
        }
    }
    let flags = (!own_enumerate, !own_zip, !own_type);
    let mut n = 0;
    for func in &mut program.functions {
        block(&mut func.body, &mut n, flags);
    }
    for r in &mut program.routes {
        block(&mut r.body, &mut n, flags);
    }
    block(&mut program.top_stmts, &mut n, flags);
}

/// Built-in functions that `x.name` (no parentheses) calls as `name(x)`.
const PROPERTY_FUNCTIONS: &[&str] = &[
    "len",
    "sum",
    "sorted",
    "reversed",
    "int",
    "float",
    "str",
    "counts",
    "abs",
    "min",
    "max",
    "any",
    "all",
    "enumerate",
    "even",
    "odd",
    "digits",
    "csv",
];

/// Methods that `x.name` (no parentheses) calls as `x.name()`.
const PROPERTY_METHODS: &[&str] = &[
    "upper", "lower", "trim", "split", "lines", "chars", "keys", "values", "items",
];

/// Methods of the built-in types (lists, strings, maps). `x.name(...)` with one of these
/// names always calls the method, even when a function of that name exists.
const BUILTIN_METHODS: &[&str] = &[
    "append",
    "binary_search",
    "chars",
    "contains",
    "count",
    "ends_with",
    "endswith",
    "find",
    "get",
    "index",
    "insert",
    "items",
    "join",
    "keys",
    "len",
    "lines",
    "lower",
    "pop",
    "push",
    "remove",
    "repeat",
    "replace",
    "reverse",
    "slice",
    "sort",
    "split",
    "starts_with",
    "startswith",
    "trim",
    "upper",
    "values",
];

/// Rewrites dot calls into ordinary calls:
/// - `x.len`, `text.upper` and the other paren-less calls of [`PROPERTY_FUNCTIONS`] and
///   [`PROPERTY_METHODS`];
/// - `x.f` and `x.f(a, b)` for a function `f` of the program, and `x.f(a)` for a built-in
///   function `f` that is not a method, as `f(x)` / `f(x, a, b)`.
///
/// A model field of the same name wins: then `x.name` stays a field access everywhere in the
/// program.
fn resolve_properties(program: &mut Program) {
    let fields: HashSet<String> = program
        .models
        .iter()
        .flat_map(|m| m.fields.iter().map(|f| f.name.clone()))
        .collect();
    // In Python `x.f()` is never the function `f`: a method is a value's own.
    let python = crate::effects::reads_as_python(program);
    let user_fns: HashSet<String> = program
        .functions
        .iter()
        .map(|f| f.name.clone())
        .filter(|n| !python && !n.starts_with("__"))
        .collect();
    let mut rewrite = |e: &mut Expr| {
        if let Expr::MethodCall {
            target,
            method,
            args,
            line,
        } = e
        {
            let name = method.as_str();
            let callable = user_fns.contains(name)
                || (stdlib::is_stdlib_function(name) && !name.starts_with("__"));
            if callable && !BUILTIN_METHODS.contains(&name) && !fields.contains(name) {
                let line = *line;
                let name = std::mem::take(method);
                let mut all = vec![std::mem::replace(target.as_mut(), Expr::UnitLit(line))];
                all.append(args);
                *e = Expr::Call {
                    name,
                    args: all,
                    line,
                };
            }
            return;
        }
        let Expr::FieldAccess {
            target,
            field,
            line,
        } = e
        else {
            return;
        };
        if fields.contains(field.as_str()) {
            return;
        }
        let line = *line;
        if PROPERTY_FUNCTIONS.contains(&field.as_str()) || user_fns.contains(field.as_str()) {
            let name = std::mem::take(field);
            let arg = std::mem::replace(target.as_mut(), Expr::UnitLit(line));
            *e = Expr::Call {
                name,
                args: vec![arg],
                line,
            };
        } else if PROPERTY_METHODS.contains(&field.as_str()) {
            let method = std::mem::take(field);
            let target = std::mem::replace(target, Box::new(Expr::UnitLit(line)));
            *e = Expr::MethodCall {
                target,
                method,
                args: Vec::new(),
                line,
            };
        }
    };
    walk_program_exprs(program, &mut rewrite);
}

/// Applies `f` to every expression of the program, children before parents.
pub(crate) fn walk_program_exprs(program: &mut Program, f: &mut dyn FnMut(&mut Expr)) {
    for m in &mut program.models {
        for field in &mut m.fields {
            if let Some(d) = &mut field.default {
                walk_expr(d, f);
            }
        }
    }
    for g in &mut program.globals {
        walk_expr(&mut g.init, f);
    }
    for func in &mut program.functions {
        walk_stmts(&mut func.body, f);
    }
    for v in &mut program.views {
        walk_ui(&mut v.body, f);
    }
    for r in &mut program.routes {
        walk_stmts(&mut r.body, f);
    }
    walk_stmts(&mut program.top_stmts, f);
}

fn walk_ui(stmts: &mut [UiStmt], f: &mut dyn FnMut(&mut Expr)) {
    for s in stmts {
        match s {
            UiStmt::Title { expr, .. } | UiStmt::Text { expr, .. } | UiStmt::Badge { expr, .. } => {
                walk_expr(expr, f)
            }
            UiStmt::Button { label, action, .. } => {
                walk_expr(label, f);
                let ButtonAction::Stmts(stmts) = action;
                walk_stmts(stmts, f);
            }
            UiStmt::Slider {
                label, min, max, ..
            } => {
                walk_expr(label, f);
                walk_expr(min, f);
                walk_expr(max, f);
            }
            UiStmt::Progress {
                label, value, max, ..
            } => {
                walk_expr(label, f);
                walk_expr(value, f);
                walk_expr(max, f);
            }
            UiStmt::Container { children, .. } => walk_ui(children, f),
            UiStmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                walk_expr(cond, f);
                walk_ui(then_body, f);
                walk_ui(else_body, f);
            }
            UiStmt::Stmt(stmt) => walk_stmts(std::slice::from_mut(stmt), f),
        }
    }
}

pub(crate) fn walk_stmts(stmts: &mut [Stmt], f: &mut dyn FnMut(&mut Expr)) {
    for s in stmts {
        match s {
            Stmt::Let { value, .. }
            | Stmt::Assign { value, .. }
            | Stmt::CompoundAssign { value, .. } => walk_expr(value, f),
            Stmt::IndexAssign {
                target,
                index,
                value,
                ..
            } => {
                walk_expr(target, f);
                walk_expr(index, f);
                walk_expr(value, f);
            }
            Stmt::FieldAssign { target, value, .. } => {
                walk_expr(target, f);
                walk_expr(value, f);
            }
            Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                walk_expr(cond, f);
                walk_stmts(then_body, f);
                walk_stmts(else_body, f);
            }
            Stmt::While { cond, body, .. } => {
                walk_expr(cond, f);
                walk_stmts(body, f);
            }
            Stmt::For { iter, body, .. } => {
                walk_expr(iter, f);
                walk_stmts(body, f);
            }
            Stmt::Return { value, .. } => {
                if let Some(v) = value {
                    walk_expr(v, f);
                }
            }
            Stmt::Expr { expr, .. } | Stmt::Raise { value: expr, .. } => walk_expr(expr, f),
            Stmt::Try { body, handler, .. } => {
                walk_stmts(body, f);
                walk_stmts(handler, f);
            }
            Stmt::Break { .. } | Stmt::Continue { .. } => {}
        }
    }
}

pub(crate) fn walk_expr(e: &mut Expr, f: &mut dyn FnMut(&mut Expr)) {
    match e {
        Expr::IntLit(..)
        | Expr::FloatLit(..)
        | Expr::BoolLit(..)
        | Expr::StrLit(..)
        | Expr::UnitLit(..)
        | Expr::QtyLit { .. }
        | Expr::Var(..) => {}
        Expr::StrInterp(parts, _) => {
            for p in parts {
                if let InterpPart::Expr(x) = p {
                    walk_expr(x, f);
                }
            }
        }
        Expr::Unary { expr, .. } | Expr::Secret { expr, .. } => walk_expr(expr, f),
        Expr::Binary { left, right, .. } => {
            walk_expr(left, f);
            walk_expr(right, f);
        }
        Expr::Call { args, .. } | Expr::Print { args, .. } | Expr::ListLit(args, _) => {
            for a in args {
                walk_expr(a, f);
            }
        }
        Expr::Cond {
            cond,
            then_expr,
            else_expr,
            ..
        } => {
            walk_expr(cond, f);
            walk_expr(then_expr, f);
            walk_expr(else_expr, f);
        }
        Expr::ListComp {
            item, iter, cond, ..
        } => {
            walk_expr(item, f);
            walk_expr(iter, f);
            if let Some(c) = cond {
                walk_expr(c, f);
            }
        }
        Expr::MapLit(entries, _) => {
            for (k, v) in entries {
                walk_expr(k, f);
                walk_expr(v, f);
            }
        }
        Expr::Range { start, end, .. } => {
            walk_expr(start, f);
            walk_expr(end, f);
        }
        Expr::Index { target, index, .. } => {
            walk_expr(target, f);
            walk_expr(index, f);
        }
        Expr::FieldAccess { target, .. } => walk_expr(target, f),
        Expr::MethodCall { target, args, .. } => {
            walk_expr(target, f);
            for a in args {
                walk_expr(a, f);
            }
        }
        Expr::ModelInit { fields, .. } => {
            for (_, v) in fields {
                walk_expr(v, f);
            }
        }
    }
    f(e);
}

/// Turns every `a else b` into a call of a generated function
///
/// ```text
/// fn __else_N(v1, v2, ...):
///     try:
///         return a
///     except:
///         return b
/// ```
///
/// whose parameters are the variables `a` and `b` read, so every backend that runs `try`
/// runs it. Children are lifted before parents, so a fallback inside a fallback works.
fn lift_fallbacks(program: &mut Program) {
    let mut lifted: Vec<FnDecl> = Vec::new();
    let mut counter = program
        .functions
        .iter()
        .filter(|f| f.name.starts_with(FALLBACK_FN_PREFIX))
        .count();
    // A lifted function gets the capabilities of the function it came from; the script, routes
    // and views are not limited.
    let mut functions = std::mem::take(&mut program.functions);
    for f in &mut functions {
        let caps = f.capabilities;
        walk_stmts(&mut f.body, &mut |e| {
            lift_one(e, caps, &mut lifted, &mut counter)
        });
    }
    walk_program_exprs(program, &mut |e| {
        lift_one(e, CapabilityMask(!0), &mut lifted, &mut counter)
    });
    functions.extend(lifted);
    program.functions = functions;
}

fn lift_one(e: &mut Expr, caps: CapabilityMask, lifted: &mut Vec<FnDecl>, counter: &mut usize) {
    let Expr::Call { name, args, line } = e else {
        return;
    };
    if name != ELSE_MARK || args.len() != 2 {
        return;
    }
    let line = *line;
    let fallback = args.pop().unwrap_or(Expr::UnitLit(line));
    let value = args.pop().unwrap_or(Expr::UnitLit(line));
    let mut free = BTreeSet::new();
    let bound = HashSet::new();
    collect_free_vars(&value, &bound, &mut free);
    collect_free_vars(&fallback, &bound, &mut free);
    *counter += 1;
    let fn_name = format!("{FALLBACK_FN_PREFIX}{counter}");
    lifted.push(FnDecl {
        name: fn_name.clone(),
        params: free
            .iter()
            .map(|n| ParamDecl {
                name: n.clone(),
                ty: None,
            })
            .collect(),
        return_type: None,
        capabilities: caps,
        // Only recoverable errors reach the handler; overflow, limits and file errors pass
        // through with their own kind, so nested fallbacks cannot recover them either.
        body: vec![Stmt::Try {
            body: vec![Stmt::Return {
                value: Some(value),
                line,
            }],
            err_name: None,
            handler: vec![Stmt::Return {
                value: Some(fallback),
                line,
            }],
            recover_only: true,
            line,
        }],
        line,
    });
    *e = Expr::Call {
        name: fn_name,
        args: free.into_iter().map(|n| Expr::Var(n, line)).collect(),
        line,
    };
}

/// Adds to `out` the variables `e` reads that `bound` (the names of enclosing
/// comprehensions) does not bind.
pub(crate) fn collect_free_vars(e: &Expr, bound: &HashSet<String>, out: &mut BTreeSet<String>) {
    let mut go = |x: &Expr| collect_free_vars(x, bound, out);
    match e {
        Expr::Var(name, _) => {
            if !bound.contains(name) {
                out.insert(name.clone());
            }
        }
        Expr::IntLit(..)
        | Expr::FloatLit(..)
        | Expr::BoolLit(..)
        | Expr::StrLit(..)
        | Expr::UnitLit(..)
        | Expr::QtyLit { .. } => {}
        Expr::StrInterp(parts, _) => {
            for p in parts {
                if let InterpPart::Expr(x) = p {
                    go(x);
                }
            }
        }
        Expr::Unary { expr, .. } | Expr::Secret { expr, .. } => go(expr),
        Expr::Binary { left, right, .. } => {
            go(left);
            go(right);
        }
        Expr::Call { args, .. } | Expr::Print { args, .. } | Expr::ListLit(args, _) => {
            args.iter().for_each(go)
        }
        Expr::Cond {
            cond,
            then_expr,
            else_expr,
            ..
        } => {
            go(cond);
            go(then_expr);
            go(else_expr);
        }
        Expr::ListComp {
            item,
            vars,
            iter,
            cond,
            ..
        } => {
            go(iter);
            let mut inner = bound.clone();
            inner.extend(vars.iter().cloned());
            collect_free_vars(item, &inner, out);
            if let Some(c) = cond {
                collect_free_vars(c, &inner, out);
            }
        }
        Expr::MapLit(entries, _) => {
            for (k, v) in entries {
                go(k);
                go(v);
            }
        }
        Expr::Range { start, end, .. } => {
            go(start);
            go(end);
        }
        Expr::Index { target, index, .. } => {
            go(target);
            go(index);
        }
        Expr::FieldAccess { target, .. } => go(target),
        Expr::MethodCall { target, args, .. } => {
            go(target);
            args.iter().for_each(go);
        }
        Expr::ModelInit { fields, .. } => fields.iter().for_each(|(_, v)| go(v)),
    }
}

/// Names the script's statements bind outside any block, other than the declared globals.
pub(crate) fn script_level_names(program: &Program) -> HashSet<String> {
    let declared: HashSet<&String> = program.globals.iter().map(|g| &g.name).collect();
    program
        .top_stmts
        .iter()
        .filter_map(|s| match s {
            Stmt::Let { name, .. } if !declared.contains(name) => Some(name.clone()),
            _ => None,
        })
        .collect()
}

/// `true` when a function reads or updates one of the `script` names (a name that is not one
/// of its parameters or a local in scope at that point). The engines that compile functions
/// on their own (JIT, typed C) leave such programs to the others.
pub(crate) fn functions_use_script_names(program: &Program, script: &HashSet<String>) -> bool {
    if script.is_empty() {
        return false;
    }
    program.functions.iter().any(|f| {
        let mut scopes = vec![f.params.iter().map(|p| p.name.clone()).collect()];
        block_uses_script_names(&f.body, script, &mut scopes)
    })
}

fn block_uses_script_names(
    stmts: &[Stmt],
    script: &HashSet<String>,
    scopes: &mut Vec<HashSet<String>>,
) -> bool {
    fn free(name: &str, script: &HashSet<String>, scopes: &[HashSet<String>]) -> bool {
        script.contains(name) && !scopes.iter().any(|s| s.contains(name))
    }
    fn expr(e: &Expr, script: &HashSet<String>, scopes: &[HashSet<String>]) -> bool {
        let mut reads = BTreeSet::new();
        collect_free_vars(e, &HashSet::new(), &mut reads);
        reads.iter().any(|n| free(n, script, scopes))
    }
    fn nested(
        body: &[Stmt],
        bound: Option<&String>,
        script: &HashSet<String>,
        scopes: &mut Vec<HashSet<String>>,
    ) -> bool {
        scopes.push(bound.into_iter().cloned().collect());
        let used = block_uses_script_names(body, script, scopes);
        scopes.pop();
        used
    }
    for stmt in stmts {
        let used = match stmt {
            Stmt::Let { name, value, .. } => {
                let used = expr(value, script, scopes);
                if let Some(scope) = scopes.last_mut() {
                    scope.insert(name.clone());
                }
                used
            }
            Stmt::Assign { name, value, .. } | Stmt::CompoundAssign { name, value, .. } => {
                expr(value, script, scopes) || free(name, script, scopes)
            }
            Stmt::IndexAssign {
                target,
                index,
                value,
                ..
            } => [target, index, value]
                .iter()
                .any(|e| expr(e, script, scopes)),
            Stmt::FieldAssign { target, value, .. } => {
                expr(target, script, scopes) || expr(value, script, scopes)
            }
            Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                expr(cond, script, scopes)
                    || nested(then_body, None, script, scopes)
                    || nested(else_body, None, script, scopes)
            }
            Stmt::While { cond, body, .. } => {
                expr(cond, script, scopes) || nested(body, None, script, scopes)
            }
            Stmt::For {
                var, iter, body, ..
            } => expr(iter, script, scopes) || nested(body, Some(var), script, scopes),
            Stmt::Return { value, .. } => value.as_ref().is_some_and(|v| expr(v, script, scopes)),
            Stmt::Expr { expr: e, .. } | Stmt::Raise { value: e, .. } => expr(e, script, scopes),
            Stmt::Try {
                body,
                err_name,
                handler,
                ..
            } => {
                nested(body, None, script, scopes)
                    || nested(handler, err_name.as_ref(), script, scopes)
            }
            Stmt::Break { .. } | Stmt::Continue { .. } => false,
        };
        if used {
            return true;
        }
    }
    false
}

/// Turns `name = value` into a declaration when no enclosing scope declares `name`, so a
/// first assignment introduces the variable (in the block where it happens).
///
/// For a function the enclosing scopes are its parameters and the names the script declares
/// with `let` / `var` (wherever the declaration stands): assigning one of those inside a
/// function updates it. A name the script merely assigns (`total = 0`) is readable inside
/// functions, but `total = ...` there makes a local, as in Python.
fn declare_on_first_assign(program: &mut Program) {
    let mut globals: HashSet<String> = program.globals.iter().map(|g| g.name.clone()).collect();
    let mut scopes = vec![globals.clone()];
    // Still only the explicit declarations: plain assignments become `Let` just below.
    globals.extend(program.top_stmts.iter().filter_map(|s| match s {
        Stmt::Let { name, .. } => Some(name.clone()),
        _ => None,
    }));
    declare_in_block(&mut program.top_stmts, &mut scopes);
    for f in &mut program.functions {
        let params = f.params.iter().map(|p| p.name.clone()).collect();
        let mut scopes = vec![globals.clone(), params];
        declare_in_block(&mut f.body, &mut scopes);
    }
    for r in &mut program.routes {
        let mut scopes = vec![globals.clone(), Default::default()];
        declare_in_block(&mut r.body, &mut scopes);
    }
}

/// Names a block has assigned whenever control reaches its end, or `None` when control
/// never reaches its end (the block always returns, raises, or leaves its loop).
///
/// Only assignments on every path count: those at the block's own level and those every
/// branch of an `if`/`else` or `try`/`except` at that level makes. A loop body may not run,
/// so it contributes nothing. A name the block declares itself with `let`/`var` stays its own.
fn assigned_at_end(stmts: &[Stmt]) -> Option<BTreeSet<String>> {
    let mut names = BTreeSet::new();
    let mut own = BTreeSet::new();
    for stmt in stmts {
        match stmt {
            Stmt::Assign { name, .. } => {
                names.insert(name.clone());
            }
            Stmt::Let { name, .. } => {
                own.insert(name.clone());
            }
            Stmt::Return { .. }
            | Stmt::Raise { .. }
            | Stmt::Break { .. }
            | Stmt::Continue { .. } => return None,
            Stmt::If {
                then_body,
                else_body,
                ..
            } => names.extend(joined_names(then_body, else_body)?),
            Stmt::Try { body, handler, .. } => names.extend(joined_names(body, handler)?),
            _ => {}
        }
    }
    Some(names.difference(&own).cloned().collect())
}

/// Names assigned after a two-way statement whichever way ran; `None` when neither way
/// reaches the end.
fn joined_names(first: &[Stmt], second: &[Stmt]) -> Option<BTreeSet<String>> {
    match (assigned_at_end(first), assigned_at_end(second)) {
        (Some(a), Some(b)) => Some(a.intersection(&b).cloned().collect()),
        (Some(a), None) | (None, Some(a)) => Some(a),
        (None, None) => None,
    }
}

/// Declares, just before the two-way statement at `stmts[at]`, the names both of its ways
/// assign and no enclosing scope has, so they stay visible after it:
///
/// ```text
/// if n > 3: size = "big"
/// else: size = "small"
/// print(size)
/// ```
///
/// Returns how many declarations were inserted.
fn declare_joined(stmts: &mut Vec<Stmt>, at: usize, scopes: &mut [HashSet<String>]) -> usize {
    let (joined, line) = match &stmts[at] {
        Stmt::If {
            then_body,
            else_body,
            line,
            ..
        } if !else_body.is_empty() => (joined_names(then_body, else_body), *line),
        Stmt::Try {
            body,
            handler,
            recover_only: false,
            line,
            ..
        } => (joined_names(body, handler), *line),
        _ => return 0,
    };
    let fresh: Vec<String> = joined
        .unwrap_or_default()
        .into_iter()
        .filter(|name| !scopes.iter().any(|s| s.contains(name.as_str())))
        .collect();
    for (k, name) in fresh.iter().enumerate() {
        if let Some(scope) = scopes.last_mut() {
            scope.insert(name.clone());
        }
        stmts.insert(
            at + k,
            Stmt::Let {
                name: name.clone(),
                ty: None,
                value: Expr::UnitLit(line),
                line,
            },
        );
    }
    fresh.len()
}

fn declare_in_block(stmts: &mut Vec<Stmt>, scopes: &mut Vec<HashSet<String>>) {
    let mut at = 0;
    while at < stmts.len() {
        at += declare_joined(stmts, at, scopes);
        match &mut stmts[at] {
            Stmt::Let { name, .. } => {
                if let Some(scope) = scopes.last_mut() {
                    scope.insert(name.clone());
                }
            }
            Stmt::Assign { name, value, line } => {
                if !scopes.iter().any(|s| s.contains(name.as_str())) {
                    let name = name.clone();
                    let line = *line;
                    if let Some(scope) = scopes.last_mut() {
                        scope.insert(name.clone());
                    }
                    let value = std::mem::replace(value, Expr::UnitLit(line));
                    stmts[at] = Stmt::Let {
                        name,
                        ty: None,
                        value,
                        line,
                    };
                }
            }
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                for body in [then_body, else_body] {
                    scopes.push(Default::default());
                    declare_in_block(body, scopes);
                    scopes.pop();
                }
            }
            Stmt::While { body, .. } => {
                scopes.push(Default::default());
                declare_in_block(body, scopes);
                scopes.pop();
            }
            Stmt::For { var, body, .. } => {
                scopes.push([var.clone()].into_iter().collect());
                declare_in_block(body, scopes);
                scopes.pop();
            }
            Stmt::Try {
                body,
                err_name,
                handler,
                ..
            } => {
                scopes.push(Default::default());
                declare_in_block(body, scopes);
                scopes.pop();
                scopes.push(err_name.iter().cloned().collect());
                declare_in_block(handler, scopes);
                scopes.pop();
            }
            _ => {}
        }
        at += 1;
    }
}

/// Name of the function a method of `model` becomes.
fn method_fn_name(model: &str, method: &str) -> String {
    format!("__m_{model}_{method}")
}

/// Where a call of a method name goes.
struct MethodInfo {
    /// The function to call (the method itself, or a dispatcher on `type(self)` when several
    /// models declare the method).
    target_fn: String,
    /// Value method (`= value`) rather than a block that updates the record.
    is_value: bool,
    /// Parameters besides the receiver.
    arity: usize,
}

fn parse_err(line: usize, msg: impl Into<String>) -> LangError {
    LangError::ParseError {
        line,
        msg: msg.into(),
    }
}

/// Turns the methods declared in `model` blocks into functions that take the record as
/// `self`, and every `x.method(...)` call into a call of that function. A block method returns
/// the updated record, so `acc.deposit(50)` becomes `acc = __m_Account_deposit(acc, 50)`.
///
/// Returns the dispatchers of value methods (they compute a value, so a line calling one shows
/// it, like a call of any `fn f(x) = value`).
fn resolve_methods(
    program: &mut Program,
    methods: Vec<MethodDecl>,
) -> Result<HashSet<String>, LangError> {
    let mut value_dispatchers = HashSet::new();
    if methods.is_empty() {
        return Ok(value_dispatchers);
    }
    let fields_of: HashMap<String, Vec<String>> = program
        .models
        .iter()
        .map(|m| {
            (
                m.name.clone(),
                m.fields.iter().map(|f| f.name.clone()).collect(),
            )
        })
        .collect();
    let mut by_name: std::collections::BTreeMap<String, Vec<&MethodDecl>> = Default::default();
    let mut own: HashMap<String, HashSet<String>> = HashMap::new();
    for m in &methods {
        let name = &m.decl.name;
        if !own.entry(m.model.clone()).or_default().insert(name.clone()) {
            return Err(parse_err(
                m.decl.line,
                format!("Model `{}` declares method `{name}` twice", m.model),
            ));
        }
        if fields_of
            .get(&m.model)
            .is_some_and(|f| f.iter().any(|f| f == name))
        {
            return Err(parse_err(
                m.decl.line,
                format!(
                    "Model `{}` has both a field and a method named `{name}`",
                    m.model
                ),
            ));
        }
        if m.decl.params.iter().any(|p| p.name == "self") {
            return Err(parse_err(
                m.decl.line,
                format!("Method `{name}` cannot name a parameter `self`: the record is `self`"),
            ));
        }
        by_name.entry(name.clone()).or_default().push(m);
    }
    let mut table: HashMap<String, MethodInfo> = HashMap::new();
    let mut dispatchers = Vec::new();
    for (name, decls) in &by_name {
        let first = decls[0];
        let arity = first.decl.params.len();
        if decls
            .iter()
            .any(|d| d.decl.params.len() != arity || d.is_value != first.is_value)
        {
            return Err(parse_err(
                first.decl.line,
                format!(
                    "Method `{name}` must take the same number of parameters and be of the same \
                     kind (`= value` or a block) in every model that declares it"
                ),
            ));
        }
        let target_fn = if decls.len() == 1 {
            method_fn_name(&first.model, name)
        } else {
            let fn_name = format!("__m_{name}");
            dispatchers.push(dispatcher(&fn_name, name, decls));
            if first.is_value {
                value_dispatchers.insert(fn_name.clone());
            }
            fn_name
        };
        table.insert(
            name.clone(),
            MethodInfo {
                target_fn,
                is_value: first.is_value,
                arity,
            },
        );
    }
    for m in methods {
        let fields: HashSet<String> = fields_of
            .get(&m.model)
            .map(|f| f.iter().cloned().collect())
            .unwrap_or_default();
        let mut f = m.decl;
        let line = f.line;
        let mut shadow: HashSet<String> = f.params.iter().map(|p| p.name.clone()).collect();
        collect_bound_names(&f.body, &mut shadow);
        let fields: HashSet<String> = fields.difference(&shadow).cloned().collect();
        let siblings: HashSet<String> = own
            .get(&m.model)
            .map(|s| s.difference(&shadow).cloned().collect())
            .unwrap_or_default();
        rewrite_self_refs(&mut f.body, &fields, &siblings);
        if !m.is_value {
            seal_block_method(&mut f.body, &m.model, &f.name)?;
            f.body.push(Stmt::Return {
                value: Some(Expr::Var("self".into(), line)),
                line,
            });
        }
        f.params.insert(
            0,
            ParamDecl {
                name: "self".into(),
                ty: Some(TypeAnn::Model(m.model.clone())),
            },
        );
        f.name = method_fn_name(&m.model, &f.name);
        program.functions.push(f);
    }
    program.functions.extend(dispatchers);
    for f in &mut program.functions {
        rewrite_method_calls(&mut f.body, &table)?;
    }
    for r in &mut program.routes {
        rewrite_method_calls(&mut r.body, &table)?;
    }
    rewrite_method_calls(&mut program.top_stmts, &table)?;
    Ok(value_dispatchers)
}

/// `fn __m_name(self, a0, ...)` that calls the method of the model `type(self)` names.
fn dispatcher(fn_name: &str, method: &str, decls: &[&MethodDecl]) -> FnDecl {
    let line = decls[0].decl.line;
    let var = |n: &str| Expr::Var(n.to_string(), line);
    let arg_names: Vec<String> = (0..decls[0].decl.params.len())
        .map(|i| format!("__a{i}"))
        .collect();
    let type_of_self = Expr::Call {
        name: "type".into(),
        args: vec![var("self")],
        line,
    };
    let mut body: Vec<Stmt> = decls
        .iter()
        .map(|d| {
            let mut args = vec![var("self")];
            args.extend(arg_names.iter().map(|a| var(a)));
            Stmt::If {
                cond: Expr::Binary {
                    op: BinOp::Eq,
                    left: Box::new(type_of_self.clone()),
                    right: Box::new(Expr::StrLit(d.model.clone(), line)),
                    line,
                },
                then_body: vec![Stmt::Return {
                    value: Some(Expr::Call {
                        name: method_fn_name(&d.model, method),
                        args,
                        line,
                    }),
                    line,
                }],
                else_body: Vec::new(),
                line,
            }
        })
        .collect();
    body.push(Stmt::Raise {
        value: Expr::Binary {
            op: BinOp::Add,
            left: Box::new(Expr::StrLit(format!("No method `{method}` on "), line)),
            right: Box::new(type_of_self),
            line,
        },
        line,
    });
    let mut params = vec![ParamDecl {
        name: "self".into(),
        ty: None,
    }];
    params.extend(
        arg_names
            .into_iter()
            .map(|name| ParamDecl { name, ty: None }),
    );
    FnDecl {
        name: fn_name.to_string(),
        params,
        return_type: None,
        capabilities: decls
            .iter()
            .fold(ahsare_ast::CapabilityMask::PURE, |acc, d| {
                acc | d.decl.capabilities
            }),
        body,
        line,
    }
}

/// Names a method body binds itself (`let`, loop and comprehension variables, `except` names);
/// they shadow the record's fields.
fn collect_bound_names(stmts: &[Stmt], out: &mut HashSet<String>) {
    fn in_expr(e: &Expr, out: &mut HashSet<String>) {
        let mut probe = e.clone();
        walk_expr(&mut probe, &mut |x| {
            if let Expr::ListComp { vars, .. } = x {
                out.extend(vars.iter().cloned());
            }
        });
    }
    for s in stmts {
        match s {
            Stmt::Let { name, value, .. } => {
                out.insert(name.clone());
                in_expr(value, out);
            }
            Stmt::For {
                var, iter, body, ..
            } => {
                out.insert(var.clone());
                in_expr(iter, out);
                collect_bound_names(body, out);
            }
            Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                in_expr(cond, out);
                collect_bound_names(then_body, out);
                collect_bound_names(else_body, out);
            }
            Stmt::While { cond, body, .. } => {
                in_expr(cond, out);
                collect_bound_names(body, out);
            }
            Stmt::Try {
                body,
                err_name,
                handler,
                ..
            } => {
                out.extend(err_name.iter().cloned());
                collect_bound_names(body, out);
                collect_bound_names(handler, out);
            }
            Stmt::Assign { value, .. }
            | Stmt::CompoundAssign { value, .. }
            | Stmt::Expr { expr: value, .. }
            | Stmt::Raise { value, .. } => in_expr(value, out),
            Stmt::Return { value, .. } => {
                if let Some(v) = value {
                    in_expr(v, out);
                }
            }
            Stmt::IndexAssign {
                target,
                index,
                value,
                ..
            } => {
                in_expr(target, out);
                in_expr(index, out);
                in_expr(value, out);
            }
            Stmt::FieldAssign { target, value, .. } => {
                in_expr(target, out);
                in_expr(value, out);
            }
            Stmt::Break { .. } | Stmt::Continue { .. } => {}
        }
    }
}

/// Inside a method: a field name reads and writes `self.field`, and a bare call of a sibling
/// method becomes `self.method(...)`.
fn rewrite_self_refs(stmts: &mut [Stmt], fields: &HashSet<String>, siblings: &HashSet<String>) {
    let mut fix = |e: &mut Expr| match e {
        Expr::Var(name, line) if fields.contains(name.as_str()) => {
            let line = *line;
            *e = Expr::FieldAccess {
                target: Box::new(Expr::Var("self".into(), line)),
                field: std::mem::take(name),
                line,
            };
        }
        Expr::Call { name, args, line } if siblings.contains(name.as_str()) => {
            let line = *line;
            *e = Expr::MethodCall {
                target: Box::new(Expr::Var("self".into(), line)),
                method: std::mem::take(name),
                args: std::mem::take(args),
                line,
            };
        }
        _ => {}
    };
    walk_stmts(stmts, &mut fix);
    fn assigns(stmts: &mut [Stmt], fields: &HashSet<String>) {
        for s in stmts.iter_mut() {
            let replacement = match s {
                Stmt::Assign { name, value, line } if fields.contains(name.as_str()) => {
                    Some((std::mem::take(name), None, value, *line))
                }
                Stmt::CompoundAssign {
                    name,
                    op,
                    value,
                    line,
                } if fields.contains(name.as_str()) => {
                    Some((std::mem::take(name), Some(*op), value, *line))
                }
                _ => None,
            };
            if let Some((field, op, value, line)) = replacement {
                let value = std::mem::replace(value, Expr::UnitLit(line));
                *s = Stmt::FieldAssign {
                    target: Expr::Var("self".into(), line),
                    field,
                    op,
                    value,
                    line,
                };
                continue;
            }
            match s {
                Stmt::If {
                    then_body,
                    else_body,
                    ..
                } => {
                    assigns(then_body, fields);
                    assigns(else_body, fields);
                }
                Stmt::While { body, .. } | Stmt::For { body, .. } => assigns(body, fields),
                Stmt::Try { body, handler, .. } => {
                    assigns(body, fields);
                    assigns(handler, fields);
                }
                _ => {}
            }
        }
    }
    assigns(stmts, fields);
}

/// A block method hands back the updated record: a bare `return` returns `self`, and
/// returning a value is refused (that is what `fn name(...) = value` is for).
fn seal_block_method(stmts: &mut [Stmt], model: &str, method: &str) -> Result<(), LangError> {
    for s in stmts.iter_mut() {
        match s {
            Stmt::Return { value: None, line } => {
                let line = *line;
                *s = Stmt::Return {
                    value: Some(Expr::Var("self".into(), line)),
                    line,
                };
            }
            Stmt::Return {
                value: Some(_),
                line,
            } => {
                return Err(parse_err(
                    *line,
                    format!(
                        "Method `{method}` of `{model}` updates the record and cannot return a \
                         value; declare `fn {method}(...) = value` for a method that computes one"
                    ),
                ))
            }
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                seal_block_method(then_body, model, method)?;
                seal_block_method(else_body, model, method)?;
            }
            Stmt::While { body, .. } | Stmt::For { body, .. } => {
                seal_block_method(body, model, method)?
            }
            Stmt::Try { body, handler, .. } => {
                seal_block_method(body, model, method)?;
                seal_block_method(handler, model, method)?;
            }
            _ => {}
        }
    }
    Ok(())
}

/// The record a block method updates must be a variable, field or element.
fn store_back(target: Expr, value: Expr, line: usize, method: &str) -> Result<Stmt, LangError> {
    match target {
        Expr::Var(name, _) => Ok(Stmt::Assign { name, value, line }),
        Expr::FieldAccess { target, field, .. } => Ok(Stmt::FieldAssign {
            target: *target,
            field,
            op: None,
            value,
            line,
        }),
        Expr::Index { target, index, .. } => Ok(Stmt::IndexAssign {
            target: *target,
            index: *index,
            op: None,
            value,
            line,
        }),
        _ => Err(parse_err(
            line,
            format!("`{method}` updates its record, so call it on a variable, field or element"),
        )),
    }
}

/// Rewrites method calls: a block method called on its own line updates its receiver; a value
/// method anywhere becomes a call; a block method inside an expression is refused.
fn rewrite_method_calls(
    stmts: &mut [Stmt],
    table: &HashMap<String, MethodInfo>,
) -> Result<(), LangError> {
    for s in stmts.iter_mut() {
        if let Stmt::Expr { expr, line } = s {
            let line = *line;
            let inner = match expr {
                Expr::Call { name, args, .. } if name == SHOW_MARK && args.len() == 1 => {
                    &mut args[0]
                }
                other => other,
            };
            if let Expr::MethodCall {
                target,
                method,
                args,
                ..
            } = inner
            {
                if let Some(info) = table.get(method.as_str()).filter(|i| !i.is_value) {
                    check_arity(method, info, args.len(), line)?;
                    let mut call_args = vec![(**target).clone()];
                    call_args.append(args);
                    let mut call = Expr::Call {
                        name: info.target_fn.clone(),
                        args: call_args,
                        line,
                    };
                    rewrite_method_exprs(&mut call, table)?;
                    let target = std::mem::replace(target.as_mut(), Expr::UnitLit(line));
                    *s = store_back(target, call, line, method)?;
                    continue;
                }
            }
        }
        match s {
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                rewrite_method_calls(then_body, table)?;
                rewrite_method_calls(else_body, table)?;
            }
            Stmt::While { body, .. } | Stmt::For { body, .. } => rewrite_method_calls(body, table)?,
            Stmt::Try { body, handler, .. } => {
                rewrite_method_calls(body, table)?;
                rewrite_method_calls(handler, table)?;
            }
            _ => {}
        }
        for e in own_exprs(s) {
            rewrite_method_exprs(e, table)?;
        }
    }
    Ok(())
}

fn check_arity(
    method: &str,
    info: &MethodInfo,
    given: usize,
    line: usize,
) -> Result<(), LangError> {
    if given != info.arity {
        return Err(parse_err(
            line,
            format!(
                "Method `{method}` takes {} argument(s), got {given}",
                info.arity
            ),
        ));
    }
    Ok(())
}

/// The expressions a statement holds directly (not those of the blocks it contains).
fn own_exprs(s: &mut Stmt) -> Vec<&mut Expr> {
    match s {
        Stmt::Let { value, .. }
        | Stmt::Assign { value, .. }
        | Stmt::CompoundAssign { value, .. }
        | Stmt::Expr { expr: value, .. }
        | Stmt::Raise { value, .. } => vec![value],
        Stmt::IndexAssign {
            target,
            index,
            value,
            ..
        } => vec![target, index, value],
        Stmt::FieldAssign { target, value, .. } => vec![target, value],
        Stmt::If { cond, .. } | Stmt::While { cond, .. } => vec![cond],
        Stmt::For { iter, .. } => vec![iter],
        Stmt::Return { value, .. } => value.iter_mut().collect(),
        Stmt::Try { .. } | Stmt::Break { .. } | Stmt::Continue { .. } => Vec::new(),
    }
}

/// Value-method calls (`x.total()` and paren-less `x.total`) inside an expression.
fn rewrite_method_exprs(
    e: &mut Expr,
    table: &HashMap<String, MethodInfo>,
) -> Result<(), LangError> {
    let mut failure = None;
    walk_expr(e, &mut |x| {
        if failure.is_some() {
            return;
        }
        let (target, method, args, line) = match x {
            Expr::MethodCall {
                target,
                method,
                args,
                line,
            } => (target, method.as_str(), std::mem::take(args), *line),
            Expr::FieldAccess {
                target,
                field,
                line,
            } if table.get(field.as_str()).is_some_and(|i| i.arity == 0) => {
                (target, field.as_str(), Vec::new(), *line)
            }
            _ => return,
        };
        let Some(info) = table.get(method) else {
            if let Expr::MethodCall { args: slot, .. } = x {
                *slot = args;
            }
            return;
        };
        if !info.is_value {
            failure = Some(parse_err(
                line,
                format!("`{method}` updates its record and has no value; call it on its own line"),
            ));
            return;
        }
        if let Err(e) = check_arity(method, info, args.len(), line) {
            failure = Some(e);
            return;
        }
        let mut call_args = vec![std::mem::replace(target.as_mut(), Expr::UnitLit(line))];
        call_args.extend(args);
        *x = Expr::Call {
            name: info.target_fn.clone(),
            args: call_args,
            line,
        };
    });
    failure.map_or(Ok(()), Err)
}
