//! Multi-timeline future branch projection over inferred rules.

use crate::InferredRule;

/// A single projected future timeline branch evaluated under an [`InferredRule`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FutureBranch {
    /// Human-readable branch label (e.g., `"+50 USD"`).
    pub label: String,
    /// Projected gross input (`current_gross + delta`).
    pub projected_gross: i64,
    /// Projected net output (`rule.apply(projected_gross)`).
    pub projected_net: i64,
    /// Whether `projected_net >= goal`.
    pub reaches_goal: bool,
}

/// Projects multiple future scenarios from `current_gross` across candidate `(label, delta)` branches.
pub fn project_futures(
    current_gross: i64,
    rule: &InferredRule,
    goal: i64,
    deltas: &[(&str, i64)],
) -> Vec<FutureBranch> {
    deltas
        .iter()
        .map(|&(label, delta)| {
            let projected_gross = current_gross.saturating_add(delta);
            let projected_net = rule.apply(projected_gross);
            FutureBranch {
                label: label.to_string(),
                projected_gross,
                projected_net,
                reaches_goal: projected_net >= goal,
            }
        })
        .collect()
}
