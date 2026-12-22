//! What a function does to the values it is given.
//!
//! A function that changes a list, map or record it received (`xs.add(v)`, `m[k] = v`,
//! `p.x = 1`, or passing it on to a function that does) changes the caller's value: the call
//! `fill(xs)` leaves the new items in the caller's `xs`, as a Python programmer expects.
//! Values are still never shared between names; the engines get this effect by lending the
//! caller's variable, field or element to the function for the time of the call.
//!
//! This module decides, before the program runs, which parameters need that treatment, so a
//! call of any other function costs what it did before. Every engine uses the same answer.
//!
//! * A parameter is **lent** when the function's body changes it in place anywhere, or hands
//!   it to a lent parameter of another function.
//! * Assigning the parameter a new value (`xs = []`, `xs += [1]`, `let xs = ...` at the top of
//!   the body) **disconnects** it: the caller keeps the value as it was at that moment and the
//!   function goes on with its own. `rebinds` lists the lent parameters with such a statement.
//! * `touches` is every variable name the function, or anything it calls, mentions. A caller
//!   that lends a script-level variable the function can also reach by name gives it a copy
//!   and stores the result when the call returns.

use crate::ast::*;
use crate::stdlib;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// Prefix of the functions record methods become (see `desugar.rs`).
const METHOD_FN_PREFIX: &str = "__m_";

#[derive(Debug, Default)]
pub(crate) struct FnEffects {
    /// Per parameter: the function changes the value it is given in place.
    pub(crate) lent: Vec<bool>,
    /// Lent parameters the body also assigns a new value somewhere.
    pub(crate) rebinds: HashSet<String>,
    /// Variable names the function or anything it calls mentions.
    pub(crate) touches: HashSet<String>,
}

impl FnEffects {
    pub(crate) fn lends_any(&self) -> bool {
        self.lent.iter().any(|l| *l)
    }
}

/// Whether the program was read by Python's rules: its script starts with their mark.
pub(crate) fn reads_as_python(program: &Program) -> bool {
    program.top_stmts.iter().take(500).any(|s| {
        matches!(s, Stmt::Expr { expr: Expr::Call { name, .. }, .. }
            if name == crate::pyrt::ORDER_FN)
    })
}

/// The variable a place expression (`xs`, `xs[i]`, `p.items[0]`) starts from.
pub(crate) fn place_root(expr: &Expr) -> Option<&str> {
    match expr {
        Expr::Var(name, _) => Some(name),
        Expr::Index { target, .. } | Expr::FieldAccess { target, .. } => place_root(target),
        _ => None,
    }
}

/// `acc = __m_Account_deposit(acc, 50)`: what `acc.deposit(50)` on its own line becomes. It
/// updates `acc` in place rather than giving the name a new value.
pub(crate) fn is_method_store_back(name: &str, value: &Expr) -> bool {
    matches!(value, Expr::Call { name: callee, args, .. }
        if callee.starts_with(METHOD_FN_PREFIX)
            && matches!(args.first(), Some(Expr::Var(first, _)) if first == name))
}

#[derive(Default)]
struct Facts {
    /// Roots of the places the body changes in place.
    changed: HashSet<String>,
    /// Names given a new value (`x = ...`, `x += ...`, `let x = ...`).
    assigned: HashSet<String>,
    /// Every variable name mentioned.
    mentions: HashSet<String>,
    /// Calls of other functions: the callee and the root of each argument that is a place.
    calls: Vec<(String, Vec<Option<String>>)>,
}

impl Facts {
    fn stmts(&mut self, stmts: &[Stmt]) {
        for stmt in stmts {
            self.stmt(stmt);
        }
    }

    fn change(&mut self, target: &Expr) {
        if let Some(root) = place_root(target) {
            self.changed.insert(root.to_string());
        }
    }

