//! Pure-Rust linear integer arithmetic and boolean constraint SMT solver
//! with bounded time budget (`timeout_ms`).
//!
//! Uses affine canonicalization, Negation Normal Form, GCD integer tightening,
//! domain interval propagation, exact General Simplex feasibility pruning, and
//! recursive widest-domain branch-and-bound splitting.

use std::collections::BTreeMap;

use ahsare_ast::NodeHash;

mod bigint;
mod linear;
mod simplex;
mod solver;

/// Linear integer arithmetic expression AST for SMT constraints.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum SmtExpr {
    /// Named integer variable.
    Var(String),
    /// 64-bit signed integer literal.
    Const(i64),
    /// Sum of two expressions (`lhs + rhs`).
    Add(Box<SmtExpr>, Box<SmtExpr>),
    /// Difference of two expressions (`lhs - rhs`).
    Sub(Box<SmtExpr>, Box<SmtExpr>),
    /// Constant scalar multiplication (`k * expr`).
    MulConst(i64, Box<SmtExpr>),
    /// Arithmetic negation (`-expr`).
    Neg(Box<SmtExpr>),
}

impl SmtExpr {
    /// Creates a variable expression.
    pub fn var(name: impl Into<String>) -> Self {
        Self::Var(name.into())
    }

    /// Creates a constant integer expression.
    pub fn c(value: i64) -> Self {
        Self::Const(value)
    }

    /// Creates an addition expression (`lhs + rhs`).
    pub fn add(lhs: SmtExpr, rhs: SmtExpr) -> Self {
        Self::Add(Box::new(lhs), Box::new(rhs))
    }

    /// Creates a subtraction expression (`lhs - rhs`).
    pub fn sub(lhs: SmtExpr, rhs: SmtExpr) -> Self {
        Self::Sub(Box::new(lhs), Box::new(rhs))
    }

    /// Creates a constant multiplication expression (`k * expr`).
    pub fn mul_const(k: i64, expr: SmtExpr) -> Self {
        Self::MulConst(k, Box::new(expr))
    }

    /// Creates a negated expression (`-expr`).
    pub fn neg(expr: SmtExpr) -> Self {
        Self::Neg(Box::new(expr))
    }
}

/// Boolean and linear integer arithmetic constraint AST.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum SmtConstraint {
    /// Equality (`lhs == rhs`).
    Eq(SmtExpr, SmtExpr),
    /// Disequality (`lhs != rhs`).
    Ne(SmtExpr, SmtExpr),
    /// Less-than-or-equal (`lhs <= rhs`).
    Le(SmtExpr, SmtExpr),
    /// Strictly less-than (`lhs < rhs`).
    Lt(SmtExpr, SmtExpr),
    /// Greater-than-or-equal (`lhs >= rhs`).
    Ge(SmtExpr, SmtExpr),
    /// Strictly greater-than (`lhs > rhs`).
    Gt(SmtExpr, SmtExpr),
    /// Logical conjunction of constraints.
    And(Vec<SmtConstraint>),
    /// Logical disjunction of constraints.
    Or(Vec<SmtConstraint>),
    /// Logical negation of a constraint.
    Not(Box<SmtConstraint>),
}

impl SmtConstraint {
    /// Creates an equality constraint (`lhs == rhs`).
    pub fn eq(lhs: SmtExpr, rhs: SmtExpr) -> Self {
        Self::Eq(lhs, rhs)
    }

    /// Creates a disequality constraint (`lhs != rhs`).
    pub fn ne(lhs: SmtExpr, rhs: SmtExpr) -> Self {
        Self::Ne(lhs, rhs)
    }

    /// Creates a less-than-or-equal constraint (`lhs <= rhs`).
    pub fn le(lhs: SmtExpr, rhs: SmtExpr) -> Self {
        Self::Le(lhs, rhs)
    }

    /// Creates a strictly less-than constraint (`lhs < rhs`).
    pub fn lt(lhs: SmtExpr, rhs: SmtExpr) -> Self {
        Self::Lt(lhs, rhs)
    }

