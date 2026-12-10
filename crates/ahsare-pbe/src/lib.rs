//! Ahsare Programming-by-Example (PBE) rule synthesizer and Multi-Timeline future projector.

mod error;
mod future;
mod rule;
mod synth;

pub use error::PbeError;
pub use future::{project_futures, FutureBranch};
pub use rule::{ExamplePair, InferredRule, LearnedRuleKind};
pub use synth::PbeSynthesizer;

#[cfg(test)]
mod tests {
    use super::*;
    use ahsare_ast::{BinOp, CapabilityMask, Expr, Ownership, TypeExpr};

    /// Pure reference AST interpreter matching `ahsare-jit`'s `i64` semantics.
    fn eval_ast_i64(expr: &Expr, x: i64) -> i64 {
        match expr {
            Expr::IntLit(v) => *v,
            Expr::LocalVar { debruijn_idx: 0, .. } => x,
            Expr::BinOp { op, left, right } => {
                let l = eval_ast_i64(left, x);
                let r = eval_ast_i64(right, x);
                match op {
                    BinOp::Add => l.wrapping_add(r),
                    BinOp::Sub => l.wrapping_sub(r),
                    BinOp::Mul => l.wrapping_mul(r),
                    BinOp::Div => l.wrapping_div(r),
                    BinOp::Lt => i64::from(l < r),
                    BinOp::Gt => i64::from(l > r),
                    BinOp::Eq => i64::from(l == r),
                    _ => panic!("unexpected BinOp in PBE AST: {op:?}"),
                }
            }
            Expr::If {
                cond,
                then_branch,
                else_branch,
            } => {
                if eval_ast_i64(cond, x) != 0 {
                    eval_ast_i64(then_branch, x)
                } else {
                    eval_ast_i64(else_branch, x)
                }
            }
            other => panic!("unexpected Expr in PBE AST: {other:?}"),
        }
    }

    #[test]
    fn infer_percentage_discount_ratio() {
        let examples = [
            ExamplePair {
                input: 100,
                output: 90,
            },
            ExamplePair {
                input: 200,
                output: 180,
            },
        ];

        let rule = PbeSynthesizer::infer_rule(&examples).expect("should infer 9/10 ratio");
        assert_eq!(
            rule.kind,
            LearnedRuleKind::RatioAndOffset {
                num: 9,
                den: 10,
                offset: 0,
            }
        );
        assert_eq!(rule.apply(50), 45);
        assert_eq!(rule.describe_tr(), "%10 İndirim — Net = 9/10 · Brüt");
        assert!(rule.describe_tr().contains("%10 İndirim"));
        assert_eq!(rule.describe_en(), "10% Discount — Net = 9/10 * Gross");
    }

    #[test]
    fn infer_threshold_discount() {
        let examples = [
            ExamplePair {
                input: 40,
                output: 40,
            },
            ExamplePair {
                input: 100,
                output: 90,
            },
        ];

        let rule = PbeSynthesizer::infer_rule(&examples).expect("should infer threshold discount");
        assert_eq!(
            rule.kind,
            LearnedRuleKind::ThresholdDiscount {
                threshold: 50,
                discount: 10,
            }
        );
        assert_eq!(rule.apply(40), 40);
        assert_eq!(rule.apply(50), 40);
        assert_eq!(rule.apply(100), 90);
        assert_eq!(rule.apply(200), 190);
        assert_eq!(rule.describe_tr(), "50+ USD için 10 USD İndirim");
        assert_eq!(rule.describe_en(), "10 USD Discount for 50+ USD");
    }

    #[test]
    fn infer_pure_integer_offset() {
        let examples = [
            ExamplePair {
                input: 10,
                output: 15,
            },
            ExamplePair {
                input: 20,
                output: 25,
            },
        ];

        let rule = PbeSynthesizer::infer_rule(&examples).expect("should infer x + 5");
        assert_eq!(
            rule.kind,
            LearnedRuleKind::RatioAndOffset {
                num: 1,
                den: 1,
                offset: 5,
            }
        );
        assert_eq!(rule.apply(100), 105);
        assert_eq!(rule.describe_tr(), "Net = Brüt + 5");
        assert_eq!(rule.describe_en(), "Net = Gross + 5");
    }

    #[test]
    fn infer_identity_and_constant_rules() {
        let id_rule = PbeSynthesizer::infer_rule(&[
            ExamplePair {
                input: 10,
                output: 10,
            },
            ExamplePair {
                input: 50,
                output: 50,
            },
        ])
        .expect("should infer identity");
        assert_eq!(
            id_rule.kind,
            LearnedRuleKind::RatioAndOffset {
                num: 1,
                den: 1,
                offset: 0,
            }
        );
        assert_eq!(id_rule.apply(77), 77);

        let const_rule = PbeSynthesizer::infer_rule(&[
            ExamplePair {
                input: 10,
                output: 42,
            },
            ExamplePair {
                input: 50,
                output: 42,
            },
        ])
        .expect("should infer constant");
        assert_eq!(const_rule.kind, LearnedRuleKind::Constant(42));
        assert_eq!(const_rule.apply(999), 42);
    }

