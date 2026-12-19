//! Warnings for `ahsare check --json`: patterns that are valid but likely mistakes in short,
//! implicit code (design review D07). They never make a check fail.
//!
//! * `shadowed_it`: a nameless loop or `where` inside another one. Both bind `it`, so the
//!   inner `it` hides the outer one and a reader cannot tell which row a line reads. Name the
//!   inner variable.
//! * `unused_assignment`: a name assigned in a scope and never read there, while a name one
//!   edit away is read. Assigning declares a name on first use, so a misspelt assignment
//!   (`totl = totl + x`) would otherwise silently create a new variable.

//! * `missing_return`: a function that returns a value on one path and can reach its end on
//!   another. There a call gives `()`, and the error surfaces later, far from the cause.
//! * `value_not_returned`: a function without any `return value` whose call is used as a
//!   value. Its last line, when that is a value, prints instead of returning.
//! * `call_result_printed`: a line that is only a call of a function which returns a value and
//!   also changes what it is given (`take(parser)`). A line that is only a value prints it, so
//!   the result lands in the output although the call was made for its effect.
//! * `local_hides_script_name`: `best = v` inside a function that has read the script's
//!   `best` before. The assignment makes a local and the script's variable keeps its value.
//! * `comment_after_value`: `total // count`. `//` starts a comment, so the line is `total`
//!   alone; in Python it would be a division. (`// 2`, with a number, is an error.)

use crate::ast::{Expr, Program, Stmt};
use crate::desugar::{walk_expr, walk_stmts};
use crate::parser::IT;
use serde_json::{json, Value as Json};
use std::collections::{BTreeSet, HashSet};

/// All warnings for `program`, ordered by line.
pub(crate) fn lint(program: &Program, source: &str) -> Vec<Json> {
    let mut lines_it = BTreeSet::new();
    let mut scopes: Vec<(Vec<String>, Vec<Stmt>)> = Vec::new();
    for f in &program.functions {
        if f.name.starts_with("__") {
            continue;
        }
        shadowed_it(&f.body, &mut lines_it);
        let params = f.params.iter().map(|p| p.name.clone()).collect();
        scopes.push((params, f.body.clone()));
    }
    for r in &program.routes {
        shadowed_it(&r.body, &mut lines_it);
    }
    shadowed_it(&program.top_stmts, &mut lines_it);

    let mut out: Vec<(usize, Json)> = lines_it
        .into_iter()
        .map(|line| {
            (
                line,
                json!({
                    "severity": "warning",
                    "kind": "shadowed_it",
                    "line": line,
                    "message": "this nameless loop is inside another one, so its `it` hides the outer `it`",
                    "help": "name the inner loop variable (`for row in ...`, `[x for x in ...]`)",
                }),
            )
        })
        .collect();

    // Names the functions read count as reads of the script's globals.
    let mut fn_reads = HashSet::new();
    for (_, body) in &scopes {
        fn_reads.extend(reads(body));
    }
    let mut top = program.top_stmts.clone();
    let globals: Vec<Stmt> = program
        .globals
        .iter()
        .map(|g| Stmt::Let {
            name: g.name.clone(),
            ty: None,
            value: g.init.clone(),
            line: g.line,
        })
        .collect();
    top.splice(0..0, globals);
    for (params, body, extra) in scopes
        .iter()
        .map(|(p, b)| (p.clone(), b.clone(), HashSet::new()))
        .chain(std::iter::once((Vec::new(), top, fn_reads)))
    {
        out.extend(unused_assignments(&params, &body, &extra));
    }
    out.extend(return_warnings(program, source));
    out.extend(hidden_script_names(program));
    out.extend(printed_calls(program, source));
    out.sort_by_key(|(line, _)| *line);
    out.into_iter().map(|(_, w)| w).collect()
}

