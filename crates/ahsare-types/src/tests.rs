use super::*;
use ahsare_ast::{
    AstModule, BinOp, CapabilityMask, DimVec, Expr, FnDef, NodeHash, Ownership, Param, TypeExpr,
};

fn qty(dim: DimVec) -> TypeExpr {
    TypeExpr::Qty(Box::new(TypeExpr::Float64), dim)
}

#[test]
fn dimensional_analysis_accepts_valid_algebra_and_rejects_mismatch() {
    // fn velocity(dist: Qty<f64, METER>, time: Qty<f64, SECOND>) -> Qty<f64, VELOCITY>
    let valid_fn = FnDef {
        name: "compute_velocity".to_string(),
        params: vec![
            Param {
                name: "dist".to_string(),
                ownership: Ownership::Own,
                ty: qty(DimVec::METER),
            },
            Param {
                name: "time".to_string(),
                ownership: Ownership::Own,
                ty: qty(DimVec::SECOND),
            },
        ],
        return_type: qty(DimVec::VELOCITY),
        capabilities: CapabilityMask::PURE,
        body: Expr::BinOp {
            op: BinOp::Div,
            left: Box::new(Expr::LocalVar {
                name: "dist".to_string(),
                debruijn_idx: 0,
            }),
            right: Box::new(Expr::LocalVar {
                name: "time".to_string(),
                debruijn_idx: 1,
            }),
        },
    };

    let checker = TypeChecker::new();
    assert_eq!(
        checker.check_fn(&valid_fn).expect("velocity check should pass"),
        qty(DimVec::VELOCITY)
    );

    // USD + USD -> USD passes
    let usd_add = FnDef {
        name: "sum_usd".to_string(),
        params: vec![
            Param {
                name: "a".to_string(),
                ownership: Ownership::Own,
                ty: qty(DimVec::USD),
            },
            Param {
                name: "b".to_string(),
                ownership: Ownership::Own,
                ty: qty(DimVec::USD),
            },
        ],
        return_type: qty(DimVec::USD),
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
    };
    assert_eq!(
        checker.check_fn(&usd_add).expect("USD + USD should pass"),
        qty(DimVec::USD)
    );

    // Velocity + Acceleration -> DimensionMismatch
    let invalid_fn = FnDef {
        name: "bad_physics".to_string(),
        params: vec![
            Param {
                name: "v".to_string(),
                ownership: Ownership::Own,
                ty: qty(DimVec::VELOCITY),
            },
            Param {
                name: "a".to_string(),
                ownership: Ownership::Own,
                ty: qty(DimVec::ACCELERATION),
            },
        ],
        return_type: qty(DimVec::VELOCITY),
        capabilities: CapabilityMask::PURE,
        body: Expr::BinOp {
            op: BinOp::Add,
            left: Box::new(Expr::LocalVar {
                name: "v".to_string(),
                debruijn_idx: 0,
            }),
            right: Box::new(Expr::LocalVar {
                name: "a".to_string(),
                debruijn_idx: 1,
            }),
        },
    };
    let err = checker.check_fn(&invalid_fn).unwrap_err();
    assert_eq!(
        err,
        TypeError::DimensionMismatch {
            op: BinOp::Add,
            left: DimVec::VELOCITY,
            right: DimVec::ACCELERATION,
        }
    );
}