    /// Creates a greater-than-or-equal constraint (`lhs >= rhs`).
    pub fn ge(lhs: SmtExpr, rhs: SmtExpr) -> Self {
        Self::Ge(lhs, rhs)
    }

    /// Creates a strictly greater-than constraint (`lhs > rhs`).
    pub fn gt(lhs: SmtExpr, rhs: SmtExpr) -> Self {
        Self::Gt(lhs, rhs)
    }

    /// Creates a logical conjunction (`And`).
    pub fn and(constraints: Vec<SmtConstraint>) -> Self {
        Self::And(constraints)
    }

    /// Creates a logical disjunction (`Or`).
    pub fn or(constraints: Vec<SmtConstraint>) -> Self {
        Self::Or(constraints)
    }

    /// Creates a logical negation (`Not`).
    pub fn not(constraint: SmtConstraint) -> Self {
        Self::Not(Box::new(constraint))
    }
}

/// Result of a satisfiability check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SmtResult {
    /// The constraints are satisfiable with the given integer model.
    Sat(BTreeMap<String, i64>),
    /// No integer assignment within the bounds satisfies the constraints.
    Unsat,
    /// The solver reached `timeout_ms` before deciding satisfiability.
    Timeout,
}

/// Result of proving a Hoare-style implication `pre => post`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProofOutcome {
    /// Implication proven valid across all assignments in `bounds`.
    Proven {
        /// Deterministic BLAKE3 hash of the constraints, bounds, and `"PROVEN"`.
        proof_hash: NodeHash,
        /// Solver elapsed time in microseconds.
        elapsed_us: u64,
    },
    /// Found an assignment satisfying `pre` that falsifies `post`.
    Counterexample(BTreeMap<String, i64>),
    /// The solver reached `timeout_ms` before completing the proof.
    Timeout,
}

/// Bounded-time linear integer arithmetic and boolean SMT solver.
#[derive(Clone, Debug, Default)]
pub struct SmtSolver;

impl SmtSolver {
    /// Constructs a new [`SmtSolver`].
    pub fn new() -> Self {
        Self
    }

    /// Checks satisfiability of `constraints` within integer `bounds` under a strict
    /// wall-clock budget of `timeout_ms` milliseconds.
    ///
    /// Returns [`SmtResult::Timeout`] immediately if `timeout_ms == 0`.
    pub fn check_sat(
        &self,
        constraints: &[SmtConstraint],
        bounds: &BTreeMap<String, (i64, i64)>,
        timeout_ms: u64,
    ) -> SmtResult {
        solver::check_sat_impl(constraints, bounds, timeout_ms)
    }

