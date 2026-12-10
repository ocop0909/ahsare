//! Rule representations, evaluation, human descriptions, and Ahsare AST lowering.

use ahsare_ast::{BinOp, CapabilityMask, Expr, FnDef, Ownership, Param, TypeExpr};

/// A single observed input/output example pair for rule synthesis.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExamplePair {
    /// Observed input value (e.g., gross amount).
    pub input: i64,
    /// Observed output value (e.g., net amount).
    pub output: i64,
}

/// Hypothesis family for synthesized integer rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LearnedRuleKind {
    /// Linear rational scaling and integer offset: `(input * num) / den + offset`.
    ///
    /// Synthesized rules always have `num/den` reduced by GCD with `den > 0`.
    RatioAndOffset {
        /// Numerator of the rational multiplier.
        num: i64,
        /// Denominator of the rational multiplier (must be `> 0`).
        den: i64,
        /// Additive integer offset.
        offset: i64,
    },
    /// Piecewise threshold discount: `if input >= threshold { input - discount } else { input }`.
    ThresholdDiscount {
        /// Minimum inclusive input required to trigger the discount.
        threshold: i64,
        /// Fixed integer amount subtracted when `input >= threshold`.
        discount: i64,
    },
    /// Constant output independent of input.
    Constant(i64),
}

/// A verified rule inferred from examples.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct InferredRule {
    /// Underlying mathematical form of the learned rule.
    pub kind: LearnedRuleKind,
}

impl InferredRule {
    /// Creates a new [`InferredRule`] with canonicalized rational parameters.
    pub fn new(kind: LearnedRuleKind) -> Self {
        let kind = match kind {
            LearnedRuleKind::RatioAndOffset { num, den, offset } => {
                if let Some((r_num, r_den)) = reduce_ratio_i64(num as i128, den as i128) {
                    LearnedRuleKind::RatioAndOffset {
                        num: r_num,
                        den: r_den,
                        offset,
                    }
                } else {
                    LearnedRuleKind::RatioAndOffset { num, den, offset }
                }
            }
            other => other,
        };
        Self { kind }
    }

    /// Evaluates the rule on an `i64` input.
    pub fn apply(&self, input: i64) -> i64 {
        match self.kind {
            LearnedRuleKind::RatioAndOffset { num, den, offset } => {
                if den == 0 {
                    return offset;
                }
                let scaled = (input as i128 * num as i128) / (den as i128);
                (scaled + offset as i128) as i64
            }
            LearnedRuleKind::ThresholdDiscount {
                threshold,
                discount,
            } => {
                if input >= threshold {
                    input.wrapping_sub(discount)
                } else {
                    input
                }
            }
            LearnedRuleKind::Constant(c) => c,
        }
    }

    /// Returns a human-readable Turkish description of the inferred rule.
    pub fn describe_tr(&self) -> String {
        match self.kind {
            LearnedRuleKind::Constant(c) => format!("Sabit Değer — Net = {c}"),
            LearnedRuleKind::ThresholdDiscount {
                threshold,
                discount,
            } => {
                if discount >= 0 {
                    format!("{threshold}+ USD için {discount} USD İndirim")
                } else {
                    format!(
                        "{threshold}+ USD için {} USD Ek Ücret",
                        discount.unsigned_abs()
                    )
                }
            }
            LearnedRuleKind::RatioAndOffset { num, den, offset } => {
                let (num, den) = reduce_ratio_i64(num as i128, den as i128).unwrap_or((num, den));
                if num == 0 {
                    return format!("Sabit Değer — Net = {offset}");
                }
                if num == 1 && den == 1 {
                    return match offset.cmp(&0) {
                        std::cmp::Ordering::Equal => "Birebir — Net = Brüt".to_string(),
                        std::cmp::Ordering::Greater => format!("Net = Brüt + {offset}"),
                        std::cmp::Ordering::Less => {
                            format!("Net = Brüt - {}", offset.unsigned_abs())
                        }
                    };
                }
                if offset == 0 && den > 0 {
                    if num > 0 && num < den && ((den - num) * 100) % den == 0 {
                        let pct = ((den - num) * 100) / den;
                        return format!("%{pct} İndirim — Net = {num}/{den} · Brüt");
                    }
                    if num > den && ((num - den) * 100) % den == 0 {
                        let pct = ((num - den) * 100) / den;
                        return format!("%{pct} Artış — Net = {num}/{den} · Brüt");
                    }
                    return format!("Net = {num}/{den} · Brüt");
                }
                match offset.cmp(&0) {
                    std::cmp::Ordering::Equal => format!("Net = {num}/{den} · Brüt"),
                    std::cmp::Ordering::Greater => format!("Net = ({num}/{den} · Brüt) + {offset}"),
                    std::cmp::Ordering::Less => {
                        format!("Net = ({num}/{den} · Brüt) - {}", offset.unsigned_abs())
                    }
                }
            }
        }
    }

