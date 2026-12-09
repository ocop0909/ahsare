use super::*;
use ahsare_ast::{BinOp, CapabilityMask, Expr, FnDef, NodeHash, Ownership, Param, TypeExpr};
use std::f64::consts::PI;

fn make_param(name: &str, ownership: Ownership, ty: TypeExpr) -> Param {
    Param {
        name: name.to_string(),
        ownership,
        ty,
    }
}

fn make_add_fn() -> FnDef {
    FnDef {
        name: "add".to_string(),
        params: vec![
            make_param("a", Ownership::Own, TypeExpr::Int64),
            make_param("b", Ownership::Own, TypeExpr::Int64),
        ],
        return_type: TypeExpr::Int64,
        capabilities: CapabilityMask::PURE,
        body: Expr::BinOp {
            op: BinOp::Add,
            left: Box::new(Expr::LocalVar {
                name: "a".to_string(),
                debruijn_idx: 0,
            }),
            right: Box::new(Expr::LocalVar {
                name: "b".to_string(),
                debruijn_idx: 1,
            }),
        },
    }
}

#[test]
fn contract_verifier_proven_add_positive_intervals() {
    let func = make_add_fn();
    let spec = ContractSpec {
        min_param0: 1,
        max_param0: 50,
        min_result: Some(2),
        max_result: Some(100),
        max_solver_ms: 100,
    };

    let outcome = ContractVerifier::verify(&func, &spec);
    match outcome {
        VerificationOutcome::Proven { proof_hash, .. } => {
            assert_eq!(proof_hash, func.semantic_hash());
        }
        other => panic!("expected Proven, got {other:?}"),
    }
}

#[test]
fn contract_verifier_counterexample_exceeds_bound() {
    let func = make_add_fn();
    let spec = ContractSpec {
        min_param0: 1,
        max_param0: 50,
        min_result: Some(2),
        max_result: Some(80),
        max_solver_ms: 100,
    };

    let outcome = ContractVerifier::verify(&func, &spec);
    match outcome {
        VerificationOutcome::Counterexample { input_desc, detail } => {
            assert!(!input_desc.is_empty());
            assert!(detail.contains("80"));
        }
        other => panic!("expected Counterexample, got {other:?}"),
    }
}

#[test]
fn contract_verifier_counterexample_below_min_bound() {
    let func = FnDef {
        name: "sub".to_string(),
        params: vec![
            make_param("a", Ownership::Own, TypeExpr::Int64),
            make_param("b", Ownership::Own, TypeExpr::Int64),
        ],
        return_type: TypeExpr::Int64,
        capabilities: CapabilityMask::PURE,
        body: Expr::BinOp {
            op: BinOp::Sub,
            left: Box::new(Expr::LocalVar {
                name: "a".to_string(),
                debruijn_idx: 0,
            }),
            right: Box::new(Expr::LocalVar {
                name: "b".to_string(),
                debruijn_idx: 1,
            }),
        },
    };
    let spec = ContractSpec {
        min_param0: 1,
        max_param0: 10,
        min_result: Some(0),
        max_result: None,
        max_solver_ms: 100,
    };

    let outcome = ContractVerifier::verify(&func, &spec);
    assert!(matches!(outcome, VerificationOutcome::Counterexample { .. }));
}

#[test]
fn contract_verifier_div_by_zero_and_safe_div() {
    let div_fn = FnDef {
        name: "safe_div".to_string(),
        params: vec![make_param("x", Ownership::Own, TypeExpr::Int64)],
        return_type: TypeExpr::Int64,
        capabilities: CapabilityMask::PURE,
        body: Expr::BinOp {
            op: BinOp::Div,
            left: Box::new(Expr::IntLit(100)),
            right: Box::new(Expr::LocalVar {
                name: "x".to_string(),
                debruijn_idx: 0,
            }),
        },
    };

    let unsafe_spec = ContractSpec {
        min_param0: -5,
        max_param0: 5,
        min_result: None,
        max_result: None,
        max_solver_ms: 100,
    };
    assert!(matches!(
        ContractVerifier::verify(&div_fn, &unsafe_spec),
        VerificationOutcome::Counterexample { .. }
    ));

    let safe_spec = ContractSpec {
        min_param0: 2,
        max_param0: 10,
        min_result: Some(10),
        max_result: Some(50),
        max_solver_ms: 100,
    };
    assert!(matches!(
        ContractVerifier::verify(&div_fn, &safe_spec),
        VerificationOutcome::Proven { .. }
    ));
}

