//! Branch-and-bound + domain interval propagation + Simplex SMT solver.

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use ahsare_ast::NodeHash;

use crate::bigint::BigInt;
use crate::linear::{
    collect_vars_constraint, eval_constraint, LinearExpr, NormConstraint,
};
use crate::simplex::{check_linear_feasibility, SimplexOutcome};
use crate::{ProofOutcome, SmtConstraint, SmtExpr, SmtResult};

type BoxDomains = BTreeMap<String, (BigInt, BigInt)>;

pub(crate) fn check_sat_impl(
    constraints: &[SmtConstraint],
    bounds: &BTreeMap<String, (i64, i64)>,
    timeout_ms: u64,
) -> SmtResult {
    if timeout_ms == 0 {
        return SmtResult::Timeout;
    }
    let start = Instant::now();
    let deadline = start.checked_add(Duration::from_millis(timeout_ms));

    for (lo, hi) in bounds.values() {
        if lo > hi {
            return SmtResult::Unsat;
        }
    }

    let mut all_vars = BTreeSet::new();
    for var in bounds.keys() {
        all_vars.insert(var.clone());
    }
    for c in constraints {
        collect_vars_constraint(c, &mut all_vars);
    }

    let mut domains: BoxDomains = BTreeMap::new();
    let min_i64 = BigInt::from_i64(i64::MIN);
    let max_i64 = BigInt::from_i64(i64::MAX);
    for var in all_vars {
        if let Some(&(lo, hi)) = bounds.get(&var) {
            domains.insert(var, (BigInt::from_i64(lo), BigInt::from_i64(hi)));
        } else {
            domains.insert(var, (min_i64.clone(), max_i64.clone()));
        }
    }

    let mut active = Vec::new();
    for c in constraints {
        match NormConstraint::from_smt(c) {
            NormConstraint::True => {}
            NormConstraint::False => return SmtResult::Unsat,
            NormConstraint::And(items) => active.extend(items),
            other => active.push(other),
        }
    }

    branch_and_bound(domains, active, constraints, bounds, deadline, 0)
}

pub(crate) fn prove_implication_impl(
    pre: &[SmtConstraint],
    post: &SmtConstraint,
    bounds: &BTreeMap<String, (i64, i64)>,
    timeout_ms: u64,
) -> ProofOutcome {
    if timeout_ms == 0 {
        return ProofOutcome::Timeout;
    }
    let start = Instant::now();

    let mut combined = Vec::with_capacity(pre.len() + 1);
    combined.extend(pre.iter().cloned());
    combined.push(SmtConstraint::Not(Box::new(post.clone())));

    match check_sat_impl(&combined, bounds, timeout_ms) {
        SmtResult::Unsat => {
            let elapsed_us = u64::try_from(start.elapsed().as_micros()).unwrap_or(u64::MAX);
            let proof_hash = compute_proof_hash(pre, post, bounds);
            ProofOutcome::Proven {
                proof_hash,
                elapsed_us,
            }
        }
        SmtResult::Sat(model) => ProofOutcome::Counterexample(model),
        SmtResult::Timeout => ProofOutcome::Timeout,
    }
}

