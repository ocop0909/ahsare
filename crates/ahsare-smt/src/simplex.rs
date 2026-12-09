//! Exact Bounded Phase-I Simplex feasibility solver over [`BigRational`]
//! with min-ratio test and Bland's anti-cycling rule.

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::time::Instant;

use crate::bigint::{BigInt, BigRational};
use crate::linear::NormConstraint;

pub(crate) enum SimplexOutcome {
    Feasible(Option<BTreeMap<String, i64>>),
    Infeasible,
    Timeout,
}

/// Checks real-valued linear feasibility of `atoms` subject to integer box `bounds`.
///
/// Uses Bounded Phase-I Primal Simplex: every variable (original, slack, artificial)
/// stays within its bounds at all times, and artificial variables are minimized to `0`.
pub(crate) fn check_linear_feasibility(
    bounds: &BTreeMap<String, (BigInt, BigInt)>,
    atoms: &[&NormConstraint],
    deadline: Option<Instant>,
) -> SimplexOutcome {
    let n = bounds.len();
    let mut var_names: Vec<String> = Vec::with_capacity(n);
    let mut var_idx: BTreeMap<String, usize> = BTreeMap::new();
    let mut lower: Vec<Option<BigRational>> = Vec::with_capacity(n + atoms.len() * 2);
    let mut upper: Vec<Option<BigRational>> = Vec::with_capacity(n + atoms.len() * 2);
    let mut val: Vec<BigRational> = Vec::with_capacity(n + atoms.len() * 2);
    let mut is_artificial: Vec<bool> = Vec::with_capacity(n + atoms.len() * 2);

    let zero = BigRational::zero();
    for (idx, (name, (lo, hi))) in bounds.iter().enumerate() {
        if lo > hi {
            return SimplexOutcome::Infeasible;
        }
        let lo_r = BigRational::from_bigint(lo.clone());
        let hi_r = BigRational::from_bigint(hi.clone());
        let init_v = if zero < lo_r {
            lo_r.clone()
        } else if zero > hi_r {
            hi_r.clone()
        } else {
            zero.clone()
        };
        var_names.push(name.clone());
        var_idx.insert(name.clone(), idx);
        lower.push(Some(lo_r));
        upper.push(Some(hi_r));
        val.push(init_v);
        is_artificial.push(false);
    }

    let mut rows: Vec<BTreeMap<usize, BigRational>> = Vec::new();
    let mut row_basic: Vec<usize> = Vec::new();
    let mut obj: BTreeMap<usize, BigRational> = BTreeMap::new();
    let mut w_val = BigRational::zero();

    for atom in atoms {
        match atom {
            NormConstraint::Le(expr) => {
                if expr.terms.is_empty() {
                    if expr.constant.is_pos() {
                        return SimplexOutcome::Infeasible;
                    }
                    continue;
                }
                let rhs = BigRational::from_bigint(-&expr.constant);
                let mut cur_lhs = BigRational::zero();
                let mut linear = BTreeMap::new();
                for (name, coeff) in &expr.terms {
                    let idx = var_idx[name];
                    let c = BigRational::from_bigint(coeff.clone());
                    cur_lhs = &cur_lhs + &(&c * &val[idx]);
                    linear.insert(idx, c);
                }

                if cur_lhs <= rhs {
                    // Slack s = rhs - sum a_j x_j >= 0, initially feasible.
                    let s_idx = val.len();
                    lower.push(Some(BigRational::zero()));
                    upper.push(None);
                    val.push(&rhs - &cur_lhs);
                    is_artificial.push(false);

                    let mut row = BTreeMap::new();
                    for (idx, c) in linear {
                        row.insert(idx, -c);
                    }
                    row_basic.push(s_idx);
                    rows.push(row);
                } else {
                    // sum a_j x_j + s - z = rhs  =>  z = -rhs + sum a_j x_j + s
                    let s_idx = val.len();
                    lower.push(Some(BigRational::zero()));
                    upper.push(None);
                    val.push(BigRational::zero());
                    is_artificial.push(false);

                    let z_idx = val.len();
                    let z_init = &cur_lhs - &rhs;
                    w_val = &w_val + &z_init;
                    lower.push(Some(BigRational::zero()));
                    upper.push(None);
                    val.push(z_init);
                    is_artificial.push(true);

                    let mut row = linear;
                    row.insert(s_idx, BigRational::from_bigint(BigInt::one()));
                    for (&t, c) in &row {
                        add_to_map(&mut obj, t, c);
                    }
                    row_basic.push(z_idx);
                    rows.push(row);
                }
            }
            NormConstraint::Eq(expr) => {
                if expr.terms.is_empty() {
                    if !expr.constant.is_zero() {
                        return SimplexOutcome::Infeasible;
                    }
                    continue;
                }
                let rhs = BigRational::from_bigint(-&expr.constant);
                let mut cur_lhs = BigRational::zero();
                let mut linear = BTreeMap::new();
                for (name, coeff) in &expr.terms {
                    let idx = var_idx[name];
                    let c = BigRational::from_bigint(coeff.clone());
                    cur_lhs = &cur_lhs + &(&c * &val[idx]);
                    linear.insert(idx, c);
                }

                let z_idx = val.len();
                match cur_lhs.cmp(&rhs) {
                    Ordering::Equal => {
                        // z = -rhs + sum a_j x_j, frozen at [0, 0].
                        lower.push(Some(BigRational::zero()));
                        upper.push(Some(BigRational::zero()));
                        val.push(BigRational::zero());
                        is_artificial.push(true);
                        row_basic.push(z_idx);
                        rows.push(linear);
                    }
                    Ordering::Less => {
                        // z = rhs - sum a_j x_j > 0
                        let z_init = &rhs - &cur_lhs;
                        w_val = &w_val + &z_init;
                        lower.push(Some(BigRational::zero()));
                        upper.push(None);
                        val.push(z_init);
                        is_artificial.push(true);

                        let mut row = BTreeMap::new();
                        for (idx, c) in linear {
                            let neg_c = -c;
                            add_to_map(&mut obj, idx, &neg_c);
                            row.insert(idx, neg_c);
                        }
                        row_basic.push(z_idx);
                        rows.push(row);
                    }
                    Ordering::Greater => {
                        // z = -rhs + sum a_j x_j > 0
                        let z_init = &cur_lhs - &rhs;
                        w_val = &w_val + &z_init;
                        lower.push(Some(BigRational::zero()));
                        upper.push(None);
                        val.push(z_init);
                        is_artificial.push(true);

                        for (&t, c) in &linear {
                            add_to_map(&mut obj, t, c);
                        }
                        row_basic.push(z_idx);
                        rows.push(linear);
                    }
                }
            }
            NormConstraint::True => {}
            NormConstraint::False => return SimplexOutcome::Infeasible,
            _ => {}
        }
    }

    let mut iter_count: usize = 0;
    loop {
        if iter_count & 63 == 0 {
            if let Some(dl) = deadline {
                if Instant::now() >= dl {
                    return SimplexOutcome::Timeout;
                }
            }
        }
        iter_count += 1;

        if w_val.is_zero() {
            let mut model = BTreeMap::new();
            let mut all_int = true;
            for (idx, name) in var_names.iter().enumerate() {
                if let Some(v) = val[idx].to_i64() {
                    model.insert(name.clone(), v);
                } else {
                    all_int = false;
                    break;
                }
            }
            return SimplexOutcome::Feasible(if all_int { Some(model) } else { None });
        }

        // Bland's rule: smallest non-basic index j that strictly decreases W.
        let mut entering: Option<(usize, bool, BigRational)> = None;
        for (&j, coeff) in &obj {
            if coeff.is_neg() && upper[j].as_ref().is_none_or(|u| val[j] < *u) {
                entering = Some((j, true, coeff.clone()));
                break;
            }
            if coeff.is_pos() && lower[j].as_ref().is_none_or(|l| val[j] > *l) {
                entering = Some((j, false, coeff.clone()));
                break;
            }
        }

        let Some((j, move_up, oj)) = entering else {
            return SimplexOutcome::Infeasible;
        };

        // Bounded min-ratio test.
        let mut min_theta: Option<BigRational> = if move_up {
            upper[j].as_ref().map(|u| u - &val[j])
        } else {
            lower[j].as_ref().map(|l| &val[j] - l)
        };
        let mut leaving: Option<(usize, usize, BigRational, BigRational)> = None;

        for (r, row) in rows.iter().enumerate() {
            let Some(a_rj) = row.get(&j) else {
                continue;
            };
            let b = row_basic[r];
            let slope = if move_up { a_rj.clone() } else { -a_rj };

            let candidate = if slope.is_pos() {
                upper[b].as_ref().map(|u| (&(u - &val[b]) / &slope, u.clone()))
            } else {
                let neg_slope = -slope;
                lower[b].as_ref().map(|l| (&(&val[b] - l) / &neg_slope, l.clone()))
            };

            let Some((theta_r, target_b)) = candidate else {
                continue;
            };

            let take = match &min_theta {
                None => true,
                Some(best) => match theta_r.cmp(best) {
                    Ordering::Less => true,
                    Ordering::Greater => false,
                    Ordering::Equal => match &leaving {
                        // Bland's rule: smallest basic variable index wins ties.
                        None => true,
                        Some((_, best_b, _, _)) => b < *best_b,
                    },
                },
            };

            if take {
                min_theta = Some(theta_r);
                leaving = Some((r, b, a_rj.clone(), target_b));
            }
        }

        let theta = min_theta.expect("Phase-I objective W >= 0 must bound step size");
        let delta_j = if move_up { theta } else { -theta };

        match leaving {
            None => {
                // Bound flip on entering variable j.
                val[j] = &val[j] + &delta_j;
                w_val = &w_val + &(&oj * &delta_j);
                for (r, row) in rows.iter().enumerate() {
                    if let Some(a_rj) = row.get(&j) {
                        let b = row_basic[r];
                        val[b] = &val[b] + &(a_rj * &delta_j);
                    }
                }
            }
            Some((r, b, a, target_b)) => {
                // Pivot (b leaves row r, j enters).
                val[j] = &val[j] + &delta_j;
                val[b] = target_b;
                w_val = &w_val + &(&oj * &delta_j);

                // Once an artificial variable leaves the basis at 0, freeze it at 0.
                if is_artificial[b] && val[b].is_zero() {
                    upper[b] = Some(BigRational::zero());
                }

                rows[r].remove(&j);
                let inv_a = &BigRational::from_bigint(BigInt::one()) / &a;
                for coeff in rows[r].values_mut() {
                    *coeff = -(&*coeff * &inv_a);
                }
                rows[r].insert(b, inv_a);
                row_basic[r] = j;

                let pivot_row: Vec<(usize, BigRational)> =
                    rows[r].iter().map(|(&t, c)| (t, c.clone())).collect();

                if let Some(obj_j) = obj.remove(&j) {
                    for (t, r_coeff) in &pivot_row {
                        let term = &obj_j * r_coeff;
                        add_to_map(&mut obj, *t, &term);
                    }
                }

                for (k, row_k) in rows.iter_mut().enumerate() {
                    if k == r {
                        continue;
                    }
                    if let Some(ckj) = row_k.remove(&j) {
                        let bk = row_basic[k];
                        val[bk] = &val[bk] + &(&ckj * &delta_j);
                        for (t, r_coeff) in &pivot_row {
                            let term = &ckj * r_coeff;
                            add_to_map(row_k, *t, &term);
                        }
                    }
                }
            }
        }
    }
}

fn add_to_map(map: &mut BTreeMap<usize, BigRational>, key: usize, delta: &BigRational) {
    if delta.is_zero() {
        return;
    }
    let remove = {
        let entry = map.entry(key).or_insert_with(BigRational::zero);
        *entry = &*entry + delta;
        entry.is_zero()
    };
    if remove {
        map.remove(&key);
    }
}
