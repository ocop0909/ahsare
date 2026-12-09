//! Linear expression canonicalization, Negation Normal Form (NNF),
//! GCD integer tightening, and ground-truth constraint evaluation.

use std::collections::{BTreeMap, BTreeSet};

use crate::bigint::BigInt;
use crate::{SmtConstraint, SmtExpr};

/// Canonical affine linear expression: `constant + sum_i (terms[v_i] * v_i)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LinearExpr {
    pub terms: BTreeMap<String, BigInt>,
    pub constant: BigInt,
}

impl LinearExpr {
    pub fn zero() -> Self {
        Self {
            terms: BTreeMap::new(),
            constant: BigInt::zero(),
        }
    }

    pub fn from_constant(c: BigInt) -> Self {
        Self {
            terms: BTreeMap::new(),
            constant: c,
        }
    }

    pub fn from_smt_expr(expr: &SmtExpr) -> Self {
        match expr {
            SmtExpr::Var(name) => {
                let mut terms = BTreeMap::new();
                terms.insert(name.clone(), BigInt::one());
                Self {
                    terms,
                    constant: BigInt::zero(),
                }
            }
            SmtExpr::Const(v) => Self::from_constant(BigInt::from_i64(*v)),
            SmtExpr::Add(lhs, rhs) => Self::from_smt_expr(lhs).add(&Self::from_smt_expr(rhs)),
            SmtExpr::Sub(lhs, rhs) => Self::from_smt_expr(lhs).sub(&Self::from_smt_expr(rhs)),
            SmtExpr::MulConst(k, inner) => {
                Self::from_smt_expr(inner).scale(&BigInt::from_i64(*k))
            }
            SmtExpr::Neg(inner) => Self::from_smt_expr(inner).negate(),
        }
    }

    pub fn add(&self, other: &Self) -> Self {
        let mut terms = self.terms.clone();
        for (var, coeff) in &other.terms {
            let entry = terms.entry(var.clone()).or_insert_with(BigInt::zero);
            *entry = &*entry + coeff;
            if entry.is_zero() {
                terms.remove(var);
            }
        }
        Self {
            terms,
            constant: &self.constant + &other.constant,
        }
    }

    pub fn sub(&self, other: &Self) -> Self {
        self.add(&other.negate())
    }

    pub fn negate(&self) -> Self {
        let terms = self
            .terms
            .iter()
            .map(|(k, v)| (k.clone(), -v))
            .collect();
        Self {
            terms,
            constant: -&self.constant,
        }
    }

    pub fn scale(&self, k: &BigInt) -> Self {
        if k.is_zero() {
            return Self::zero();
        }
        let terms = self
            .terms
            .iter()
            .map(|(var, coeff)| (var.clone(), coeff * k))
            .collect();
        Self {
            terms,
            constant: &self.constant * k,
        }
    }

    pub fn add_const(&self, delta: &BigInt) -> Self {
        Self {
            terms: self.terms.clone(),
            constant: &self.constant + delta,
        }
    }

    fn coeff_gcd(&self) -> Option<BigInt> {
        let mut g = BigInt::zero();
        for coeff in self.terms.values() {
            g = g.gcd(coeff);
            if g.is_one() {
                return Some(g);
            }
        }
        if g.is_zero() {
            None
        } else {
            Some(g)
        }
    }

    fn divide_terms(&self, g: &BigInt) -> BTreeMap<String, BigInt> {
        self.terms
            .iter()
            .map(|(k, v)| (k.clone(), v.div_rem(g).0))
            .collect()
    }
}

/// Normalized constraint in Negation Normal Form with canonical linear comparisons.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum NormConstraint {
    True,
    False,
    /// `expr <= 0`
    Le(LinearExpr),
    /// `expr == 0`
    Eq(LinearExpr),
    /// `expr != 0`
    Ne(LinearExpr),
    And(Vec<NormConstraint>),
    Or(Vec<NormConstraint>),
}

impl NormConstraint {
    pub fn from_smt(constraint: &SmtConstraint) -> Self {
        Self::from_smt_polarity(constraint, true)
    }