fn branch_and_bound(
    mut domains: BoxDomains,
    mut active: Vec<NormConstraint>,
    orig_constraints: &[SmtConstraint],
    orig_bounds: &BTreeMap<String, (i64, i64)>,
    deadline: Option<Instant>,
    depth: usize,
) -> SmtResult {
    if is_timed_out(deadline) {
        return SmtResult::Timeout;
    }

    // Step 1: Domain interval propagation & constraint reduction to fixed point.
    match propagate_box(&mut domains, &mut active, deadline) {
        PropResult::Unsat => return SmtResult::Unsat,
        PropResult::Timeout => return SmtResult::Timeout,
        PropResult::Ok => {}
    }

    // Step 2: If all constraints are guaranteed satisfied across the entire box,
    // pick a valid point in the box and verify.
    if active.is_empty() {
        let model = pick_midpoint_model(&domains);
        debug_assert!(verify_model(&model, orig_constraints, orig_bounds));
        return SmtResult::Sat(model);
    }

    // Step 3: Fast primal check at box midpoint (and lower corner for boundary models).
    let mid_model = pick_midpoint_model(&domains);
    if verify_model(&mid_model, orig_constraints, orig_bounds) {
        return SmtResult::Sat(mid_model);
    }

    // Step 4: Exact Simplex feasibility check on unconditional linear constraints.
    let linear_atoms: Vec<&NormConstraint> = active
        .iter()
        .filter(|c| matches!(c, NormConstraint::Le(_) | NormConstraint::Eq(_)))
        .collect();

    if !linear_atoms.is_empty() {
        match check_linear_feasibility(&domains, &linear_atoms, deadline) {
            SimplexOutcome::Timeout => return SmtResult::Timeout,
            SimplexOutcome::Infeasible => return SmtResult::Unsat,
            SimplexOutcome::Feasible(Some(int_model)) => {
                if verify_model(&int_model, orig_constraints, orig_bounds) {
                    return SmtResult::Sat(int_model);
                }
            }
            SimplexOutcome::Feasible(None) => {}
        }
    }

    // Step 5: At shallow depths, prune infeasible Or/Ne branches with Simplex.
    if depth <= 2 && active.iter().any(|c| matches!(c, NormConstraint::Or(_) | NormConstraint::Ne(_))) {
        match prune_disjunctions_with_simplex(&domains, &mut active, deadline) {
            PropResult::Unsat => return SmtResult::Unsat,
            PropResult::Timeout => return SmtResult::Timeout,
            PropResult::Ok => {}
        }
        // Re-propagate if disjunctions collapsed into unit constraints.
        match propagate_box(&mut domains, &mut active, deadline) {
            PropResult::Unsat => return SmtResult::Unsat,
            PropResult::Timeout => return SmtResult::Timeout,
            PropResult::Ok => {}
        }
        if active.is_empty() {
            let model = pick_midpoint_model(&domains);
            if verify_model(&model, orig_constraints, orig_bounds) {
                return SmtResult::Sat(model);
            }
        }
    }

    // Step 6: Split the widest variable domain appearing in active constraints.
    let Some((split_var, lo, hi)) = select_widest_active_var(&domains, &active) else {
        // Every variable in active constraints is already a singleton, so
        // propagation should have resolved everything; verify point directly.
        let model = pick_midpoint_model(&domains);
        if verify_model(&model, orig_constraints, orig_bounds) {
            return SmtResult::Sat(model);
        }
        return SmtResult::Unsat;
    };

    let two = BigInt::from_i64(2);
    let mid = &lo + &((&hi - &lo).floor_div(&two));
    let mid_plus_one = &mid + &BigInt::one();

    // Left branch: [lo, mid]
    let mut left_domains = domains.clone();
    left_domains.insert(split_var.clone(), (lo, mid));
    match branch_and_bound(
        left_domains,
        active.clone(),
        orig_constraints,
        orig_bounds,
        deadline,
        depth + 1,
    ) {
        SmtResult::Sat(m) => return SmtResult::Sat(m),
        SmtResult::Timeout => return SmtResult::Timeout,
        SmtResult::Unsat => {}
    }

    // Right branch: [mid + 1, hi]
    domains.insert(split_var, (mid_plus_one, hi));
    branch_and_bound(
        domains,
        active,
        orig_constraints,
        orig_bounds,
        deadline,
        depth + 1,
    )
}

enum PropResult {
    Ok,
    Unsat,
    Timeout,
}

fn is_timed_out(deadline: Option<Instant>) -> bool {
    deadline.is_some_and(|dl| Instant::now() >= dl)
}

/// Evaluates `[min, max]` interval of a `LinearExpr` over the current `domains`.
fn eval_interval(expr: &LinearExpr, domains: &BoxDomains) -> (BigInt, BigInt) {
    let mut lo = expr.constant.clone();
    let mut hi = expr.constant.clone();

    for (var, coeff) in &expr.terms {
        let (v_lo, v_hi) = &domains[var];
        if coeff.is_pos() {
            lo = &lo + &(coeff * v_lo);
            hi = &hi + &(coeff * v_hi);
        } else {
            lo = &lo + &(coeff * v_hi);
            hi = &hi + &(coeff * v_lo);
        }
    }

    (lo, hi)
}