/// `missing_return` and `value_not_returned` (see the module text).
fn return_warnings(program: &Program, source: &str) -> Vec<(usize, Json)> {
    use crate::repair::{can_end_without_value, returns_a_value, runs_out_at};
    // Where the result of a call of each function is used: every call that is not a statement
    // of its own.
    let mut used: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let mut note = |stmts: &[Stmt]| {
        let mut copy = stmts.to_vec();
        let bare: HashSet<usize> = bare_calls(&copy);
        walk_stmts(&mut copy, &mut |e| {
            let at = e as *const Expr as usize;
            if let Expr::Call { name, line, .. } = e {
                if !bare.contains(&at) {
                    used.entry(name.clone()).or_insert(*line);
                }
            }
        });
    };
    for f in &program.functions {
        note(&f.body);
    }
    note(&program.top_stmts);

    let mut out = Vec::new();
    for f in program
        .functions
        .iter()
        .filter(|f| !f.name.starts_with("__"))
    {
        if !can_end_without_value(f) {
            continue;
        }
        let end = runs_out_at(f);
        let name = &f.name;
        if returns_a_value(&f.body) {
            out.push((
                f.line,
                json!({
                    "severity": "warning",
                    "kind": "missing_return",
                    "line": f.line,
                    "message": format!("`{name}` returns a value on some paths but can reach its end (line {end}) without `return`; a call that ends there gives `()`"),
                    "help": format!("end `{name}` with a `return value` (or a `raise`) for the case that reaches line {end}"),
                }),
            ));
        } else if let Some(at) = used.get(name) {
            // A value line reaches this pass as a print: the text tells the two apart.
            let text = source
                .lines()
                .nth(end.saturating_sub(1))
                .unwrap_or("")
                .trim_start();
            let written_print = ["print(", "yaz(", "print ", "yaz "]
                .iter()
                .any(|p| text.starts_with(p));
            let last_is_value = !written_print
                && matches!(
                    f.body.last(),
                    Some(Stmt::Expr { expr: Expr::Print { .. }, line }) if *line == end
                );
            let (message, help) = if last_is_value {
                (
                    format!("`{name}` has no `return`: its last line (line {end}) prints its value and the call on line {at} gets `()`"),
                    format!("write `return` before the value on line {end}"),
                )
            } else {
                (
                    format!("the call of `{name}` on line {at} is used as a value, but `{name}` has no `return value`: the call gives `()`"),
                    format!("add `return value` to `{name}`, or do not use the result of the call"),
                )
            };
            out.push((
                f.line,
                json!({
                    "severity": "warning",
                    "kind": "value_not_returned",
                    "line": f.line,
                    "message": message,
                    "help": help,
                }),
            ));
        }
    }
    out
}

/// `call_result_printed` (see the module text).
fn printed_calls(program: &Program, source: &str) -> Vec<(usize, Json)> {
    let effects = crate::effects::analyze(program);
    let lines: Vec<&str> = source.lines().collect();
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut visit = |s: &Stmt| {
        let Stmt::Expr {
            expr: Expr::Print { args, line },
            ..
        } = s
        else {
            return;
        };
        let [Expr::Call { name, .. }] = args.as_slice() else {
            return;
        };
        if !effects.get(name).is_some_and(|e| e.lends_any()) || !seen.insert(*line) {
            return;
        }
        // A value line reaches this pass as a print: the text tells the two apart.
        let text = lines
            .get(line.saturating_sub(1))
            .map_or("", |t| t.trim_start());
        if ["print(", "yaz(", "print ", "yaz "]
            .iter()
            .any(|p| text.starts_with(p))
        {
            return;
        }
        out.push((
            *line,
            json!({
                "severity": "warning",
                "kind": "call_result_printed",
                "line": line,
                "message": format!("this line prints what `{name}` returns: a line that is only a value prints it, and `{name}` returns a value. `{name}` also changes what it is given, so the call looks made for that"),
                "help": format!("to call `{name}` without printing its result write `_ = {name}(...)`"),
            }),
        ));
    };
    fn each(stmts: &[Stmt], f: &mut dyn FnMut(&Stmt)) {
        for s in stmts {
            f(s);
            match s {
                Stmt::If {
                    then_body,
                    else_body,
                    ..
                } => {
                    each(then_body, f);
                    each(else_body, f);
                }
                Stmt::While { body, .. } | Stmt::For { body, .. } => each(body, f),
                Stmt::Try { body, handler, .. } => {
                    each(body, f);
                    each(handler, f);
                }
                _ => {}
            }
        }
    }
    for func in program
        .functions
        .iter()
        .filter(|f| !f.name.starts_with("__"))
    {
        each(&func.body, &mut visit);
    }
    each(&program.top_stmts, &mut visit);
    out
}