    fn from_smt_polarity(constraint: &SmtConstraint, positive: bool) -> Self {
        match (constraint, positive) {
            (SmtConstraint::Not(inner), pol) => Self::from_smt_polarity(inner, !pol),

            (SmtConstraint::Eq(a, b), true) | (SmtConstraint::Ne(a, b), false) => {
                let diff = LinearExpr::from_smt_expr(a).sub(&LinearExpr::from_smt_expr(b));
                Self::make_eq(diff)
            }
            (SmtConstraint::Ne(a, b), true) | (SmtConstraint::Eq(a, b), false) => {
                let diff = LinearExpr::from_smt_expr(a).sub(&LinearExpr::from_smt_expr(b));
                Self::make_ne(diff)
            }
            (SmtConstraint::Le(a, b), true) | (SmtConstraint::Gt(a, b), false) => {
                // a <= b  <=>  a - b <= 0
                let diff = LinearExpr::from_smt_expr(a).sub(&LinearExpr::from_smt_expr(b));
                Self::make_le(diff)
            }
            (SmtConstraint::Lt(a, b), true) | (SmtConstraint::Ge(a, b), false) => {
                // a < b  <=>  a - b + 1 <= 0  (integer semantics)
                let diff = LinearExpr::from_smt_expr(a)
                    .sub(&LinearExpr::from_smt_expr(b))
                    .add_const(&BigInt::one());
                Self::make_le(diff)
            }
            (SmtConstraint::Ge(a, b), true) | (SmtConstraint::Lt(a, b), false) => {
                // a >= b  <=>  b - a <= 0
                let diff = LinearExpr::from_smt_expr(b).sub(&LinearExpr::from_smt_expr(a));
                Self::make_le(diff)
            }
            (SmtConstraint::Gt(a, b), true) | (SmtConstraint::Le(a, b), false) => {
                // a > b  <=>  b - a + 1 <= 0
                let diff = LinearExpr::from_smt_expr(b)
                    .sub(&LinearExpr::from_smt_expr(a))
                    .add_const(&BigInt::one());
                Self::make_le(diff)
            }

            (SmtConstraint::And(items), true) | (SmtConstraint::Or(items), false) => {
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    match Self::from_smt_polarity(item, positive) {
                        NormConstraint::True => {}
                        NormConstraint::False => return NormConstraint::False,
                        NormConstraint::And(sub) => out.extend(sub),
                        other => out.push(other),
                    }
                }
                match out.len() {
                    0 => NormConstraint::True,
                    1 => out.pop().unwrap(),
                    _ => NormConstraint::And(out),
                }
            }

            (SmtConstraint::Or(items), true) | (SmtConstraint::And(items), false) => {
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    match Self::from_smt_polarity(item, positive) {
                        NormConstraint::False => {}
                        NormConstraint::True => return NormConstraint::True,
                        NormConstraint::Or(sub) => out.extend(sub),
                        other => out.push(other),
                    }
                }
                match out.len() {
                    0 => NormConstraint::False,
                    1 => out.pop().unwrap(),
                    _ => NormConstraint::Or(out),
                }
            }
        }
    }

    pub fn make_le(expr: LinearExpr) -> Self {
        match expr.coeff_gcd() {
            None => {
                if !expr.constant.is_pos() {
                    NormConstraint::True
                } else {
                    NormConstraint::False
                }
            }
            Some(g) => {
                if g.is_one() {
                    NormConstraint::Le(expr)
                } else {
                    NormConstraint::Le(LinearExpr {
                        terms: expr.divide_terms(&g),
                        constant: expr.constant.ceil_div(&g),
                    })
                }
            }
        }
    }

    pub fn make_eq(expr: LinearExpr) -> Self {
        match expr.coeff_gcd() {
            None => {
                if expr.constant.is_zero() {
                    NormConstraint::True
                } else {
                    NormConstraint::False
                }
            }
            Some(g) => {
                if g.is_one() {
                    NormConstraint::Eq(expr)
                } else {
                    let (q, r) = expr.constant.div_rem(&g);
                    if !r.is_zero() {
                        NormConstraint::False
                    } else {
                        NormConstraint::Eq(LinearExpr {
                            terms: expr.divide_terms(&g),
                            constant: q,
                        })
                    }
                }
            }
        }
    }

    pub fn make_ne(expr: LinearExpr) -> Self {
        match expr.coeff_gcd() {
            None => {
                if expr.constant.is_zero() {
                    NormConstraint::False
                } else {
                    NormConstraint::True
                }
            }
            Some(g) => {
                if g.is_one() {
                    NormConstraint::Ne(expr)
                } else {
                    let (q, r) = expr.constant.div_rem(&g);
                    if !r.is_zero() {
                        NormConstraint::True
                    } else {
                        NormConstraint::Ne(LinearExpr {
                            terms: expr.divide_terms(&g),
                            constant: q,
                        })
                    }
                }
            }
        }
    }

    pub fn collect_vars(&self, out: &mut BTreeSet<String>) {
        match self {
            NormConstraint::True | NormConstraint::False => {}
            NormConstraint::Le(e) | NormConstraint::Eq(e) | NormConstraint::Ne(e) => {
                for v in e.terms.keys() {
                    out.insert(v.clone());
                }
            }
            NormConstraint::And(cs) | NormConstraint::Or(cs) => {
                for c in cs {
                    c.collect_vars(out);
                }
            }
        }
    }
}