/// Tightens variable domains using `expr <= 0`. Returns `false` if any domain becomes empty.
fn propagate_le(expr: &LinearExpr, domains: &mut BoxDomains) -> (bool, bool) {
    let (min_val, _) = eval_interval(expr, domains);
    if min_val.is_pos() {
        return (false, false);
    }

    let mut changed = false;
    for (var, coeff) in &expr.terms {
        let (v_lo, v_hi) = domains[var].clone();
        let term_min = if coeff.is_pos() {
            coeff * &v_lo
        } else {
            coeff * &v_hi
        };
        // min_rest = min_val - term_min; we require coeff * var <= -min_rest.
        let min_rest = &min_val - &term_min;
        let rhs = -&min_rest;

        if coeff.is_pos() {
            let new_hi = rhs.floor_div(coeff);
            if new_hi < v_lo {
                return (false, true);
            }
            if new_hi < v_hi {
                domains.insert(var.clone(), (v_lo, new_hi));
                changed = true;
            }
        } else {
            // (-coeff) * var >= min_rest  =>  var >= ceil(min_rest / (-coeff))
            let pos_coeff = -coeff;
            let new_lo = min_rest.ceil_div(&pos_coeff);
            if new_lo > v_hi {
                return (false, true);
            }
            if new_lo > v_lo {
                domains.insert(var.clone(), (new_lo, v_hi));
                changed = true;
            }
        }
    }

    (true, changed)
}

/// Iteratively propagates domain bounds and reduces disjunctions/inequalities to a fixed point.
fn propagate_box(
    domains: &mut BoxDomains,
    active: &mut Vec<NormConstraint>,
    deadline: Option<Instant>,
) -> PropResult {
    let mut pass = 0usize;
    const MAX_PROP_PASSES: usize = 12;
    loop {
        if pass >= MAX_PROP_PASSES {
            return PropResult::Ok;
        }
        if pass & 15 == 0 && is_timed_out(deadline) {
            return PropResult::Timeout;
        }
        pass += 1;

        let mut changed = false;
        let mut next_active = Vec::with_capacity(active.len());

        // Flatten any nested `And`s first.
        let mut work = Vec::with_capacity(active.len());
        for c in active.drain(..) {
            flatten_and(c, &mut work);
        }

        for c in work {
            match c {
                NormConstraint::True => {
                    changed = true;
                }
                NormConstraint::False => return PropResult::Unsat,
                NormConstraint::Le(ref expr) => {
                    let (min_val, max_val) = eval_interval(expr, domains);
                    if min_val.is_pos() {
                        return PropResult::Unsat;
                    }
                    if !max_val.is_pos() {
                        // Always <= 0 on this box.
                        changed = true;
                        continue;
                    }
                    let (ok, tightened) = propagate_le(expr, domains);
                    if !ok {
                        return PropResult::Unsat;
                    }
                    changed |= tightened;
                    next_active.push(c);
                }
                NormConstraint::Eq(ref expr) => {
                    let (min_val, max_val) = eval_interval(expr, domains);
                    if min_val.is_pos() || max_val.is_neg() {
                        return PropResult::Unsat;
                    }
                    if min_val.is_zero() && max_val.is_zero() {
                        changed = true;
                        continue;
                    }
                    let (ok1, t1) = propagate_le(expr, domains);
                    if !ok1 {
                        return PropResult::Unsat;
                    }
                    let neg_expr = expr.negate();
                    let (ok2, t2) = propagate_le(&neg_expr, domains);
                    if !ok2 {
                        return PropResult::Unsat;
                    }
                    changed |= t1 || t2;
                    next_active.push(c);
                }
                NormConstraint::Ne(ref expr) => {
                    let (min_val, max_val) = eval_interval(expr, domains);
                    if min_val.is_zero() && max_val.is_zero() {
                        return PropResult::Unsat;
                    }
                    if min_val.is_pos() || max_val.is_neg() {
                        changed = true;
                        continue;
                    }
                    if min_val.is_zero() {
                        // expr >= 0 everywhere on box, so expr != 0 => expr >= 1 => -expr + 1 <= 0
                        let forced = NormConstraint::make_le(
                            expr.negate().add_const(&BigInt::one()),
                        );
                        next_active.push(forced);
                        changed = true;
                    } else if max_val.is_zero() {
                        // expr <= 0 everywhere on box, so expr != 0 => expr <= -1 => expr + 1 <= 0
                        let forced =
                            NormConstraint::make_le(expr.add_const(&BigInt::one()));
                        next_active.push(forced);
                        changed = true;
                    } else {
                        next_active.push(c);
                    }
                }
                NormConstraint::Or(disjuncts) => {
                    match reduce_or(disjuncts, domains) {
                        OrStatus::Satisfied => {
                            changed = true;
                        }
                        OrStatus::Unsat => return PropResult::Unsat,
                        OrStatus::Unit(unit) => {
                            next_active.push(unit);
                            changed = true;
                        }
                        OrStatus::Remaining(rem, tightened) => {
                            changed |= tightened;
                            next_active.push(NormConstraint::Or(rem));
                        }
                    }
                }
                NormConstraint::And(_) => unreachable!("And flattened above"),
            }
        }

        *active = next_active;
        if !changed {
            return PropResult::Ok;
        }
    }
}