#[test]
fn contract_verifier_if_let_block_return_abs() {
    // fn abs_plus_one(x: Int64) -> Int64 {
    //     let y = if x < 0 { 0 - x } else { x };
    //     return y + 1;
    // }
    let abs_fn = FnDef {
        name: "abs_plus_one".to_string(),
        params: vec![make_param("x", Ownership::Own, TypeExpr::Int64)],
        return_type: TypeExpr::Int64,
        capabilities: CapabilityMask::PURE,
        body: Expr::Block(vec![
            Expr::Let {
                name: "y".to_string(),
                ty: Some(TypeExpr::Int64),
                value: Box::new(Expr::If {
                    cond: Box::new(Expr::BinOp {
                        op: BinOp::Lt,
                        left: Box::new(Expr::LocalVar {
                            name: "x".to_string(),
                            debruijn_idx: 0,
                        }),
                        right: Box::new(Expr::IntLit(0)),
                    }),
                    then_branch: Box::new(Expr::BinOp {
                        op: BinOp::Sub,
                        left: Box::new(Expr::IntLit(0)),
                        right: Box::new(Expr::LocalVar {
                            name: "x".to_string(),
                            debruijn_idx: 0,
                        }),
                    }),
                    else_branch: Box::new(Expr::LocalVar {
                        name: "x".to_string(),
                        debruijn_idx: 0,
                    }),
                }),
            },
            Expr::Return(Box::new(Expr::BinOp {
                op: BinOp::Add,
                left: Box::new(Expr::LocalVar {
                    name: "y".to_string(),
                    debruijn_idx: 0,
                }),
                right: Box::new(Expr::IntLit(1)),
            })),
        ]),
    };

    let spec = ContractSpec {
        min_param0: -10,
        max_param0: 10,
        min_result: Some(1),
        max_result: Some(11),
        max_solver_ms: 100,
    };
    assert!(matches!(
        ContractVerifier::verify(&abs_fn, &spec),
        VerificationOutcome::Proven { .. }
    ));
}

#[test]
fn contract_verifier_fallback_when_zero_solver_ms() {
    let func = make_add_fn();
    let spec = ContractSpec {
        min_param0: 1,
        max_param0: 50,
        min_result: Some(2),
        max_result: Some(100),
        max_solver_ms: 0,
    };

    let outcome = ContractVerifier::verify(&func, &spec);
    match outcome {
        VerificationOutcome::FallbackRuntime {
            reason,
            fuzz_passed,
        } => {
            assert!(!reason.is_empty());
            assert!(fuzz_passed > 0);
        }
        other => panic!("expected FallbackRuntime, got {other:?}"),
    }
}

#[test]
fn contract_verifier_fallback_on_unsupported_dynamic_expr() {
    let dynamic_fn = FnDef {
        name: "call_dynamic".to_string(),
        params: vec![make_param("x", Ownership::Own, TypeExpr::Int64)],
        return_type: TypeExpr::Int64,
        capabilities: CapabilityMask::PURE,
        body: Expr::Call {
            target_hash: NodeHash::ZERO,
            args: vec![Expr::LocalVar {
                name: "x".to_string(),
                debruijn_idx: 0,
            }],
        },
    };
    let spec = ContractSpec {
        min_param0: 0,
        max_param0: 10,
        min_result: None,
        max_result: None,
        max_solver_ms: 100,
    };

    let outcome = ContractVerifier::verify(&dynamic_fn, &spec);
    assert!(matches!(
        outcome,
        VerificationOutcome::FallbackRuntime { .. }
    ));
}

#[test]
fn wcet_rejects_shared_ownership_when_forbid_alloc() {
    let func = FnDef {
        name: "shared_fn".to_string(),
        params: vec![make_param("x", Ownership::Shared, TypeExpr::Int64)],
        return_type: TypeExpr::Int64,
        capabilities: CapabilityMask::PURE,
        body: Expr::LocalVar {
            name: "x".to_string(),
            debruijn_idx: 0,
        },
    };
    let strict_profile = RealtimeProfile {
        target: TargetCpu::CortexM4,
        max_us: 10,
        forbid_alloc: true,
    };

    assert_eq!(
        WcetAnalyzer::analyze(&func, &strict_profile),
        Err(WcetError::SharedOwnershipForbidden)
    );

    let relaxed_profile = RealtimeProfile {
        target: TargetCpu::CortexM4,
        max_us: 10,
        forbid_alloc: false,
    };
    assert!(WcetAnalyzer::analyze(&func, &relaxed_profile).is_ok());
}

