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