fn flatten_and(c: NormConstraint, out: &mut Vec<NormConstraint>) {
    match c {
        NormConstraint::And(items) => {
            for item in items {
                flatten_and(item, out);
            }
        }
        other => out.push(other),
    }
}

enum OrStatus {
    Satisfied,
    Unsat,
    Unit(NormConstraint),
    Remaining(Vec<NormConstraint>, bool),
}

enum DisjEval {
    AlwaysTrue,
    Impossible,
    Feasible(BoxDomains),
}

/// Evaluates a single disjunct on a cloned box (1-pass constructive disjunction).
fn eval_disjunct_on_box(c: &NormConstraint, domains: &BoxDomains) -> DisjEval {
    match c {
        NormConstraint::True => DisjEval::AlwaysTrue,
        NormConstraint::False => DisjEval::Impossible,
        NormConstraint::Le(expr) => {
            let (min_val, max_val) = eval_interval(expr, domains);
            if min_val.is_pos() {
                return DisjEval::Impossible;
            }
            if !max_val.is_pos() {
                return DisjEval::AlwaysTrue;
            }
            let mut cloned = domains.clone();
            let (ok, _) = propagate_le(expr, &mut cloned);
            if ok {
                DisjEval::Feasible(cloned)
            } else {
                DisjEval::Impossible
            }
        }
        NormConstraint::Eq(expr) => {
            let (min_val, max_val) = eval_interval(expr, domains);
            if min_val.is_pos() || max_val.is_neg() {
                return DisjEval::Impossible;
            }
            if min_val.is_zero() && max_val.is_zero() {
                return DisjEval::AlwaysTrue;
            }
            let mut cloned = domains.clone();
            let (ok1, _) = propagate_le(expr, &mut cloned);
            let (ok2, _) = propagate_le(&expr.negate(), &mut cloned);
            if ok1 && ok2 {
                DisjEval::Feasible(cloned)
            } else {
                DisjEval::Impossible
            }
        }
        NormConstraint::Ne(expr) => {
            let (min_val, max_val) = eval_interval(expr, domains);
            if min_val.is_zero() && max_val.is_zero() {
                return DisjEval::Impossible;
            }
            if min_val.is_pos() || max_val.is_neg() {
                return DisjEval::AlwaysTrue;
            }
            let mut cloned = domains.clone();
            if min_val.is_zero() {
                let forced = expr.negate().add_const(&BigInt::one());
                let (ok, _) = propagate_le(&forced, &mut cloned);
                if ok {
                    DisjEval::Feasible(cloned)
                } else {
                    DisjEval::Impossible
                }
            } else if max_val.is_zero() {
                let forced = expr.add_const(&BigInt::one());
                let (ok, _) = propagate_le(&forced, &mut cloned);
                if ok {
                    DisjEval::Feasible(cloned)
                } else {
                    DisjEval::Impossible
                }
            } else {
                DisjEval::Feasible(cloned)
            }
        }
        NormConstraint::And(items) => {
            let mut cloned = domains.clone();
            // Run bounded propagation on cloned box without deep recursion.
            let mut all_true = true;
            for item in items {
                match eval_disjunct_on_box(item, &cloned) {
                    DisjEval::Impossible => return DisjEval::Impossible,
                    DisjEval::AlwaysTrue => {}
                    DisjEval::Feasible(sub_box) => {
                        all_true = false;
                        cloned = sub_box;
                    }
                }
            }
            if all_true {
                DisjEval::AlwaysTrue
            } else {
                DisjEval::Feasible(cloned)
            }
        }
        NormConstraint::Or(items) => {
            let mut any_feasible = false;
            let mut hull: Option<BoxDomains> = None;
            for item in items {
                match eval_disjunct_on_box(item, domains) {
                    DisjEval::AlwaysTrue => return DisjEval::AlwaysTrue,
                    DisjEval::Impossible => {}
                    DisjEval::Feasible(b) => {
                        any_feasible = true;
                        hull = Some(match hull {
                            None => b,
                            Some(acc) => union_boxes(&acc, &b),
                        });
                    }
                }
            }
            if !any_feasible {
                DisjEval::Impossible
            } else {
                DisjEval::Feasible(hull.unwrap())
            }
        }
    }
}