#[test]
fn wcet_rejects_nondeterministic_capabilities() {
    for cap in [
        CapabilityMask::NET,
        CapabilityMask::DB,
        CapabilityMask::MESH,
        CapabilityMask::FS,
    ] {
        let mut func = make_add_fn();
        func.capabilities = cap;

        let profile = RealtimeProfile {
            target: TargetCpu::Arm64,
            max_us: 100,
            forbid_alloc: true,
        };

        assert_eq!(
            WcetAnalyzer::analyze(&func, &profile),
            Err(WcetError::NonDeterministicCapability(cap))
        );
    }
}

#[test]
fn wcet_accepts_pure_no_alloc_arithmetic_within_budget() {
    let func = make_add_fn();
    let profile = RealtimeProfile {
        target: TargetCpu::CortexM4,
        max_us: 1,
        forbid_alloc: true,
    };

    let report = WcetAnalyzer::analyze(&func, &profile).expect("pure add should pass WCET");
    assert_eq!(report.target, TargetCpu::CortexM4);
    assert!(report.within_budget);
    assert_eq!(report.worst_case_cycles, 3);
    assert!((report.worst_case_us - (3.0 / 168.0)).abs() < 1e-12);
}

#[test]
fn wcet_rejects_budget_exceeded() {
    // 20 chained multiplications -> > 80 cycles on CortexM4 -> > 0 us if max_us == 0
    let mut expr = Expr::IntLit(2);
    for _ in 0..30 {
        expr = Expr::BinOp {
            op: BinOp::Mul,
            left: Box::new(expr),
            right: Box::new(Expr::IntLit(3)),
        };
    }
    let func = FnDef {
        name: "heavy".to_string(),
        params: vec![],
        return_type: TypeExpr::Int64,
        capabilities: CapabilityMask::PURE,
        body: expr,
    };
    let profile = RealtimeProfile {
        target: TargetCpu::CortexM4,
        max_us: 0,
        forbid_alloc: true,
    };

    assert!(matches!(
        WcetAnalyzer::analyze(&func, &profile),
        Err(WcetError::BudgetExceeded { max_us: 0, .. })
    ));
}

#[test]
fn quantum_simulator_bell_state_probabilities() {
    let mut sim = QuantumSimulator::new(2);
    sim.hadamard(0);
    sim.cnot(0, 1);

    let probs = sim.probabilities();
    let expected = [0.5, 0.0, 0.0, 0.5];
    assert_eq!(probs.len(), expected.len());
    for (actual, exp) in probs.iter().zip(expected.iter()) {
        assert!(
            (actual - exp).abs() < 1e-9,
            "probability mismatch: actual={actual}, expected={exp}"
        );
    }

    let sum: f64 = probs.iter().sum();
    assert!((sum - 1.0).abs() < 1e-12);
}

#[test]
fn quantum_simulator_rz_and_measurement() {
    // H -> Rz(PI) -> H maps |0> to |1> (up to global phase)
    let mut sim = QuantumSimulator::new(1);
    sim.hadamard(0);
    sim.rz(0, PI);
    sim.hadamard(0);

    let probs = sim.probabilities();
    assert!(probs[0].abs() < 1e-9);
    assert!((probs[1] - 1.0).abs() < 1e-9);

    // Deterministic measurement of |1>
    assert_eq!(sim.measure_all(42), vec![1]);

    // Bell state measurement always produces correlated bits [0, 0] or [1, 1]
    let mut bell = QuantumSimulator::new(2);
    bell.hadamard(0);
    bell.cnot(0, 1);
    for seed in 0..32 {
        let bits = bell.measure_all(seed);
        assert_eq!(bits.len(), 2);
        assert_eq!(bits[0], bits[1]);
        assert_eq!(bits, bell.measure_all(seed));
    }
}

#[test]
fn quantum_simulator_three_qubit_ghz() {
    let mut sim = QuantumSimulator::new(3);
    sim.hadamard(0);
    sim.cnot(0, 1);
    sim.cnot(0, 2);

    let probs = sim.probabilities();
    assert!((probs[0] - 0.5).abs() < 1e-9);
    assert!((probs[7] - 0.5).abs() < 1e-9);
    for idx in 1..7 {
        assert!(probs[idx].abs() < 1e-9);
    }
}