#[test]
fn transitive_capability_security_enforced() {
    let net_callee = FnDef {
        name: "fetch_remote".to_string(),
        params: vec![],
        return_type: TypeExpr::Int64,
        capabilities: CapabilityMask::NET,
        body: Expr::IntLit(200),
    };
    let callee_hash = net_callee.semantic_hash();

    let authorized_caller = FnDef {
        name: "sync_handler".to_string(),
        params: vec![],
        return_type: TypeExpr::Int64,
        capabilities: CapabilityMask::NET.union(CapabilityMask::CLOCK),
        body: Expr::Call {
            target_hash: callee_hash,
            args: vec![],
        },
    };

    let pure_caller = FnDef {
        name: "pure_helper".to_string(),
        params: vec![],
        return_type: TypeExpr::Int64,
        capabilities: CapabilityMask::PURE,
        body: Expr::Call {
            target_hash: callee_hash,
            args: vec![],
        },
    };

    let mut checker = TypeChecker::new();
    let ok_module = AstModule {
        name: "cap_ok".to_string(),
        functions: vec![net_callee.clone(), authorized_caller],
    };
    assert!(checker.check_module(&ok_module).is_ok());

    let err = checker.check_fn(&pure_caller).unwrap_err();
    assert_eq!(
        err,
        TypeError::CapabilityViolation {
            caller: "pure_helper".to_string(),
            callee_hash,
            missing: CapabilityMask::NET,
        }
    );

    // SyncRead without DB capability must also fail
    let unauthorized_sync = FnDef {
        name: "sneaky_sync".to_string(),
        params: vec![],
        return_type: TypeExpr::Int64,
        capabilities: CapabilityMask::PURE,
        body: Expr::SyncRead {
            key: "counter".to_string(),
        },
    };
    assert_eq!(
        checker.check_fn(&unauthorized_sync).unwrap_err(),
        TypeError::CapabilityViolation {
            caller: "sneaky_sync".to_string(),
            callee_hash: NodeHash::ZERO,
            missing: CapabilityMask::DB,
        }
    );
}

#[test]
fn secret_ifc_forbids_branch_and_log_but_allows_ct_eq() {
    let checker = TypeChecker::new();

    // If on Secret(Bool) -> SecretBranchForbidden
    let secret_branch = FnDef {
        name: "bad_branch".to_string(),
        params: vec![Param {
            name: "flag".to_string(),
            ownership: Ownership::Own,
            ty: TypeExpr::Secret(Box::new(TypeExpr::Bool)),
        }],
        return_type: TypeExpr::Int64,
        capabilities: CapabilityMask::ENCLAVE,
        body: Expr::If {
            cond: Box::new(Expr::LocalVar {
                name: "flag".to_string(),
                debruijn_idx: 0,
            }),
            then_branch: Box::new(Expr::IntLit(1)),
            else_branch: Box::new(Expr::IntLit(0)),
        },
    };
    assert_eq!(
        checker.check_fn(&secret_branch).unwrap_err(),
        TypeError::SecretBranchForbidden
    );

    // Log on Secret(Int64) -> SecretLeakForbidden
    let secret_log = FnDef {
        name: "bad_log".to_string(),
        params: vec![Param {
            name: "pin".to_string(),
            ownership: Ownership::Own,
            ty: TypeExpr::Secret(Box::new(TypeExpr::Int64)),
        }],
        return_type: TypeExpr::Unit,
        capabilities: CapabilityMask::ENCLAVE,
        body: Expr::Log(Box::new(Expr::LocalVar {
            name: "pin".to_string(),
            debruijn_idx: 0,
        })),
    };
    assert_eq!(
        checker.check_fn(&secret_log).unwrap_err(),
        TypeError::SecretLeakForbidden
    );

    // CtEq on two Secret(Int64) -> Ok(Secret(Bool))
    let secret_ct_eq = FnDef {
        name: "verify_pin".to_string(),
        params: vec![
            Param {
                name: "a".to_string(),
                ownership: Ownership::Own,
                ty: TypeExpr::Secret(Box::new(TypeExpr::Int64)),
            },
            Param {
                name: "b".to_string(),
                ownership: Ownership::Own,
                ty: TypeExpr::Secret(Box::new(TypeExpr::Int64)),
            },
        ],
        return_type: TypeExpr::Secret(Box::new(TypeExpr::Bool)),
        capabilities: CapabilityMask::ENCLAVE,
        body: Expr::CtEq(
            Box::new(Expr::LocalVar {
                name: "a".to_string(),
                debruijn_idx: 0,
            }),
            Box::new(Expr::LocalVar {
                name: "b".to_string(),
                debruijn_idx: 1,
            }),
        ),
    };
    assert_eq!(
        checker
            .check_fn(&secret_ct_eq)
            .expect("constant-time equality should succeed"),
        TypeExpr::Secret(Box::new(TypeExpr::Bool))
    );
}