fn union_boxes(a: &BoxDomains, b: &BoxDomains) -> BoxDomains {
    let mut out = BTreeMap::new();
    for (k, (lo_a, hi_a)) in a {
        let (lo_b, hi_b) = &b[k];
        let lo = if lo_a < lo_b { lo_a } else { lo_b };
        let hi = if hi_a > hi_b { hi_a } else { hi_b };
        out.insert(k.clone(), (lo.clone(), hi.clone()));
    }
    out
}

fn reduce_or(disjuncts: Vec<NormConstraint>, domains: &mut BoxDomains) -> OrStatus {
    let orig_len = disjuncts.len();
    let mut surviving = Vec::with_capacity(orig_len);
    let mut hull: Option<BoxDomains> = None;

    for d in disjuncts {
        match eval_disjunct_on_box(&d, domains) {
            DisjEval::AlwaysTrue => return OrStatus::Satisfied,
            DisjEval::Impossible => {}
            DisjEval::Feasible(sub_box) => {
                hull = Some(match hull {
                    None => sub_box,
                    Some(acc) => union_boxes(&acc, &sub_box),
                });
                surviving.push(d);
            }
        }
    }

    match surviving.len() {
        0 => OrStatus::Unsat,
        1 => {
            if let Some(h) = hull {
                *domains = h;
            }
            OrStatus::Unit(surviving.pop().unwrap())
        }
        _ => {
            let mut tightened = surviving.len() < orig_len;
            if let Some(h) = hull {
                for (var, (h_lo, h_hi)) in h {
                    let (cur_lo, cur_hi) = domains[&var].clone();
                    let new_lo = if h_lo > cur_lo { h_lo } else { cur_lo.clone() };
                    let new_hi = if h_hi < cur_hi { h_hi } else { cur_hi.clone() };
                    if new_lo > new_hi {
                        return OrStatus::Unsat;
                    }
                    if new_lo != cur_lo || new_hi != cur_hi {
                        domains.insert(var, (new_lo, new_hi));
                        tightened = true;
                    }
                }
            }
            OrStatus::Remaining(surviving, tightened)
        }
    }
}