/// The addresses of the calls that are a statement of their own in `stmts`.
fn bare_calls(stmts: &[Stmt]) -> HashSet<usize> {
    let mut out = HashSet::new();
    for s in stmts {
        match s {
            Stmt::Expr { expr, .. } if matches!(expr, Expr::Call { .. }) => {
                out.insert(expr as *const Expr as usize);
            }
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                out.extend(bare_calls(then_body));
                out.extend(bare_calls(else_body));
            }
            Stmt::While { body, .. } | Stmt::For { body, .. } => out.extend(bare_calls(body)),
            Stmt::Try { body, handler, .. } => {
                out.extend(bare_calls(body));
                out.extend(bare_calls(handler));
            }
            _ => {}
        }
    }
    out
}

/// `local_hides_script_name` (see the module text).
fn hidden_script_names(program: &Program) -> Vec<(usize, Json)> {
    let mut script: HashSet<String> = program.globals.iter().map(|g| g.name.clone()).collect();
    for s in &program.top_stmts {
        if let Stmt::Let { name, .. } | Stmt::Assign { name, .. } = s {
            script.insert(name.clone());
        }
    }
    let declared: HashSet<&str> = program.globals.iter().map(|g| g.name.as_str()).collect();
    let mut out = Vec::new();
    for f in program
        .functions
        .iter()
        .filter(|f| !f.name.starts_with("__"))
    {
        // In the order of the text: a name that is read before the function's first plain
        // assignment to it was read from the script.
        let mut read_first: HashSet<String> = HashSet::new();
        let mut assigned: HashSet<String> = f.params.iter().map(|p| p.name.clone()).collect();
        let mut warned: HashSet<String> = HashSet::new();
        first_uses(&f.body, &mut |name, is_read, line| {
            if !script.contains(name) || declared.contains(name) {
                return;
            }
            if is_read {
                if !assigned.contains(name) {
                    read_first.insert(name.to_string());
                }
            } else {
                if read_first.contains(name) && warned.insert(name.to_string()) {
                    out.push((
                        line,
                        json!({
                            "severity": "warning",
                            "kind": "local_hides_script_name",
                            "line": line,
                            "message": format!("`{name} = ...` in `{}` makes a new local variable; the script's `{name}`, which the function read before, keeps its value", f.name),
                            "help": format!("to change the script's `{name}`: return the new value and assign it at the call (`{name} = {}(...)`), or keep it in a list or map the function changes in place; `{name} += ...` also updates the script's variable", f.name),
                        }),
                    ));
                }
                assigned.insert(name.to_string());
            }
        });
    }
    out
}

/// Calls `f(name, is_read, line)` for every variable read and every plain assignment in
/// `stmts`, in the order of the text; the value of an assignment comes before its target.
fn first_uses(stmts: &[Stmt], f: &mut dyn FnMut(&str, bool, usize)) {
    fn reads_of(e: &Expr, line: usize, f: &mut dyn FnMut(&str, bool, usize)) {
        let mut copy = e.clone();
        walk_expr(&mut copy, &mut |e| {
            if let Expr::Var(name, _) = e {
                f(name, true, line);
            }
        });
    }
    for s in stmts {
        let line = s.line();
        match s {
            Stmt::Let { name, value, .. } | Stmt::Assign { name, value, .. } => {
                reads_of(value, line, f);
                f(name, false, line);
            }
            Stmt::CompoundAssign { name, value, .. } => {
                reads_of(value, line, f);
                f(name, true, line);
            }
            Stmt::IndexAssign {
                target,
                index,
                value,
                ..
            } => {
                reads_of(target, line, f);
                reads_of(index, line, f);
                reads_of(value, line, f);
            }
            Stmt::FieldAssign { target, value, .. } => {
                reads_of(target, line, f);
                reads_of(value, line, f);
            }
            Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                reads_of(cond, line, f);
                first_uses(then_body, f);
                first_uses(else_body, f);
            }
            Stmt::While { cond, body, .. } => {
                reads_of(cond, line, f);
                first_uses(body, f);
            }
            Stmt::For {
                var, iter, body, ..
            } => {
                reads_of(iter, line, f);
                f(var, false, 0);
                first_uses(body, f);
            }
            Stmt::Return { value, .. } => {
                if let Some(v) = value {
                    reads_of(v, line, f);
                }
            }
            Stmt::Expr { expr, .. } | Stmt::Raise { value: expr, .. } => reads_of(expr, line, f),
            Stmt::Try { body, handler, .. } => {
                first_uses(body, f);
                first_uses(handler, f);
            }
            Stmt::Break { .. } | Stmt::Continue { .. } => {}
        }
    }
}