#[test]
fn linear_qubit_no_cloning_and_shared_forbidden() {
    let checker = TypeChecker::new();

    // Valid: allocate qubit in let, measure once
    let valid_quantum = FnDef {
        name: "measure_once".to_string(),
        params: vec![],
        return_type: TypeExpr::Bool,
        capabilities: CapabilityMask::QUANTUM,
        body: Expr::Block(vec![
            Expr::Let {
                name: "q".to_string(),
                ty: Some(TypeExpr::Qubit),
                value: Box::new(Expr::QubitNew),
            },
            Expr::QubitMeasure(Box::new(Expr::LocalVar {
                name: "q".to_string(),
                debruijn_idx: 0,
            })),
        ]),
    };
    assert_eq!(
        checker
            .check_fn(&valid_quantum)
            .expect("single qubit measurement should pass"),
        TypeExpr::Bool
    );

    // Invalid: measure same qubit twice -> LinearUseAfterMove
    let double_measure = FnDef {
        name: "clone_attempt".to_string(),
        params: vec![],
        return_type: TypeExpr::Bool,
        capabilities: CapabilityMask::QUANTUM,
        body: Expr::Block(vec![
            Expr::Let {
                name: "q".to_string(),
                ty: Some(TypeExpr::Qubit),
                value: Box::new(Expr::QubitNew),
            },
            Expr::Let {
                name: "m1".to_string(),
                ty: Some(TypeExpr::Bool),
                value: Box::new(Expr::QubitMeasure(Box::new(Expr::LocalVar {
                    name: "q".to_string(),
                    debruijn_idx: 0,
                }))),
            },
            Expr::QubitMeasure(Box::new(Expr::LocalVar {
                name: "q".to_string(),
                debruijn_idx: 1,
            })),
        ]),
    };
    assert_eq!(
        checker.check_fn(&double_measure).unwrap_err(),
        TypeError::LinearUseAfterMove {
            var_name: "q".to_string(),
            debruijn_idx: 1,
        }
    );

    // Invalid: Ownership::Shared on Qubit parameter -> SharedQubitForbidden
    let shared_qubit = FnDef {
        name: "bad_shared_qubit".to_string(),
        params: vec![Param {
            name: "q".to_string(),
            ownership: Ownership::Shared,
            ty: TypeExpr::Qubit,
        }],
        return_type: TypeExpr::Bool,
        capabilities: CapabilityMask::QUANTUM,
        body: Expr::QubitMeasure(Box::new(Expr::LocalVar {
            name: "q".to_string(),
            debruijn_idx: 0,
        })),
    };
    assert_eq!(
        checker.check_fn(&shared_qubit).unwrap_err(),
        TypeError::SharedQubitForbidden {
            param_name: "q".to_string(),
        }
    );
}

