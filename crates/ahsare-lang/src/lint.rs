//! Warnings for `ahsare check --json`: patterns that are valid but likely mistakes in short,
//! implicit code (design review D07). They never make a check fail.
//!
//! * `shadowed_it`: a nameless loop or `where` inside another one. Both bind `it`, so the
//!   inner `it` hides the outer one and a reader cannot tell which row a line reads. Name the
//!   inner variable.
//! * `unused_assignment`: a name assigned in a scope and never read there, while a name one
//!   edit away is read. Assigning declares a name on first use, so a misspelt assignment
//!   (`totl = totl + x`) would otherwise silently create a new variable.

//! * `comment_after_value`: `total // count`. `//` starts a comment, so the line is `total`
//!   alone; in Python it would be a division. (`// 2`, with a number, is an error.)

use crate::ast::{Expr, Program, Stmt};
use crate::desugar::{walk_expr, walk_stmts};
use crate::parser::IT;
use serde_json::{json, Value as Json};
use std::collections::{BTreeSet, HashSet};

/// All warnings for `program`, ordered by line.
pub(crate) fn lint(program: &Program) -> Vec<Json> {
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
    out.sort_by_key(|(line, _)| *line);
    out.into_iter().map(|(_, w)| w).collect()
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
    for (index, text) in source.lines().enumerate() {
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