/// Lines of `it` binders nested inside another `it` binder.
fn shadowed_it(stmts: &[Stmt], out: &mut BTreeSet<usize>) {
    let mut stmts = stmts.to_vec();
    // Comprehensions binding `it` whose item or condition holds another one.
    walk_stmts(&mut stmts, &mut |e| {
        if let Expr::ListComp {
            item, vars, cond, ..
        } = e
        {
            if vars.iter().any(|v| v == IT) {
                let mut inner = (**item).clone();
                out.extend(it_comps(&mut inner));
                if let Some(c) = cond {
                    let mut c = (**c).clone();
                    out.extend(it_comps(&mut c));
                }
            }
        }
    });
    // `for it` loops whose body binds `it` again.
    fn loops(stmts: &[Stmt], inside: bool, out: &mut BTreeSet<usize>) {
        for s in stmts {
            match s {
                Stmt::For {
                    var, body, line, ..
                } => {
                    let binds = var == IT;
                    if binds && inside {
                        out.insert(*line);
                    }
                    if binds {
                        let mut b = body.clone();
                        walk_stmts(&mut b, &mut |e| out.extend(own_it_comp(e)));
                    }
                    loops(body, inside || binds, out);
                }
                Stmt::If {
                    then_body,
                    else_body,
                    ..
                } => {
                    loops(then_body, inside, out);
                    loops(else_body, inside, out);
                }
                Stmt::While { body, .. } => loops(body, inside, out),
                Stmt::Try { body, handler, .. } => {
                    loops(body, inside, out);
                    loops(handler, inside, out);
                }
                _ => {}
            }
        }
    }
    loops(&stmts, false, out);
}

fn own_it_comp(e: &Expr) -> Option<usize> {
    match e {
        Expr::ListComp { vars, line, .. } if vars.iter().any(|v| v == IT) => Some(*line),
        _ => None,
    }
}

/// Lines of every comprehension binding `it` inside `e` (`e` itself included).
fn it_comps(e: &mut Expr) -> Vec<usize> {
    let mut found = Vec::new();
    walk_expr(e, &mut |x| found.extend(own_it_comp(x)));
    found
}

/// Every name `stmts` read (variables, and the targets of `+=` / `-=`).
fn reads(stmts: &[Stmt]) -> HashSet<String> {
    let mut names = HashSet::new();
    let mut copy = stmts.to_vec();
    walk_stmts(&mut copy, &mut |e| {
        if let Expr::Var(name, _) = e {
            names.insert(name.clone());
        }
    });
    fn compound(stmts: &[Stmt], names: &mut HashSet<String>) {
        for s in stmts {
            match s {
                Stmt::CompoundAssign { name, .. } => {
                    names.insert(name.clone());
                }
                Stmt::If {
                    then_body,
                    else_body,
                    ..
                } => {
                    compound(then_body, names);
                    compound(else_body, names);
                }
                Stmt::While { body, .. } | Stmt::For { body, .. } => compound(body, names),
                Stmt::Try { body, handler, .. } => {
                    compound(body, names);
                    compound(handler, names);
                }
                _ => {}
            }
        }
    }
    compound(stmts, &mut names);
    names
}

/// (name, line) of every plain assignment or declaration in `stmts`.
fn assignments(stmts: &[Stmt], out: &mut Vec<(String, usize)>) {
    for s in stmts {
        match s {
            Stmt::Let { name, line, .. } | Stmt::Assign { name, line, .. } => {
                out.push((name.clone(), *line))
            }
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                assignments(then_body, out);
                assignments(else_body, out);
            }
            Stmt::While { body, .. } | Stmt::For { body, .. } => assignments(body, out),
            Stmt::Try { body, handler, .. } => {
                assignments(body, out);
                assignments(handler, out);
            }
            _ => {}
        }
    }
}

fn unused_assignments(
    params: &[String],
    body: &[Stmt],
    extra_reads: &HashSet<String>,
) -> Vec<(usize, Json)> {
    let mut read = reads(body);
    read.extend(extra_reads.iter().cloned());
    let mut known: Vec<&String> = read.iter().collect();
    known.extend(params.iter());
    let mut assigned = Vec::new();
    assignments(body, &mut assigned);
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for (name, line) in assigned {
        if read.contains(&name) || name.starts_with('_') || !seen.insert(name.clone()) {
            continue;
        }
        let near = known
            .iter()
            .filter(|k| k.as_str() != name && one_edit_apart(k, &name))
            .min()
            .cloned();
        if let Some(near) = near {
            out.push((
                line,
                json!({
                    "severity": "warning",
                    "kind": "unused_assignment",
                    "line": line,
                    "message": format!("`{name}` is assigned but never read; `{near}` is read"),
                    "help": format!("did you mean `{near}`? Assigning a new name declares it"),
                }),
            ));
        }
    }
    out
}