    /// Returns a human-readable English description of the inferred rule.
    pub fn describe_en(&self) -> String {
        match self.kind {
            LearnedRuleKind::Constant(c) => format!("Constant — Net = {c}"),
            LearnedRuleKind::ThresholdDiscount {
                threshold,
                discount,
            } => {
                if discount >= 0 {
                    format!("{discount} USD Discount for {threshold}+ USD")
                } else {
                    format!(
                        "{} USD Surcharge for {threshold}+ USD",
                        discount.unsigned_abs()
                    )
                }
            }
            LearnedRuleKind::RatioAndOffset { num, den, offset } => {
                let (num, den) = reduce_ratio_i64(num as i128, den as i128).unwrap_or((num, den));
                if num == 0 {
                    return format!("Constant — Net = {offset}");
                }
                if num == 1 && den == 1 {
                    return match offset.cmp(&0) {
                        std::cmp::Ordering::Equal => "Identity — Net = Gross".to_string(),
                        std::cmp::Ordering::Greater => format!("Net = Gross + {offset}"),
                        std::cmp::Ordering::Less => {
                            format!("Net = Gross - {}", offset.unsigned_abs())
                        }
                    };
                }
                if offset == 0 && den > 0 {
                    if num > 0 && num < den && ((den - num) * 100) % den == 0 {
                        let pct = ((den - num) * 100) / den;
                        return format!("{pct}% Discount — Net = {num}/{den} * Gross");
                    }
                    if num > den && ((num - den) * 100) % den == 0 {
                        let pct = ((num - den) * 100) / den;
                        return format!("+{pct}% Markup — Net = {num}/{den} * Gross");
                    }
                    return format!("Net = {num}/{den} * Gross");
                }
                match offset.cmp(&0) {
                    std::cmp::Ordering::Equal => format!("Net = {num}/{den} * Gross"),
                    std::cmp::Ordering::Greater => {
                        format!("Net = ({num}/{den} * Gross) + {offset}")
                    }
                    std::cmp::Ordering::Less => {
                        format!("Net = ({num}/{den} * Gross) - {}", offset.unsigned_abs())
                    }
                }
            }
        }
    }

    /// Lowers this rule into a pure 1-parameter `Int64 -> Int64` [`ahsare_ast::FnDef`].
    ///
    /// The emitted AST uses only integer operations and `If` + `Lt` comparisons supported
    /// by Ahsare's Cranelift JIT compiler.
    pub fn to_ahsare_fn(&self, name: &str) -> FnDef {
        let param_x = || Expr::LocalVar {
            name: "x".to_string(),
            debruijn_idx: 0,
        };

        let body = match self.kind {
            LearnedRuleKind::Constant(c) => Expr::IntLit(c),
            LearnedRuleKind::RatioAndOffset { num, den, offset } => {
                let (num, den) = reduce_ratio_i64(num as i128, den as i128).unwrap_or((num, den));
                if num == 0 || den == 0 {
                    Expr::IntLit(offset)
                } else {
                    let scaled = if num == 1 && den == 1 {
                        param_x()
                    } else if den == 1 {
                        Expr::BinOp {
                            op: BinOp::Mul,
                            left: Box::new(param_x()),
                            right: Box::new(Expr::IntLit(num)),
                        }
                    } else {
                        let numerator = if num == 1 {
                            param_x()
                        } else {
                            Expr::BinOp {
                                op: BinOp::Mul,
                                left: Box::new(param_x()),
                                right: Box::new(Expr::IntLit(num)),
                            }
                        };
                        Expr::BinOp {
                            op: BinOp::Div,
                            left: Box::new(numerator),
                            right: Box::new(Expr::IntLit(den)),
                        }
                    };

                    if offset == 0 {
                        scaled
                    } else {
                        Expr::BinOp {
                            op: BinOp::Add,
                            left: Box::new(scaled),
                            right: Box::new(Expr::IntLit(offset)),
                        }
                    }
                }
            }
            LearnedRuleKind::ThresholdDiscount {
                threshold,
                discount,
            } => {
                // `input >= threshold` is equivalent to `!(input < threshold)`.
                let then_unchanged = param_x();
                let else_discounted = if discount == 0 {
                    param_x()
                } else {
                    Expr::BinOp {
                        op: BinOp::Sub,
                        left: Box::new(param_x()),
                        right: Box::new(Expr::IntLit(discount)),
                    }
                };
                Expr::If {
                    cond: Box::new(Expr::BinOp {
                        op: BinOp::Lt,
                        left: Box::new(param_x()),
                        right: Box::new(Expr::IntLit(threshold)),
                    }),
                    then_branch: Box::new(then_unchanged),
                    else_branch: Box::new(else_discounted),
                }
            }
        };

        FnDef {
            name: name.to_string(),
            params: vec![Param {
                name: "x".to_string(),
                ownership: Ownership::Own,
                ty: TypeExpr::Int64,
            }],
            return_type: TypeExpr::Int64,
            capabilities: CapabilityMask::PURE,
            body,
        }
    }
}

/// Reduces `num / den` by GCD with `den > 0`. Returns `None` if `den == 0` or out of `i64` range.
pub(crate) fn reduce_ratio_i64(num: i128, den: i128) -> Option<(i64, i64)> {
    if den == 0 {
        return None;
    }
    let (num, den) = if den < 0 { (-num, -den) } else { (num, den) };
    if num == 0 {
        return Some((0, 1));
    }
    let g = gcd_u128(num.unsigned_abs(), den.unsigned_abs()) as i128;
    let r_num = i64::try_from(num / g).ok()?;
    let r_den = i64::try_from(den / g).ok()?;
    Some((r_num, r_den))
}

fn gcd_u128(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        let r = a % b;
        a = b;
        b = r;
    }
    a
}