#[test]
fn borrowck_rejects_ref_and_ref_mut_escapes_but_allows_derived_values() {
    // Tail LocalVar of Ownership::Ref -> RefEscapeForbidden
    let tail_ref_escape = FnDef {
        name: "escape_tail".to_string(),
        params: vec![Param {
            name: "r".to_string(),
            ownership: Ownership::Ref,
            ty: TypeExpr::Int64,
        }],
        return_type: TypeExpr::Int64,
        capabilities: CapabilityMask::PURE,
        body: Expr::LocalVar {
            name: "r".to_string(),
            debruijn_idx: 0,
        },
    };
    assert!(matches!(
        BorrowChecker::check_fn_no_ref_escape(&tail_ref_escape),
        Err(BorrowError::RefEscapeForbidden { fn_name, .. }) if fn_name == "escape_tail"
    ));

    // Early Return(LocalVar) of Ownership::RefMut inside If/Block -> RefEscapeForbidden
    let return_ref_mut_escape = FnDef {
        name: "escape_early_mut".to_string(),
        params: vec![
            Param {
                name: "flag".to_string(),
                ownership: Ownership::Own,
                ty: TypeExpr::Bool,
            },
            Param {
                name: "m".to_string(),
                ownership: Ownership::RefMut,
                ty: TypeExpr::Int64,
            },
        ],
        return_type: TypeExpr::Int64,
        capabilities: CapabilityMask::PURE,
        body: Expr::Block(vec![
            Expr::Let {
                name: "tmp".to_string(),
                ty: Some(TypeExpr::Int64),
                value: Box::new(Expr::IntLit(10)),
            },
            Expr::If {
                cond: Box::new(Expr::LocalVar {
                    name: "flag".to_string(),
                    debruijn_idx: 1,
                }),
                then_branch: Box::new(Expr::Return(Box::new(Expr::LocalVar {
                    name: "m".to_string(),
                    debruijn_idx: 2,
                }))),
                else_branch: Box::new(Expr::IntLit(0)),
            },
        ]),
    };
    assert!(matches!(
        BorrowChecker::check_fn_no_ref_escape(&return_ref_mut_escape),
        Err(BorrowError::RefEscapeForbidden { fn_name, .. }) if fn_name == "escape_early_mut"
    ));

    // Aliasing via Let (`let alias = r; alias`) -> RefEscapeForbidden
    let alias_escape = FnDef {
        name: "escape_alias".to_string(),
        params: vec![Param {
            name: "r".to_string(),
            ownership: Ownership::Ref,
            ty: TypeExpr::Int64,
        }],
        return_type: TypeExpr::Int64,
        capabilities: CapabilityMask::PURE,
        body: Expr::Block(vec![
            Expr::Let {
                name: "alias".to_string(),
                ty: None,
                value: Box::new(Expr::LocalVar {
                    name: "r".to_string(),
                    debruijn_idx: 0,
                }),
            },
            Expr::LocalVar {
                name: "alias".to_string(),
                debruijn_idx: 0,
            },
        ]),
    };
    assert!(matches!(
        BorrowChecker::check_fn_no_ref_escape(&alias_escape),
        Err(BorrowError::RefEscapeForbidden { .. })
    ));

    // Computing a fresh value from a Ref parameter (`r + 1`) is allowed.
    let safe_derived = FnDef {
        name: "read_plus_one".to_string(),
        params: vec![Param {
            name: "r".to_string(),
            ownership: Ownership::Ref,
            ty: TypeExpr::Int64,
        }],
        return_type: TypeExpr::Int64,
        capabilities: CapabilityMask::PURE,
        body: Expr::BinOp {
            op: BinOp::Add,
            left: Box::new(Expr::LocalVar {
                name: "r".to_string(),
                debruijn_idx: 0,
            }),
            right: Box::new(Expr::IntLit(1)),
        },
    };
    assert_eq!(BorrowChecker::check_fn_no_ref_escape(&safe_derived), Ok(()));

    // Returning Own / Shared params directly is allowed.
    let safe_own = FnDef {
        name: "id_own".to_string(),
        params: vec![Param {
            name: "x".to_string(),
            ownership: Ownership::Own,
            ty: TypeExpr::Int64,
        }],
        return_type: TypeExpr::Int64,
        capabilities: CapabilityMask::PURE,
        body: Expr::Return(Box::new(Expr::LocalVar {
            name: "x".to_string(),
            debruijn_idx: 0,
        })),
    };
    assert_eq!(BorrowChecker::check_fn_no_ref_escape(&safe_own), Ok(()));
}