    /// Attempts to prove `pre => post` within integer `bounds` by checking
    /// satisfiability of `pre && Not(post)` under `timeout_ms`.
    pub fn prove_implication(
        &self,
        pre: &[SmtConstraint],
        post: &SmtConstraint,
        bounds: &BTreeMap<String, (i64, i64)>,
        timeout_ms: u64,
    ) -> ProofOutcome {
        solver::prove_implication_impl(pre, post, bounds, timeout_ms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bigint::BigInt;
    use crate::linear::eval_constraint;

    fn bounds_map(entries: &[(&str, (i64, i64))]) -> BTreeMap<String, (i64, i64)> {
        entries
            .iter()
            .map(|(k, v)| ((*k).to_string(), *v))
            .collect()
    }

    #[test]
    fn money_conservation_proof() {
        let solver = SmtSolver::new();
        let a = SmtExpr::var("a");
        let b = SmtExpr::var("b");
        let amt = SmtExpr::var("amt");

        let pre = vec![
            SmtConstraint::ge(a.clone(), SmtExpr::c(0)),
            SmtConstraint::ge(b.clone(), SmtExpr::c(0)),
            SmtConstraint::gt(amt.clone(), SmtExpr::c(0)),
            SmtConstraint::ge(SmtExpr::sub(a.clone(), amt.clone()), SmtExpr::c(0)),
        ];

        // ((a - amt) + (b + amt)) == (a + b)
        let lhs = SmtExpr::add(
            SmtExpr::sub(a.clone(), amt.clone()),
            SmtExpr::add(b.clone(), amt),
        );
        let rhs = SmtExpr::add(a, b);
        let post = SmtConstraint::eq(lhs, rhs);

        let bounds = bounds_map(&[("a", (0, 1000)), ("b", (0, 1000)), ("amt", (0, 1000))]);
        let outcome = solver.prove_implication(&pre, &post, &bounds, 500);

        match outcome {
            ProofOutcome::Proven {
                proof_hash,
                elapsed_us,
            } => {
                assert_ne!(proof_hash, NodeHash::ZERO);
                assert!(
                    elapsed_us < 50_000,
                    "expected < 50 ms, took {elapsed_us} us"
                );
            }
            other => panic!("expected Proven, got {other:?}"),
        }
    }

    #[test]
    fn overdraft_prevention_proof() {
        let solver = SmtSolver::new();
        let a = SmtExpr::var("a");
        let amt = SmtExpr::var("amt");

        let pre = vec![SmtConstraint::ge(a.clone(), amt.clone())];
        let post = SmtConstraint::ge(SmtExpr::sub(a, amt), SmtExpr::c(0));
        let bounds = bounds_map(&[("a", (0, 1000)), ("amt", (0, 1000))]);

        let outcome = solver.prove_implication(&pre, &post, &bounds, 500);
        assert!(matches!(outcome, ProofOutcome::Proven { .. }));
    }

    #[test]
    fn counterexample_discovery_without_precondition() {
        let solver = SmtSolver::new();
        let a = SmtExpr::var("a");
        let amt = SmtExpr::var("amt");

        let post = SmtConstraint::ge(SmtExpr::sub(a, amt), SmtExpr::c(0));
        let bounds = bounds_map(&[("a", (0, 1000)), ("amt", (0, 1000))]);

        let outcome = solver.prove_implication(&[], &post, &bounds, 500);
        match outcome {
            ProofOutcome::Counterexample(m) => {
                assert!(
                    m["a"] - m["amt"] < 0,
                    "expected counterexample with a - amt < 0, got {m:?}"
                );
            }
            other => panic!("expected Counterexample, got {other:?}"),
        }
    }

    #[test]
    fn timeout_zero_returns_timeout() {
        let solver = SmtSolver::new();
        let x = SmtExpr::var("x");
        let bounds = bounds_map(&[("x", (0, 100))]);

        let sat_res = solver.check_sat(&[SmtConstraint::ge(x.clone(), SmtExpr::c(0))], &bounds, 0);
        assert_eq!(sat_res, SmtResult::Timeout);

        let proof_res =
            solver.prove_implication(&[], &SmtConstraint::ge(x, SmtExpr::c(0)), &bounds, 0);
        assert_eq!(proof_res, ProofOutcome::Timeout);
    }

    #[test]
    fn sat_linear_system_exact_model() {
        let solver = SmtSolver::new();
        let x = SmtExpr::var("x");
        let y = SmtExpr::var("y");

        let constraints = vec![
            SmtConstraint::eq(SmtExpr::add(x.clone(), y.clone()), SmtExpr::c(10)),
            SmtConstraint::eq(SmtExpr::sub(x, y), SmtExpr::c(2)),
        ];
        let bounds = bounds_map(&[("x", (0, 100)), ("y", (0, 100))]);

        match solver.check_sat(&constraints, &bounds, 500) {
            SmtResult::Sat(m) => {
                assert_eq!(m["x"], 6);
                assert_eq!(m["y"], 4);
                assert!(constraints.iter().all(|c| eval_constraint(c, &m)));
            }
            other => panic!("expected Sat, got {other:?}"),
        }
    }

    #[test]
    fn transitive_chain_over_huge_bounds() {
        let solver = SmtSolver::new();
        let a = SmtExpr::var("a");
        let b = SmtExpr::var("b");
        let c = SmtExpr::var("c");
        let d = SmtExpr::var("d");

        let pre = vec![
            SmtConstraint::ge(a.clone(), b.clone()),
            SmtConstraint::ge(b, c.clone()),
            SmtConstraint::ge(c, d.clone()),
        ];
        let post = SmtConstraint::ge(a, d);
        let bounds = bounds_map(&[
            ("a", (0, 1_000_000_000)),
            ("b", (0, 1_000_000_000)),
            ("c", (0, 1_000_000_000)),
            ("d", (0, 1_000_000_000)),
        ]);

        let outcome = solver.prove_implication(&pre, &post, &bounds, 500);
        assert!(matches!(outcome, ProofOutcome::Proven { .. }));
    }

    #[test]
    fn integer_gcd_and_fractional_unsat() {
        let solver = SmtSolver::new();
        let x = SmtExpr::var("x");
        let y = SmtExpr::var("y");

        // 2*x + 2*y == 5 is infeasible over integers.
        let c1 = vec![SmtConstraint::eq(
            SmtExpr::add(
                SmtExpr::mul_const(2, x.clone()),
                SmtExpr::mul_const(2, y.clone()),
            ),
            SmtExpr::c(5),
        )];
        let bounds = bounds_map(&[("x", (-1000, 1000)), ("y", (-1000, 1000))]);
        assert_eq!(solver.check_sat(&c1, &bounds, 500), SmtResult::Unsat);

        // x + y == 1 && x - y == 0 has only fractional real solution (0.5, 0.5).
        let c2 = vec![
            SmtConstraint::eq(SmtExpr::add(x.clone(), y.clone()), SmtExpr::c(1)),
            SmtConstraint::eq(SmtExpr::sub(x, y), SmtExpr::c(0)),
        ];
        assert_eq!(solver.check_sat(&c2, &bounds, 500), SmtResult::Unsat);
    }

    #[test]
    fn boolean_connectives_negation_and_disjunction() {
        let solver = SmtSolver::new();
        let x = SmtExpr::var("x");
        let y = SmtExpr::var("y");
        let bounds = bounds_map(&[("x", (0, 100)), ("y", (0, 100))]);

        // (x == 10 || x == 20) && x + y == 25 && y <= 10 => x == 20, y == 5
        let cs = vec![
            SmtConstraint::or(vec![
                SmtConstraint::eq(x.clone(), SmtExpr::c(10)),
                SmtConstraint::eq(x.clone(), SmtExpr::c(20)),
            ]),
            SmtConstraint::eq(SmtExpr::add(x.clone(), y.clone()), SmtExpr::c(25)),
            SmtConstraint::le(y.clone(), SmtExpr::c(10)),
        ];
        match solver.check_sat(&cs, &bounds, 500) {
            SmtResult::Sat(m) => {
                assert_eq!(m["x"], 20);
                assert_eq!(m["y"], 5);
                assert!(cs.iter().all(|c| eval_constraint(c, &m)));
            }
            other => panic!("expected Sat, got {other:?}"),
        }

        // a == b && a != b over huge domain -> Unsat
        let eq_ne = vec![
            SmtConstraint::eq(x.clone(), y.clone()),
            SmtConstraint::ne(x.clone(), y.clone()),
        ];
        let huge = bounds_map(&[("x", (0, 1_000_000_000)), ("y", (0, 1_000_000_000))]);
        assert_eq!(solver.check_sat(&eq_ne, &huge, 500), SmtResult::Unsat);

        // Not(And([x < 5, x > 10])) is tautology; Not(Or([x <= 5, x > 5])) is Unsat.
        let unsat_demorgan = vec![SmtConstraint::not(SmtConstraint::or(vec![
            SmtConstraint::le(x.clone(), SmtExpr::c(5)),
            SmtConstraint::gt(x, SmtExpr::c(5)),
        ]))];
        assert_eq!(solver.check_sat(&unsat_demorgan, &bounds, 500), SmtResult::Unsat);
    }

    #[test]
    fn neg_and_mul_const_and_unbounded_vars() {
        let solver = SmtSolver::new();
        let x = SmtExpr::var("x");
        let y = SmtExpr::var("y");

        // -2*x + 3*y == 7 with x in [1, 5], y omitted from bounds
        let cs = vec![
            SmtConstraint::eq(
                SmtExpr::add(
                    SmtExpr::mul_const(2, SmtExpr::neg(x.clone())),
                    SmtExpr::mul_const(3, y.clone()),
                ),
                SmtExpr::c(7),
            ),
            SmtConstraint::ge(x.clone(), SmtExpr::c(1)),
            SmtConstraint::le(x, SmtExpr::c(5)),
        ];
        let bounds = bounds_map(&[("x", (1, 5))]);
        match solver.check_sat(&cs, &bounds, 500) {
            SmtResult::Sat(m) => {
                assert!(m["x"] >= 1 && m["x"] <= 5);
                assert!(cs.iter().all(|c| eval_constraint(c, &m)));
            }
            other => panic!("expected Sat, got {other:?}"),
        }
    }

    #[test]
    fn empty_constraints_and_inverted_bounds() {
        let solver = SmtSolver::new();
        let bounds = bounds_map(&[("x", (10, 20))]);
        match solver.check_sat(&[], &bounds, 500) {
            SmtResult::Sat(m) => assert!(m["x"] >= 10 && m["x"] <= 20),
            other => panic!("expected Sat, got {other:?}"),
        }

        let inverted = bounds_map(&[("x", (20, 10))]);
        assert_eq!(solver.check_sat(&[], &inverted, 500), SmtResult::Unsat);
    }

    #[test]
    fn proof_hash_is_deterministic_and_distinct() {
        let solver = SmtSolver::new();
        let a = SmtExpr::var("a");
        let b = SmtExpr::var("b");
        let pre = vec![SmtConstraint::ge(a.clone(), b.clone())];
        let post1 = SmtConstraint::ge(a.clone(), b.clone());
        let post2 = SmtConstraint::ge(SmtExpr::add(a, SmtExpr::c(1)), b);
        let bounds = bounds_map(&[("a", (0, 100)), ("b", (0, 100))]);

        let h1 = match solver.prove_implication(&pre, &post1, &bounds, 500) {
            ProofOutcome::Proven { proof_hash, .. } => proof_hash,
            other => panic!("expected Proven, got {other:?}"),
        };
        let h1_again = match solver.prove_implication(&pre, &post1, &bounds, 500) {
            ProofOutcome::Proven { proof_hash, .. } => proof_hash,
            other => panic!("expected Proven, got {other:?}"),
        };
        let h2 = match solver.prove_implication(&pre, &post2, &bounds, 500) {
            ProofOutcome::Proven { proof_hash, .. } => proof_hash,
            other => panic!("expected Proven, got {other:?}"),
        };

        assert_eq!(h1, h1_again);
        assert_ne!(h1, h2);
    }

    #[test]
    fn extreme_i64_bounds_no_overflow() {
        let solver = SmtSolver::new();
        let x = SmtExpr::var("x");
        let y = SmtExpr::var("y");
        let bounds = bounds_map(&[
            ("x", (i64::MIN, i64::MAX)),
            ("y", (i64::MIN, i64::MAX)),
        ]);

        // Prove x < x + 1 over full i64 bounds (no wraparound in mathematical LIA).
        let post = SmtConstraint::lt(x.clone(), SmtExpr::add(x, SmtExpr::c(1)));
        assert!(matches!(
            solver.prove_implication(&[], &post, &bounds, 500),
            ProofOutcome::Proven { .. }
        ));

        // Satisfiable with negative/large values.
        let cs = vec![
            SmtConstraint::lt(y.clone(), SmtExpr::c(-1_000_000_000_000)),
            SmtConstraint::gt(y, SmtExpr::c(-2_000_000_000_000)),
        ];
        match solver.check_sat(&cs, &bounds, 500) {
            SmtResult::Sat(m) => assert!(cs.iter().all(|c| eval_constraint(c, &m))),
            other => panic!("expected Sat, got {other:?}"),
        }
    }

    #[test]
    fn bigint_floor_and_ceil_div() {
        let p7 = BigInt::from_i64(7);
        let n7 = BigInt::from_i64(-7);
        let p2 = BigInt::from_i64(2);
        let n2 = BigInt::from_i64(-2);

        assert_eq!(p7.floor_div(&p2), BigInt::from_i64(3));
        assert_eq!(n7.floor_div(&n2), BigInt::from_i64(3));
        assert_eq!(n7.floor_div(&p2), BigInt::from_i64(-4));
        assert_eq!(p7.floor_div(&n2), BigInt::from_i64(-4));

        assert_eq!(p7.ceil_div(&p2), BigInt::from_i64(4));
        assert_eq!(n7.ceil_div(&p2), BigInt::from_i64(-3));
        assert_eq!(n7.ceil_div(&n2), BigInt::from_i64(4));
        assert_eq!(p7.ceil_div(&n2), BigInt::from_i64(-3));
    }

    #[test]
    fn integer_infeasible_with_feasible_lp_relaxation() {
        let solver = SmtSolver::new();
        let x = SmtExpr::var("x");
        let y = SmtExpr::var("y");
        // Real point (1/3, 1/3) satisfies all constraints, but no integer point does.
        let cs = vec![
            SmtConstraint::ge(
                SmtExpr::add(x.clone(), SmtExpr::mul_const(2, y.clone())),
                SmtExpr::c(1),
            ),
            SmtConstraint::le(
                SmtExpr::add(SmtExpr::mul_const(2, x.clone()), y.clone()),
                SmtExpr::c(1),
            ),
            SmtConstraint::ge(SmtExpr::sub(x, y), SmtExpr::c(0)),
        ];
        let bounds = bounds_map(&[("x", (0, 1_000_000)), ("y", (0, 1_000_000))]);
        assert_eq!(solver.check_sat(&cs, &bounds, 500), SmtResult::Unsat);
    }

    #[test]
    fn diophantine_branch_and_bound_finds_integer_model() {
        let solver = SmtSolver::new();
        let x = SmtExpr::var("x");
        let y = SmtExpr::var("y");
        // 3*x - 2*y == 1 over [0, 1000]^2
        let cs = vec![SmtConstraint::eq(
            SmtExpr::sub(
                SmtExpr::mul_const(3, x),
                SmtExpr::mul_const(2, y),
            ),
            SmtExpr::c(1),
        )];
        let bounds = bounds_map(&[("x", (0, 1000)), ("y", (0, 1000))]);
        match solver.check_sat(&cs, &bounds, 500) {
            SmtResult::Sat(m) => assert!(cs.iter().all(|c| eval_constraint(c, &m))),
            other => panic!("expected Sat, got {other:?}"),
        }
    }

    #[test]
    fn nonzero_timeout_enforced_on_hard_pigeonhole() {
        let solver = SmtSolver::new();
        // 12 variables in [0, 10] all pairwise distinct (12 pigeons, 11 holes -> huge search tree).
        let mut bounds = BTreeMap::new();
        let mut cs = Vec::new();
        for i in 0..12 {
            bounds.insert(format!("p{i}"), (0, 10));
        }
        for i in 0..12 {
            for j in (i + 1)..12 {
                cs.push(SmtConstraint::ne(
                    SmtExpr::var(format!("p{i}")),
                    SmtExpr::var(format!("p{j}")),
                ));
            }
        }
        assert_eq!(solver.check_sat(&cs, &bounds, 5), SmtResult::Timeout);
    }
}
