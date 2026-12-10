//! Programming-by-Example synthesizer following Occam's-razor hypothesis ordering.

use crate::rule::reduce_ratio_i64;
use crate::{ExamplePair, InferredRule, LearnedRuleKind, PbeError};

/// Synthesizes an [`InferredRule`] from observed [`ExamplePair`] values.
pub struct PbeSynthesizer;

impl PbeSynthesizer {
    /// Infers the simplest rule consistent with every example in `examples`.
    ///
    /// Searches hypotheses in Occam's-razor order:
    /// 1. Identity (`x`) or constant (`c`)
    /// 2. Pure integer offset (`x + offset`)
    /// 3. Pure reduced rational ratio (`(x * num) / den`)
    /// 4. Piecewise threshold discount (`if x >= threshold { x - discount } else { x }`)
    /// 5. General reduced rational ratio + offset (`(x * num) / den + offset`)
    ///
    /// Every candidate is verified against all examples before being returned.
    pub fn infer_rule(examples: &[ExamplePair]) -> Result<InferredRule, PbeError> {
        if examples.is_empty() {
            return Err(PbeError::EmptyExamples);
        }

        if let Some(conflict) = find_contradiction(examples) {
            return Err(PbeError::NoConsistentRule(conflict));
        }

        // 1. Identity (`x`) / Constant (`c`)
        let identity = InferredRule::new(LearnedRuleKind::RatioAndOffset {
            num: 1,
            den: 1,
            offset: 0,
        });
        if verify_candidate(examples, identity) {
            return Ok(identity);
        }

        let constant = InferredRule::new(LearnedRuleKind::Constant(examples[0].output));
        if verify_candidate(examples, constant) {
            return Ok(constant);
        }

        // 2. Pure integer offset (`x + offset`)
        let diff = examples[0].output as i128 - examples[0].input as i128;
        if let Ok(offset) = i64::try_from(diff) {
            let pure_offset = InferredRule::new(LearnedRuleKind::RatioAndOffset {
                num: 1,
                den: 1,
                offset,
            });
            if verify_candidate(examples, pure_offset) {
                return Ok(pure_offset);
            }
        }

        // 3. Pure reduced rational ratio (`(x * num) / den`, `offset == 0`)
        if let Some(pure_ratio) = find_ratio_and_offset(examples, true) {
            return Ok(pure_ratio);
        }

        // 4. Piecewise threshold discount (`if x >= threshold { x - discount } else { x }`)
        if let Some(threshold_rule) = find_threshold_discount(examples) {
            return Ok(threshold_rule);
        }

        // 5. General reduced rational ratio + offset (`(x * num) / den + offset`)
        if let Some(ratio_offset) = find_ratio_and_offset(examples, false) {
            return Ok(ratio_offset);
        }

        Err(PbeError::NoConsistentRule(format!(
            "no hypothesis matched all {} example(s)",
            examples.len()
        )))
    }
}

fn verify_candidate(examples: &[ExamplePair], rule: InferredRule) -> bool {
    examples
        .iter()
        .all(|ex| rule.apply(ex.input) == ex.output)
}

fn find_contradiction(examples: &[ExamplePair]) -> Option<String> {
    for (i, a) in examples.iter().enumerate() {
        for b in &examples[i + 1..] {
            if a.input == b.input && a.output != b.output {
                return Some(format!(
                    "contradictory outputs for input {}: {} vs {}",
                    a.input, a.output, b.output
                ));
            }
        }
    }
    None
}

fn find_ratio_and_offset(examples: &[ExamplePair], require_zero_offset: bool) -> Option<InferredRule> {
    let mut best: Option<(InferredRule, (u8, i64, u128, u128))> = None;

    for (i, ex1) in examples.iter().enumerate() {
        for ex2 in &examples[i + 1..] {
            if ex1.input == ex2.input {
                continue;
            }
            let dx = ex2.input as i128 - ex1.input as i128;
            let dy = ex2.output as i128 - ex1.output as i128;
            if dy == 0 {
                continue;
            }
            let Some((num, den)) = reduce_ratio_i64(dy, dx) else {
                continue;
            };

            let implied_offset = ex1.output as i128 - (ex1.input as i128 * num as i128) / den as i128;
            let Ok(offset) = i64::try_from(implied_offset) else {
                continue;
            };
            if require_zero_offset && offset != 0 {
                continue;
            }

            let candidate = InferredRule::new(LearnedRuleKind::RatioAndOffset { num, den, offset });
            if !verify_candidate(examples, candidate) {
                continue;
            }

            let score = (
                u8::from(offset != 0),
                den,
                num.unsigned_abs() as u128,
                offset.unsigned_abs() as u128,
            );
            if best.as_ref().is_none_or(|(_, best_score)| score < *best_score) {
                best = Some((candidate, score));
            }
        }
    }

    best.map(|(rule, _)| rule)
}

fn find_threshold_discount(examples: &[ExamplePair]) -> Option<InferredRule> {
    let mut max_unchanged: Option<i64> = None;
    let mut min_discounted: Option<i64> = None;
    let mut discount_i128: Option<i128> = None;

    for ex in examples {
        if ex.output == ex.input {
            max_unchanged = Some(max_unchanged.map_or(ex.input, |m| m.max(ex.input)));
        } else {
            let d = ex.input as i128 - ex.output as i128;
            match discount_i128 {
                None => discount_i128 = Some(d),
                Some(prev) if prev != d => return None,
                Some(_) => {}
            }
            min_discounted = Some(min_discounted.map_or(ex.input, |m| m.min(ex.input)));
        }
    }

    let discount = i64::try_from(discount_i128?).ok()?;
    let high = min_discounted?;
    let low = match max_unchanged {
        Some(u) => {
            if u >= high {
                return None;
            }
            u.checked_add(1)?
        }
        None => i64::MIN,
    };

    // Prefer round 50/100 boundary, then round 10 boundary, otherwise exact min_discounted.
    let threshold = smallest_multiple_in_range(low, high, 50)
        .or_else(|| smallest_multiple_in_range(low, high, 10))
        .unwrap_or(high);

    let candidate = InferredRule::new(LearnedRuleKind::ThresholdDiscount {
        threshold,
        discount,
    });
    if verify_candidate(examples, candidate) {
        Some(candidate)
    } else {
        None
    }
}

fn smallest_multiple_in_range(low: i64, high: i64, step: i64) -> Option<i64> {
    if low > high || step <= 0 {
        return None;
    }
    let low = low as i128;
    let high = high as i128;
    let step = step as i128;
    let first = low.div_euclid(step) * step;
    let candidate = if first < low { first + step } else { first };
    if candidate <= high {
        i64::try_from(candidate).ok()
    } else {
        None
    }
}