/// Levenshtein distance of at most one, or one swap of neighbouring characters; both names
/// at least three characters long (short names differ by one letter on purpose: `x`, `y`).
fn one_edit_apart(a: &str, b: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if a.len() < 3 || b.len() < 3 || a.len().abs_diff(b.len()) > 1 {
        return false;
    }
    let mut i = 0;
    while i < a.len() && i < b.len() && a[i] == b[i] {
        i += 1;
    }
    let (ra, rb) = (&a[i..], &b[i..]);
    if ra.len() == rb.len() {
        if ra.len() >= 2 && ra[0] == rb[1] && ra[1] == rb[0] && ra[2..] == rb[2..] {
            return true;
        }
        ra.len() <= 1 || ra[1..] == rb[1..]
    } else if ra.len() > rb.len() {
        ra[1..] == *rb
    } else {
        rb[1..] == *ra
    }
}

/// Warnings that need the source text: a `//` comment that reads as the rest of a division
/// (`total // count`, `len(xs) // n`). Ordered by line.
pub(crate) fn lint_source(source: &str) -> Vec<Json> {
    let mut out = Vec::new();
    // Where the tail is made of the program's own names it is a floor division now
    // (docs/DESIGN_V21.md), and nothing is dropped.
    let divisions = if source.contains("//") {
        crate::habits::floor_division_lines(source)
    } else {
        Default::default()
    };
    for (index, text) in source.lines().enumerate() {
        if divisions.contains(&(index + 1)) {
            continue;
        }
        let Some(at) = comment_start(text) else {
            continue;
        };
        let before = text[..at].trim_end();
        let rest = text[at + 2..].trim();
        let after_value = before
            .chars()
            .next_back()
            .is_some_and(|c| c.is_alphanumeric() || c == '_' || c == ')' || c == ']');
        if after_value && is_operand(rest) {
            out.push(json!({
                "severity": "warning",
                "kind": "comment_after_value",
                "line": index + 1,
                "message": format!("`//` starts a comment: `// {rest}` is ignored, not divided by"),
                "help": "integer division is `/`; start the comment with `#` if it is one",
            }));
        }
    }
    out
}

/// Byte position of the `//` that starts a comment on this line, outside any string.
fn comment_start(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut quote = None;
    let mut i = 0;
    while i < bytes.len() {
        match (quote, bytes[i]) {
            (Some(_), b'\\') => i += 1,
            (Some(q), c) if c == q => quote = None,
            (None, b'"' | b'\'') => quote = Some(bytes[i]),
            (None, b'#') => return None,
            (None, b'/') if bytes.get(i + 1) == Some(&b'/') => return Some(i),
            _ => {}
        }
        i += 1;
    }
    None
}

/// One name, field or call with no spaces (`count`, `m.size`, `len(xs)`), closing brackets
/// and a block colon allowed after it: what follows `//` in a division, rarely in a comment.
fn is_operand(rest: &str) -> bool {
    let body = rest.trim_end_matches([')', ']', ':', ',']);
    let (name, call) = match body.split_once('(') {
        Some((name, args)) => (name, Some(args)),
        None => (body, None),
    };
    let named = name.starts_with(|c: char| c.is_alphabetic() || c == '_')
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '.');
    // An all-capitals word is a marker (`// TODO`), not a variable.
    let marker = name.chars().all(|c| c.is_uppercase() || c == '_');
    named && !marker && call.is_none_or(|args| !args.contains(' ') || args.contains(','))
}

#[cfg(test)]
mod tests {
    use super::one_edit_apart;

    #[test]
    fn one_edit_covers_typos_but_not_short_names() {
        assert!(one_edit_apart("total", "totl"));
        assert!(one_edit_apart("total", "totals"));
        assert!(one_edit_apart("total", "totak"));
        assert!(one_edit_apart("total", "toatl"));
        assert!(!one_edit_apart("total", "count"));
        assert!(!one_edit_apart("x", "y"));
        assert!(!one_edit_apart("ab", "ac"));
    }
}