pub(crate) fn collect_vars_expr(expr: &SmtExpr, out: &mut BTreeSet<String>) {
    match expr {
        SmtExpr::Var(name) => {
            out.insert(name.clone());
        }
        SmtExpr::Const(_) => {}
        SmtExpr::Add(a, b) | SmtExpr::Sub(a, b) => {
            collect_vars_expr(a, out);
            collect_vars_expr(b, out);
        }
        SmtExpr::MulConst(_, inner) | SmtExpr::Neg(inner) => {
            collect_vars_expr(inner, out);
        }
    }
}

pub(crate) fn collect_vars_constraint(c: &SmtConstraint, out: &mut BTreeSet<String>) {
    match c {
        SmtConstraint::Eq(a, b)
        | SmtConstraint::Ne(a, b)
        | SmtConstraint::Le(a, b)
        | SmtConstraint::Lt(a, b)
        | SmtConstraint::Ge(a, b)
        | SmtConstraint::Gt(a, b) => {
            collect_vars_expr(a, out);
            collect_vars_expr(b, out);
        }
        SmtConstraint::And(cs) | SmtConstraint::Or(cs) => {
            for item in cs {
                collect_vars_constraint(item, out);
            }
        }
        SmtConstraint::Not(inner) => collect_vars_constraint(inner, out),
    }
}

/// Evaluates an [`SmtExpr`] exactly using arbitrary-precision integers.
pub(crate) fn eval_expr(expr: &SmtExpr, model: &BTreeMap<String, i64>) -> BigInt {
    match expr {
        SmtExpr::Var(name) => BigInt::from_i64(*model.get(name).unwrap_or(&0)),
        SmtExpr::Const(v) => BigInt::from_i64(*v),
        SmtExpr::Add(a, b) => &eval_expr(a, model) + &eval_expr(b, model),
        SmtExpr::Sub(a, b) => &eval_expr(a, model) - &eval_expr(b, model),
        SmtExpr::MulConst(k, inner) => &BigInt::from_i64(*k) * &eval_expr(inner, model),
        SmtExpr::Neg(inner) => -eval_expr(inner, model),
    }
}

/// Evaluates an [`SmtConstraint`] exactly against a concrete variable assignment.
pub(crate) fn eval_constraint(c: &SmtConstraint, model: &BTreeMap<String, i64>) -> bool {
    match c {
        SmtConstraint::Eq(a, b) => eval_expr(a, model) == eval_expr(b, model),
        SmtConstraint::Ne(a, b) => eval_expr(a, model) != eval_expr(b, model),
        SmtConstraint::Le(a, b) => eval_expr(a, model) <= eval_expr(b, model),
        SmtConstraint::Lt(a, b) => eval_expr(a, model) < eval_expr(b, model),
        SmtConstraint::Ge(a, b) => eval_expr(a, model) >= eval_expr(b, model),
        SmtConstraint::Gt(a, b) => eval_expr(a, model) > eval_expr(b, model),
        SmtConstraint::And(cs) => cs.iter().all(|item| eval_constraint(item, model)),
        SmtConstraint::Or(cs) => cs.iter().any(|item| eval_constraint(item, model)),
        SmtConstraint::Not(inner) => !eval_constraint(inner, model),
    }
}