/// Uses Simplex to eliminate `Ne` / `Or` branches that conflict with the
/// unconditional linear core (e.g. `a == b && a != b`).
fn prune_disjunctions_with_simplex(
    domains: &BoxDomains,
    active: &mut Vec<NormConstraint>,
    deadline: Option<Instant>,
) -> PropResult {
    let core: Vec<NormConstraint> = active
        .iter()
        .filter(|c| matches!(c, NormConstraint::Le(_) | NormConstraint::Eq(_)))
        .cloned()
        .collect();
    let core_refs: Vec<&NormConstraint> = core.iter().collect();

    let mut out = Vec::with_capacity(active.len());
    for c in active.drain(..) {
        if is_timed_out(deadline) {
            return PropResult::Timeout;
        }
        match c {
            NormConstraint::Ne(ref expr) => {
                let lt_branch =
                    NormConstraint::make_le(expr.add_const(&BigInt::one()));
                let gt_branch =
                    NormConstraint::make_le(expr.negate().add_const(&BigInt::one()));
                let lt_ok = is_branch_simplex_feasible(domains, &core_refs, &lt_branch, deadline);
                let gt_ok = is_branch_simplex_feasible(domains, &core_refs, &gt_branch, deadline);
                match (lt_ok, gt_ok) {
                    (Some(false), Some(false)) => return PropResult::Unsat,
                    (Some(true), Some(false)) => out.push(lt_branch),
                    (Some(false), Some(true)) => out.push(gt_branch),
                    (None, _) | (_, None) => return PropResult::Timeout,
                    (Some(true), Some(true)) => out.push(c),
                }
            }
            NormConstraint::Or(items) => {
                let mut kept = Vec::with_capacity(items.len());
                for item in items {
                    match is_branch_simplex_feasible(domains, &core_refs, &item, deadline) {
                        None => return PropResult::Timeout,
                        Some(true) => kept.push(item),
                        Some(false) => {}
                    }
                }
                match kept.len() {
                    0 => return PropResult::Unsat,
                    1 => out.push(kept.pop().unwrap()),
                    _ => out.push(NormConstraint::Or(kept)),
                }
            }
            other => out.push(other),
        }
    }
    *active = out;
    PropResult::Ok
}

/// Returns `Some(true)` if `core && branch` is Simplex-feasible (or cannot be
/// quickly refuted as linear), `Some(false)` if proven infeasible, `None` on timeout.
fn is_branch_simplex_feasible(
    domains: &BoxDomains,
    core_refs: &[&NormConstraint],
    branch: &NormConstraint,
    deadline: Option<Instant>,
) -> Option<bool> {
    let mut extra = Vec::new();
    collect_linear_atoms(branch, &mut extra);
    if extra.is_empty() {
        return Some(true);
    }
    let mut combined: Vec<&NormConstraint> = Vec::with_capacity(core_refs.len() + extra.len());
    combined.extend_from_slice(core_refs);
    combined.extend(extra);
    match check_linear_feasibility(domains, &combined, deadline) {
        SimplexOutcome::Feasible(_) => Some(true),
        SimplexOutcome::Infeasible => Some(false),
        SimplexOutcome::Timeout => None,
    }
}

fn collect_linear_atoms<'a>(c: &'a NormConstraint, out: &mut Vec<&'a NormConstraint>) {
    match c {
        NormConstraint::Le(_) | NormConstraint::Eq(_) => out.push(c),
        NormConstraint::And(items) => {
            for item in items {
                collect_linear_atoms(item, out);
            }
        }
        _ => {}
    }
}

fn select_widest_active_var(
    domains: &BoxDomains,
    active: &[NormConstraint],
) -> Option<(String, BigInt, BigInt)> {
    let mut active_vars = BTreeSet::new();
    for c in active {
        c.collect_vars(&mut active_vars);
    }

    let mut best: Option<(String, BigInt, BigInt, BigInt)> = None;
    for var in active_vars {
        if let Some((lo, hi)) = domains.get(&var) {
            if lo < hi {
                let width = hi - lo;
                let take = match &best {
                    None => true,
                    Some((_, _, _, best_w)) => width > *best_w,
                };
                if take {
                    best = Some((var, lo.clone(), hi.clone(), width));
                }
            }
        }
    }
    best.map(|(v, lo, hi, _)| (v, lo, hi))
}

fn pick_midpoint_model(domains: &BoxDomains) -> BTreeMap<String, i64> {
    let two = BigInt::from_i64(2);
    let mut model = BTreeMap::new();
    for (var, (lo, hi)) in domains {
        let mid = lo + &((hi - lo).floor_div(&two));
        let val = mid
            .to_i64()
            .unwrap_or_else(|| lo.to_i64().unwrap_or(0));
        model.insert(var.clone(), val);
    }
    model
}