    fn stmt(&mut self, stmt: &Stmt) {
        match stmt {
            Stmt::Let { name, value, .. } => {
                self.mentions.insert(name.clone());
                self.assigned.insert(name.clone());
                self.expr(value);
            }
            Stmt::Assign { name, value, .. } => {
                self.mentions.insert(name.clone());
                if is_method_store_back(name, value) {
                    self.changed.insert(name.clone());
                } else {
                    self.assigned.insert(name.clone());
                }
                self.expr(value);
            }
            Stmt::CompoundAssign { name, value, .. } => {
                self.mentions.insert(name.clone());
                self.assigned.insert(name.clone());
                self.expr(value);
            }
            Stmt::IndexAssign {
                target,
                index,
                value,
                ..
            } => {
                self.change(target);
                self.expr(target);
                self.expr(index);
                self.expr(value);
            }
            Stmt::FieldAssign { target, value, .. } => {
                self.change(target);
                self.expr(target);
                self.expr(value);
            }
            Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                self.expr(cond);
                self.stmts(then_body);
                self.stmts(else_body);
            }
            Stmt::While { cond, body, .. } => {
                self.expr(cond);
                self.stmts(body);
            }
            Stmt::For {
                var, iter, body, ..
            } => {
                self.mentions.insert(var.clone());
                self.expr(iter);
                self.stmts(body);
            }
            Stmt::Return { value, .. } => {
                if let Some(v) = value {
                    self.expr(v);
                }
            }
            Stmt::Expr { expr, .. } => self.expr(expr),
            Stmt::Try {
                body,
                err_name,
                handler,
                ..
            } => {
                if let Some(n) = err_name {
                    self.mentions.insert(n.clone());
                }
                self.stmts(body);
                self.stmts(handler);
            }
            Stmt::Raise { value, .. } => self.expr(value),
            Stmt::Break { .. } | Stmt::Continue { .. } => {}
        }
    }

    fn expr(&mut self, expr: &Expr) {
        match expr {
            Expr::IntLit(..)
            | Expr::FloatLit(..)
            | Expr::BoolLit(..)
            | Expr::StrLit(..)
            | Expr::UnitLit(..)
            | Expr::QtyLit { .. } => {}
            Expr::StrInterp(parts, _) => {
                for part in parts {
                    if let InterpPart::Expr(e) = part {
                        self.expr(e);
                    }
                }
            }
            Expr::Var(name, _) => {
                self.mentions.insert(name.clone());
            }
            Expr::Unary { expr, .. } | Expr::Secret { expr, .. } => self.expr(expr),
            Expr::Binary { left, right, .. } => {
                self.expr(left);
                self.expr(right);
            }
            Expr::Call { name, args, .. } => {
                self.calls.push((
                    name.clone(),
                    args.iter()
                        .map(|a| place_root(a).map(str::to_string))
                        .collect(),
                ));
                for a in args {
                    self.expr(a);
                }
            }
            Expr::Print { args, .. } | Expr::ListLit(args, _) => {
                for a in args {
                    self.expr(a);
                }
            }
            Expr::Cond {
                cond,
                then_expr,
                else_expr,
                ..
            } => {
                self.expr(cond);
                self.expr(then_expr);
                self.expr(else_expr);
            }
            Expr::ListComp {
                item,
                vars,
                iter,
                cond,
                ..
            } => {
                self.mentions.extend(vars.iter().cloned());
                self.expr(item);
                self.expr(iter);
                if let Some(c) = cond {
                    self.expr(c);
                }
            }
            Expr::MapLit(entries, _) => {
                for (k, v) in entries {
                    self.expr(k);
                    self.expr(v);
                }
            }
            Expr::Range { start, end, .. } => {
                self.expr(start);
                self.expr(end);
            }
            Expr::Index { target, index, .. } => {
                self.expr(target);
                self.expr(index);
            }
            Expr::FieldAccess { target, .. } => self.expr(target),
            Expr::MethodCall {
                target,
                method,
                args,
                ..
            } => {
                if stdlib::is_mutating_list_method(method) {
                    self.change(target);
                }
                self.expr(target);
                for a in args {
                    self.expr(a);
                }
            }
            Expr::ModelInit { fields, .. } => {
                for (_, v) in fields {
                    self.expr(v);
                }
            }
        }
    }
}

/// The effects of every function of `program`, by name (the first declaration of a name is
/// the one that is called).
pub(crate) fn analyze(program: &Program) -> HashMap<String, Arc<FnEffects>> {
    // One object under all its names (docs/DESIGN_V69.md): a function is given the object
    // itself, so nothing is lent and nothing comes back.
    analyze_with(program, reads_as_python(program))
}

/// [`analyze`] with every parameter a function changes marked, whatever the rules: the
/// interpreter moves a caller's own variable into such a call and back, which is quicker
/// than one more holder and, of one object, the same.
pub(crate) fn analyze_changes(program: &Program) -> HashMap<String, Arc<FnEffects>> {
    analyze_with(program, false)
}

fn analyze_with(program: &Program, one_object: bool) -> HashMap<String, Arc<FnEffects>> {
    let mut order: Vec<&FnDecl> = Vec::new();
    let mut index: HashMap<&str, usize> = HashMap::new();
    for f in &program.functions {
        if !index.contains_key(f.name.as_str()) {
            index.insert(f.name.as_str(), order.len());
            order.push(f);
        }
    }
    let facts: Vec<Facts> = order
        .iter()
        .map(|f| {
            let mut facts = Facts::default();
            facts.stmts(&f.body);
            facts
        })
        .collect();

    let mut lent: Vec<Vec<bool>> = order
        .iter()
        .zip(&facts)
        .map(|(f, facts)| {
            f.params
                .iter()
                .map(|p| !one_object && facts.changed.contains(&p.name))
                .collect()
        })
        .collect();
    // A function's own parameters are its locals; any other name may be a script-level one.
    let mut touches: Vec<HashSet<String>> = order
        .iter()
        .zip(&facts)
        .map(|(f, facts)| {
            facts
                .mentions
                .iter()
                .filter(|n| !f.params.iter().any(|p| &p.name == *n))
                .cloned()
                .collect()
        })
        .collect();

    // Effects travel from callee to caller until nothing changes.
    loop {
        let mut changed = false;
        for (i, f) in order.iter().enumerate() {
            for (callee, roots) in &facts[i].calls {
                let Some(&j) = index.get(callee.as_str()) else {
                    continue;
                };
                for (k, root) in roots.iter().enumerate() {
                    let Some(root) = root else { continue };
                    if !lent[j].get(k).copied().unwrap_or(false) {
                        continue;
                    }
                    if let Some(p) = f.params.iter().position(|p| &p.name == root) {
                        if !lent[i][p] {
                            lent[i][p] = true;
                            changed = true;
                        }
                    }
                }
                if i != j {
                    let extra: Vec<String> = touches[j]
                        .iter()
                        .filter(|n| !touches[i].contains(*n))
                        .cloned()
                        .collect();
                    if !extra.is_empty() {
                        touches[i].extend(extra);
                        changed = true;
                    }
                }
            }
        }
        if !changed {
            break;
        }
    }

    order
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let rebinds = f
                .params
                .iter()
                .zip(&lent[i])
                .filter(|(p, l)| **l && facts[i].assigned.contains(&p.name))
                .map(|(p, _)| p.name.clone())
                .collect();
            (
                f.name.clone(),
                Arc::new(FnEffects {
                    lent: lent[i].clone(),
                    rebinds,
                    touches: std::mem::take(&mut touches[i]),
                }),
            )
        })
        .collect()
}
