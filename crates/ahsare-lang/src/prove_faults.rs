//! Planted faults for `ahsare prove --faults` (see `docs/DESIGN_V20.md`): the small changes
//! of a function body a slip of the pen makes, one at a time.
//!
//! A function whose lines are all proved is not thereby right: the lines may say too little.
//! A fault that is planted in the body and still leaves every line proved shows what the
//! lines do not notice. This file only finds the places and makes the change; the verdict
//! on each changed body is [`crate::prove_report`]'s.

use crate::ast::{BinOp, CompoundOp, Expr, Stmt};
use crate::prove::is_mark;

/// One planted fault: where it is and what was changed, in words for the report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Fault {
    pub line: usize,
    pub what: String,
}

/// Walks a body and counts the places a fault can be planted. With `plant` set to a number,
/// the place with that number is changed; every place is described in `found`.
struct Walk {
    next: usize,
    plant: Option<usize>,
    found: Vec<Fault>,
}

impl Walk {
    /// A place: returns whether this is the one to change.
    fn place(&mut self, line: usize, what: String) -> bool {
        let here = self.plant == Some(self.next);
        self.next += 1;
        self.found.push(Fault { line, what });
        here
    }

    fn body(&mut self, stmts: &mut Vec<Stmt>) {
        let mut i = 0;
        while i < stmts.len() {
            if marker(&stmts[i]) {
                i += 1;
                continue;
            }
            // A statement that only changes something can be forgotten. One that declares a
            // name, returns or branches cannot be left out without breaking the program.
            let forgettable = match &stmts[i] {
                Stmt::CompoundAssign { line, .. } | Stmt::IndexAssign { line, .. } => Some(*line),
                Stmt::Expr {
                    expr: Expr::MethodCall { .. },
                    line,
                } => Some(*line),
                _ => None,
            };
            if let Some(line) = forgettable {
                if self.place(line, "the statement was left out".to_string()) {
                    stmts.remove(i);
                    continue;
                }
            }
            self.stmt(&mut stmts[i]);
            i += 1;
        }
    }

    fn stmt(&mut self, s: &mut Stmt) {
        match s {
            Stmt::Let { value, .. } | Stmt::Assign { value, .. } => self.expr(value),
            Stmt::CompoundAssign {
                op, value, line, ..
            } => {
                let other = match op {
                    CompoundOp::AddAssign => Some((CompoundOp::SubAssign, "`+=` became `-=`")),
                    CompoundOp::SubAssign => Some((CompoundOp::AddAssign, "`-=` became `+=`")),
                    _ => None,
                };
                if let Some((other, what)) = other {
                    if self.place(*line, what.to_string()) {
                        *op = other;
                    }
                }
                self.expr(value);
            }
            Stmt::IndexAssign { index, value, .. } => {
                self.expr(index);
                self.expr(value);
            }
            Stmt::FieldAssign { value, .. } => self.expr(value),
            Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                self.expr(cond);
                self.body(then_body);
                self.body(else_body);
            }
            Stmt::While { cond, body, .. } => {
                self.expr(cond);
                self.body(body);
            }
            Stmt::For { iter, body, .. } => {
                self.expr(iter);
                self.body(body);
            }
            Stmt::Return { value, .. } => {
                if let Some(v) = value {
                    self.expr(v);
                }
            }
            Stmt::Expr { expr, .. } => self.expr(expr),
            Stmt::Try { body, handler, .. } => {
                self.body(body);
                self.body(handler);
            }
            Stmt::Raise { .. } | Stmt::Break { .. } | Stmt::Continue { .. } => {}
        }
    }

    fn expr(&mut self, e: &mut Expr) {
        match e {
            Expr::IntLit(n, line) => {
                if let Some(more) = n.checked_add(1) {
                    if self.place(*line, format!("`{n}` became `{more}`")) {
                        *n = more;
                    }
                }
            }
            Expr::Binary {
                op,
                left,
                right,
                line,
            } => {
                let other = match op {
                    BinOp::Lt => Some((BinOp::Le, "`<` became `<=`")),
                    BinOp::Le => Some((BinOp::Lt, "`<=` became `<`")),
                    BinOp::Gt => Some((BinOp::Ge, "`>` became `>=`")),
                    BinOp::Ge => Some((BinOp::Gt, "`>=` became `>`")),
                    BinOp::Eq => Some((BinOp::Ne, "`==` became `!=`")),
                    BinOp::Ne => Some((BinOp::Eq, "`!=` became `==`")),
                    BinOp::Add => Some((BinOp::Sub, "`+` became `-`")),
                    BinOp::Sub => Some((BinOp::Add, "`-` became `+`")),
                    BinOp::And => Some((BinOp::Or, "`and` became `or`")),
                    BinOp::Or => Some((BinOp::And, "`or` became `and`")),
                    BinOp::Mul | BinOp::Div | BinOp::Rem => None,
                };
                if let Some((other, what)) = other {
                    if self.place(*line, what.to_string()) {
                        *op = other;
                    }
                }
                self.expr(left);
                self.expr(right);
            }
            Expr::Unary { expr, .. } | Expr::Secret { expr, .. } => self.expr(expr),
            Expr::Call { args, .. } | Expr::Print { args, .. } | Expr::ListLit(args, _) => {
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
            Expr::Range { start, end, .. } => {
                self.expr(start);
                self.expr(end);
            }
            Expr::Index { target, index, .. } => {
                self.expr(target);
                self.expr(index);
            }
            Expr::MethodCall { target, args, .. } => {
                self.expr(target);
                for a in args {
                    self.expr(a);
                }
            }
            // Text, maps, records and comprehensions are outside what `prove` follows: a
            // fault there would only ever be "not noticed".
            Expr::FloatLit(..)
            | Expr::BoolLit(..)
            | Expr::StrLit(..)
            | Expr::StrInterp(..)
            | Expr::UnitLit(..)
            | Expr::QtyLit { .. }
            | Expr::Var(..)
            | Expr::ListComp { .. }
            | Expr::MapLit(..)
            | Expr::FieldAccess { .. }
            | Expr::ModelInit { .. } => {}
        }
    }
}