fn verify_model(
    model: &BTreeMap<String, i64>,
    orig_constraints: &[SmtConstraint],
    orig_bounds: &BTreeMap<String, (i64, i64)>,
) -> bool {
    for (var, &(lo, hi)) in orig_bounds {
        let Some(&val) = model.get(var) else {
            return false;
        };
        if val < lo || val > hi {
            return false;
        }
    }
    orig_constraints
        .iter()
        .all(|c| eval_constraint(c, model))
}

fn compute_proof_hash(
    pre: &[SmtConstraint],
    post: &SmtConstraint,
    bounds: &BTreeMap<String, (i64, i64)>,
) -> NodeHash {
    let mut hasher = blake3::Hasher::new();
    hasher.update(&(pre.len() as u64).to_le_bytes());
    for c in pre {
        hash_constraint(&mut hasher, c);
    }
    hash_constraint(&mut hasher, post);
    hasher.update(&(bounds.len() as u64).to_le_bytes());
    for (var, (lo, hi)) in bounds {
        hasher.update(&(var.len() as u64).to_le_bytes());
        hasher.update(var.as_bytes());
        hasher.update(&lo.to_le_bytes());
        hasher.update(&hi.to_le_bytes());
    }
    hasher.update(b"PROVEN");
    NodeHash::from(*hasher.finalize().as_bytes())
}

fn hash_expr(hasher: &mut blake3::Hasher, expr: &SmtExpr) {
    match expr {
        SmtExpr::Var(name) => {
            hasher.update(&[0x01]);
            hasher.update(&(name.len() as u64).to_le_bytes());
            hasher.update(name.as_bytes());
        }
        SmtExpr::Const(v) => {
            hasher.update(&[0x02]);
            hasher.update(&v.to_le_bytes());
        }
        SmtExpr::Add(a, b) => {
            hasher.update(&[0x03]);
            hash_expr(hasher, a);
            hash_expr(hasher, b);
        }
        SmtExpr::Sub(a, b) => {
            hasher.update(&[0x04]);
            hash_expr(hasher, a);
            hash_expr(hasher, b);
        }
        SmtExpr::MulConst(k, inner) => {
            hasher.update(&[0x05]);
            hasher.update(&k.to_le_bytes());
            hash_expr(hasher, inner);
        }
        SmtExpr::Neg(inner) => {
            hasher.update(&[0x06]);
            hash_expr(hasher, inner);
        }
    }
}

fn hash_constraint(hasher: &mut blake3::Hasher, c: &SmtConstraint) {
    match c {
        SmtConstraint::Eq(a, b) => {
            hasher.update(&[0x10]);
            hash_expr(hasher, a);
            hash_expr(hasher, b);
        }
        SmtConstraint::Ne(a, b) => {
            hasher.update(&[0x11]);
            hash_expr(hasher, a);
            hash_expr(hasher, b);
        }
        SmtConstraint::Le(a, b) => {
            hasher.update(&[0x12]);
            hash_expr(hasher, a);
            hash_expr(hasher, b);
        }
        SmtConstraint::Lt(a, b) => {
            hasher.update(&[0x13]);
            hash_expr(hasher, a);
            hash_expr(hasher, b);
        }
        SmtConstraint::Ge(a, b) => {
            hasher.update(&[0x14]);
            hash_expr(hasher, a);
            hash_expr(hasher, b);
        }
        SmtConstraint::Gt(a, b) => {
            hasher.update(&[0x15]);
            hash_expr(hasher, a);
            hash_expr(hasher, b);
        }
        SmtConstraint::And(items) => {
            hasher.update(&[0x16]);
            hasher.update(&(items.len() as u64).to_le_bytes());
            for item in items {
                hash_constraint(hasher, item);
            }
        }
        SmtConstraint::Or(items) => {
            hasher.update(&[0x17]);
            hasher.update(&(items.len() as u64).to_le_bytes());
            for item in items {
                hash_constraint(hasher, item);
            }
        }
        SmtConstraint::Not(inner) => {
            hasher.update(&[0x18]);
            hash_constraint(hasher, inner);
        }
    }
}