    #[test]
    fn infer_general_ratio_with_offset() {
        let examples = [
            ExamplePair {
                input: 100,
                output: 95,
            },
            ExamplePair {
                input: 200,
                output: 185,
            },
        ];

        let rule = PbeSynthesizer::infer_rule(&examples).expect("should infer 9/10 * x + 5");
        assert_eq!(
            rule.kind,
            LearnedRuleKind::RatioAndOffset {
                num: 9,
                den: 10,
                offset: 5,
            }
        );
        assert_eq!(rule.apply(50), 50);
    }

    #[test]
    fn reject_empty_and_contradictory_examples() {
        assert_eq!(PbeSynthesizer::infer_rule(&[]), Err(PbeError::EmptyExamples));

        let contradictory = [
            ExamplePair {
                input: 100,
                output: 90,
            },
            ExamplePair {
                input: 100,
                output: 80,
            },
        ];
        let err = PbeSynthesizer::infer_rule(&contradictory).unwrap_err();
        assert!(matches!(err, PbeError::NoConsistentRule(_)));

        let unmatchable = [
            ExamplePair {
                input: 1,
                output: 1,
            },
            ExamplePair {
                input: 2,
                output: 4,
            },
            ExamplePair {
                input: 3,
                output: 9,
            },
        ];
        let err_quad = PbeSynthesizer::infer_rule(&unmatchable).unwrap_err();
        assert!(matches!(err_quad, PbeError::NoConsistentRule(_)));
    }

    #[test]
    fn lower_to_ahsare_fn_and_semantic_hash() {
        let rules = [
            InferredRule::new(LearnedRuleKind::RatioAndOffset {
                num: 9,
                den: 10,
                offset: 0,
            }),
            InferredRule::new(LearnedRuleKind::RatioAndOffset {
                num: 1,
                den: 1,
                offset: 5,
            }),
            InferredRule::new(LearnedRuleKind::ThresholdDiscount {
                threshold: 50,
                discount: 10,
            }),
            InferredRule::new(LearnedRuleKind::Constant(42)),
        ];

        for rule in rules {
            let fn_a = rule.to_ahsare_fn("net_rule");
            let fn_b = rule.to_ahsare_fn("renamed_rule");
            assert_eq!(fn_a.name, "net_rule");
            assert_eq!(fn_a.params.len(), 1);
            assert_eq!(fn_a.params[0].name, "x");
            assert_eq!(fn_a.params[0].ownership, Ownership::Own);
            assert_eq!(fn_a.params[0].ty, TypeExpr::Int64);
            assert_eq!(fn_a.return_type, TypeExpr::Int64);
            assert_eq!(fn_a.capabilities, CapabilityMask::PURE);
            assert_eq!(fn_a.semantic_hash(), fn_b.semantic_hash());

            for sample in [-100, 0, 40, 49, 50, 100, 200] {
                assert_eq!(eval_ast_i64(&fn_a.body, sample), rule.apply(sample));
            }
        }
    }

    #[test]
    fn project_futures_computes_branches_and_goals() {
        let rule = PbeSynthesizer::infer_rule(&[
            ExamplePair {
                input: 100,
                output: 90,
            },
            ExamplePair {
                input: 200,
                output: 180,
            },
        ])
        .unwrap();

        let branches = project_futures(
            100,
            &rule,
            135,
            &[
                ("Mevcut", 0),
                ("+50 USD", 50),
                ("+100 USD", 100),
                ("-20 USD", -20),
            ],
        );

        assert_eq!(
            branches,
            vec![
                FutureBranch {
                    label: "Mevcut".to_string(),
                    projected_gross: 100,
                    projected_net: 90,
                    reaches_goal: false,
                },
                FutureBranch {
                    label: "+50 USD".to_string(),
                    projected_gross: 150,
                    projected_net: 135,
                    reaches_goal: true,
                },
                FutureBranch {
                    label: "+100 USD".to_string(),
                    projected_gross: 200,
                    projected_net: 180,
                    reaches_goal: true,
                },
                FutureBranch {
                    label: "-20 USD".to_string(),
                    projected_gross: 80,
                    projected_net: 72,
                    reaches_goal: false,
                },
            ]
        );
    }

    #[test]
    fn threshold_discount_prefers_round_boundaries_and_tight_fallback() {
        // Range [91, 120] -> picks 100
        let r1 = PbeSynthesizer::infer_rule(&[
            ExamplePair {
                input: 90,
                output: 90,
            },
            ExamplePair {
                input: 120,
                output: 105,
            },
        ])
        .unwrap();
        assert_eq!(
            r1.kind,
            LearnedRuleKind::ThresholdDiscount {
                threshold: 100,
                discount: 15,
            }
        );

        // Range [21, 30] -> picks 30 (round 10)
        let r2 = PbeSynthesizer::infer_rule(&[
            ExamplePair {
                input: 20,
                output: 20,
            },
            ExamplePair {
                input: 30,
                output: 25,
            },
        ])
        .unwrap();
        assert_eq!(
            r2.kind,
            LearnedRuleKind::ThresholdDiscount {
                threshold: 30,
                discount: 5,
            }
        );

        // Range [13, 15] -> falls back to min_discounted (15)
        let r3 = PbeSynthesizer::infer_rule(&[
            ExamplePair {
                input: 12,
                output: 12,
            },
            ExamplePair {
                input: 15,
                output: 10,
            },
        ])
        .unwrap();
        assert_eq!(
            r3.kind,
            LearnedRuleKind::ThresholdDiscount {
                threshold: 15,
                discount: 5,
            }
        );
    }
}