/// Whether `s` is the marker call of a contract or loop line: lines are not faulted, the
/// body is.
fn marker(s: &Stmt) -> bool {
    matches!(s, Stmt::Expr { expr: Expr::Call { name, .. }, .. } if is_mark(name))
}

/// Every place of `body` a fault can be planted, in order.
pub(crate) fn places(body: &[Stmt]) -> Vec<Fault> {
    let mut copy = body.to_vec();
    let mut walk = Walk {
        next: 0,
        plant: None,
        found: Vec::new(),
    };
    walk.body(&mut copy);
    walk.found
}

/// Plants fault number `k` (an index into [`places`]) in `body`.
pub(crate) fn plant(body: &mut Vec<Stmt>, k: usize) {
    let mut walk = Walk {
        next: 0,
        plant: Some(k),
        found: Vec::new(),
    };
    walk.body(body);
}

/// At most `most` of `n` places, spread evenly.
pub(crate) fn spread(n: usize, most: usize) -> Vec<usize> {
    if n <= most {
        return (0..n).collect();
    }
    (0..most).map(|i| i * n / most).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body_of(src: &str) -> Vec<Stmt> {
        crate::desugar::set_marks_kept(true);
        let parsed = crate::lexer::lex(src).and_then(|t| crate::parser::parse(&t));
        crate::desugar::set_marks_kept(false);
        parsed.expect("it parses").functions.remove(0).body
    }

    #[test]
    fn places_are_found_in_the_body_and_not_in_its_lines() {
        let body = body_of(
            "fn f(xs: List[Int], n: Int) -> Int:\n    requires n >= 0\n    ensures result >= 0\n    t = 0\n    for i in 0..n:\n        invariant t >= 0\n        if xs[i] > 0 and i < 3:\n            t += 1\n    xs.push(t)\n    return t\n",
        );
        let what: Vec<String> = places(&body)
            .iter()
            .map(|f| format!("{}: {}", f.line, f.what))
            .collect();
        assert_eq!(
            what,
            [
                "4: `0` became `1`",
                "5: `0` became `1`",
                "7: `and` became `or`",
                "7: `>` became `>=`",
                "7: `0` became `1`",
                "7: `<` became `<=`",
                "7: `3` became `4`",
                "8: the statement was left out",
                "8: `+=` became `-=`",
                "8: `1` became `2`",
                "9: the statement was left out",
            ]
        );
    }

    #[test]
    fn a_planted_fault_changes_one_place() {
        let src =
            "fn f(a: Int, b: Int) -> Int:\n    if a < b:\n        return a + 1\n    return b\n";
        let body = body_of(src);
        let all = places(&body);
        assert_eq!(all.len(), 3);
        for k in 0..all.len() {
            let mut changed = body.clone();
            plant(&mut changed, k);
            assert_ne!(format!("{changed:?}"), format!("{body:?}"), "{:?}", all[k]);
            // The places of the changed body are where they were.
            assert_eq!(places(&changed).len(), all.len());
        }
        assert_eq!(spread(3, 40), [0, 1, 2]);
        assert_eq!(spread(100, 4), [0, 25, 50, 75]);
    }
}