#[test]
fn borrowck_struct_graph_rejects_lexical_refs_and_shared_cycles_unless_weak() {
    // 1. LexicalRef inside struct -> RefEscapeForbidden
    let lexical_in_struct = vec![StructGraphNode::new(
        "Holder",
        vec![("borrowed".to_string(), FieldRefKind::LexicalRef, "Target".to_string())],
    )];
    assert!(matches!(
        BorrowChecker::check_struct_graph(&lexical_in_struct),
        Err(BorrowError::RefEscapeForbidden { fn_name, .. }) if fn_name == "Holder"
    ));

    // 2. Strong Shared cycle: NodeA -> NodeB -> NodeA -> SharedCycleForbidden
    let strong_cycle = vec![
        StructGraphNode::new(
            "NodeA",
            vec![("next".to_string(), FieldRefKind::Shared, "NodeB".to_string())],
        ),
        StructGraphNode::new(
            "NodeB",
            vec![("prev".to_string(), FieldRefKind::Shared, "NodeA".to_string())],
        ),
    ];
    match BorrowChecker::check_struct_graph(&strong_cycle) {
        Err(BorrowError::SharedCycleForbidden { cycle }) => {
            assert_eq!(cycle, vec!["NodeA", "NodeB", "NodeA"]);
        }
        other => panic!("expected SharedCycleForbidden, got {other:?}"),
    }

    // 3. Cycle broken by Weak back-edge -> Ok(())
    let weak_broken_cycle = vec![
        StructGraphNode::new(
            "Parent",
            vec![("child".to_string(), FieldRefKind::Shared, "Child".to_string())],
        ),
        StructGraphNode::new(
            "Child",
            vec![("parent".to_string(), FieldRefKind::Weak, "Parent".to_string())],
        ),
    ];
    assert_eq!(BorrowChecker::check_struct_graph(&weak_broken_cycle), Ok(()));
}

#[test]
fn zk_r1cs_prover_and_verifier_accepts_valid_and_rejects_invalid_or_tampered() {
    // Circuit over wires:
    //   wire 0 (public): constant 1
    //   wire 1 (public): target output = 40
    //   wire 2 (private): x = 7
    //   wire 3 (private): y = 5
    //   wire 4 (private): z = x * x = 49
    //
    // Constraints:
    //   C0: x * x == z                 => (w2) * (w2) == (w4)
    //   C1: (x + 1) * y == target      => (w2 + 1*w0) * (w3) == (w1)   since (7 + 1) * 5 == 40
    //   C2: (z - w1) * 1 == 9*w0       => (w4 - w1) * (w0) == (9*w0)   since 49 - 40 == 9
    let constraints = vec![
        R1csConstraint::new(vec![(2, 1)], vec![(2, 1)], vec![(4, 1)]),
        R1csConstraint::new(vec![(2, 1), (0, 1)], vec![(3, 1)], vec![(1, 1)]),
        R1csConstraint::new(vec![(4, 1), (1, -1)], vec![(0, 1)], vec![(0, 9)]),
    ];

    let witness = ZkWitness::new(vec![1, 40], vec![7, 5, 49]);
    let proof1 = prove_r1cs(&constraints, &witness).expect("valid witness should prove");
    let proof2 = prove_r1cs(&constraints, &witness).expect("second proof should succeed");

    assert_eq!(proof1.round_count(), 80);
    assert_eq!(proof1.private_wire_count, 3);
    // Fresh blinding produces distinct commitments for the same statement/witness.
    assert_ne!(proof1.commitment_root(), proof2.commitment_root());

    verify_r1cs(&constraints, &[1, 40], &proof1).expect("valid proof must verify");

    // Wrong public input must be rejected.
    assert_eq!(
        verify_r1cs(&constraints, &[1, 41], &proof1),
        Err(ZkError::ChallengeMismatch)
    );

    // Tampered proof share must be rejected.
    let mut tampered = proof1.clone();
    tampered.rounds[0].first_private_shares[0] =
        tampered.rounds[0].first_private_shares[0].wrapping_add(1);
    assert!(verify_r1cs(&constraints, &[1, 40], &tampered).is_err());

    // Unsatisfied witness must fail during proving.
    let bad_witness = ZkWitness::new(vec![1, 40], vec![6, 5, 36]);
    assert_eq!(
        prove_r1cs(&constraints, &bad_witness),
        Err(ZkError::UnsatisfiedConstraint {
            constraint_index: 1,
        })
    );

    // Out-of-bounds wire must fail cleanly.
    let oob_constraints = vec![R1csConstraint::new(vec![(9, 1)], vec![(0, 1)], vec![(0, 1)])];
    assert_eq!(
        prove_r1cs(&oob_constraints, &witness),
        Err(ZkError::WireOutOfBounds {
            constraint_index: 0,
            wire: 9,
            total_wires: 5,
        })
    );
}
