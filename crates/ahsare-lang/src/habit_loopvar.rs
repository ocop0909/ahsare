//! A loop's name keeps its last value after the loop, in a program read by Python's rules
//! (docs/DESIGN_V62.md).
//!
//! In Python `for i in range(3):` gives the one name `i` of the function (or the script) each
//! element in turn, so after the loop `i` is the last one. In Ahsare a loop's name belongs to
//! the loop: when the program also uses that name outside the loop (`i = 5` before it, or a
//! second loop over the same name, or a parameter), the name outside never saw the loop and
//! kept its older value, without a word. Such a loop gets a hidden name of its own and gives
//! the program's name each element as its first line: `for __loop_i_1 in xs: i = __loop_i_1`.

use crate::ast::*;
use crate::desugar::walk_stmts;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) fn loop_names_live_on(program: &mut Program) {
    let mut n = 0usize;
    for f in &mut program.functions {
        let params: BTreeSet<String> = f.params.iter().map(|p| p.name.clone()).collect();
        scope(&mut f.body, &params, &mut n);
    }
    scope(&mut program.top_stmts, &BTreeSet::new(), &mut n);
}

/// One function body or the script: the names its loops share with the rest of it.
fn scope(stmts: &mut [Stmt], params: &BTreeSet<String>, n: &mut usize) {
    // How often each name is a loop's name, and the names given values another way.
    let mut loops: BTreeMap<String, usize> = BTreeMap::new();
    let mut set: BTreeSet<String> = params.clone();
    count(stmts, &mut loops, &mut set);
    let shared: BTreeSet<String> = loops
        .iter()
        .filter(|(name, times)| {
            !name.starts_with("__")
                && name.as_str() != "_"
                && (**times > 1 || set.contains(*name) || read_outside(stmts, name))
        })
        .map(|(name, _)| name.clone())
        .collect();
    if !shared.is_empty() {
        rename(stmts, &shared, n);
    }
}

/// Whether the scope reads `name` anywhere but inside a loop over that same name: after the
/// loop (`return i`), or before it, where Python would read the script's `i` or stop.
fn read_outside(stmts: &[Stmt], name: &str) -> bool {
    fn without_loops(stmts: &mut [Stmt], name: &str) {
        for s in stmts {
            match s {
                Stmt::For { var, body, .. } if var == name => body.clear(),
                Stmt::For { body, .. } | Stmt::While { body, .. } => without_loops(body, name),
                Stmt::If {
                    then_body,
                    else_body,
                    ..
                } => {
                    without_loops(then_body, name);
                    without_loops(else_body, name);
                }
                Stmt::Try { body, handler, .. } => {
                    without_loops(body, name);
                    without_loops(handler, name);
                }
                _ => {}
            }
        }
    }
    let mut copy = stmts.to_vec();
    without_loops(&mut copy, name);
    let mut seen = false;
    walk_stmts(&mut copy, &mut |e| {
        if matches!(e, Expr::Var(n, _) if n == name) {
            seen = true;
        }
    });
    seen
}

fn count(stmts: &[Stmt], loops: &mut BTreeMap<String, usize>, set: &mut BTreeSet<String>) {
    for s in stmts {
        match s {
            Stmt::Let { name, .. }
            | Stmt::Assign { name, .. }
            | Stmt::CompoundAssign { name, .. } => {
                set.insert(name.clone());
            }
            Stmt::For { var, body, .. } => {
                *loops.entry(var.clone()).or_insert(0) += 1;
                count(body, loops, set);
            }
            Stmt::While { body, .. } => count(body, loops, set),
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                count(then_body, loops, set);
                count(else_body, loops, set);
            }
            Stmt::Try {
                body,
                handler,
                err_name,
                ..
            } => {
                if let Some(e) = err_name {
                    set.insert(e.clone());
                }
                count(body, loops, set);
                count(handler, loops, set);
            }
            _ => {}
        }
    }
}

fn rename(stmts: &mut [Stmt], shared: &BTreeSet<String>, n: &mut usize) {
    for s in stmts {
        match s {
            Stmt::For {
                var, body, line, ..
            } => {
                rename(body, shared, n);
                if shared.contains(var.as_str()) {
                    *n += 1;
                    let hidden = format!("__loop_{var}_{n}");
                    let name = std::mem::replace(var, hidden.clone());
                    body.insert(
                        0,
                        Stmt::Assign {
                            name,
                            value: Expr::Var(hidden, *line),
                            line: *line,
                        },
                    );
                }
            }
            Stmt::While { body, .. } => rename(body, shared, n),
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                rename(then_body, shared, n);
                rename(else_body, shared, n);
            }
            Stmt::Try { body, handler, .. } => {
                rename(body, shared, n);
                rename(handler, shared, n);
            }
            _ => {}
        }
    }
}
