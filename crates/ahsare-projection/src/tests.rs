use super::*;
use ahsare_ast::{BinOp, CapabilityMask, DimVec, Expr, FnDef, NodeHash, Ownership, Param, TypeExpr};

fn sample_physics_fn(
    fn_name: &str,
    dist_name: &str,
    time_name: &str,
    speed_name: &str,
    caps: CapabilityMask,
    op: BinOp,
) -> FnDef {
    FnDef {
        name: fn_name.to_string(),
        params: vec![
            Param {
                name: dist_name.to_string(),
                ownership: Ownership::Own,
                ty: TypeExpr::Qty(Box::new(TypeExpr::Float64), DimVec::METER),
            },
            Param {
                name: time_name.to_string(),
                ownership: Ownership::Ref,
                ty: TypeExpr::Qty(Box::new(TypeExpr::Float64), DimVec::SECOND),
            },
        ],
        return_type: TypeExpr::Secret(Box::new(TypeExpr::Qty(
            Box::new(TypeExpr::Float64),
            DimVec::VELOCITY,
        ))),
        capabilities: caps,
        body: Expr::Block(vec![
            Expr::Let {
                name: speed_name.to_string(),
                ty: Some(TypeExpr::Qty(Box::new(TypeExpr::Float64), DimVec::VELOCITY)),
                value: Box::new(Expr::BinOp {
                    op,
                    left: Box::new(Expr::LocalVar {
                        name: dist_name.to_string(),
                        debruijn_idx: 0,
                    }),
                    right: Box::new(Expr::LocalVar {
                        name: time_name.to_string(),
                        debruijn_idx: 1,
                    }),
                }),
            },
            Expr::If {
                cond: Box::new(Expr::BinOp {
                    op: BinOp::Gt,
                    left: Box::new(Expr::LocalVar {
                        name: speed_name.to_string(),
                        debruijn_idx: 0,
                    }),
                    right: Box::new(Expr::float(0.0)),
                }),
                then_branch: Box::new(Expr::Return(Box::new(Expr::SecretWrap(Box::new(
                    Expr::LocalVar {
                        name: speed_name.to_string(),
                        debruijn_idx: 0,
                    },
                ))))),
                else_branch: Box::new(Expr::Return(Box::new(Expr::SecretWrap(Box::new(
                    Expr::float(0.0),
                ))))),
            },
        ]),
    }
}

#[test]
fn project_clean_code_english_and_turkish_differ_and_include_keywords() {
    let func = sample_physics_fn(
        "compute_speed",
        "distance",
        "elapsed",
        "speed",
        CapabilityMask::NET | CapabilityMask::CLOCK,
        BinOp::Div,
    );

    let en = project_clean_code(&func, Lang::En);
    let tr = project_clean_code(&func, Lang::Tr);

    assert_ne!(en, tr);

    for kw in [
        "fn compute_speed",
        "uses NET | CLOCK",
        "qty<f64, m>",
        "secret<qty<f64, m*s^-1>>",
        "let speed:",
        "if speed > 0.0",
        "else",
        "return secret(speed);",
    ] {
        assert!(en.contains(kw), "EN projection missing `{kw}`:\n{en}");
    }

    for kw in [
        "işlev compute_speed",
        "yetki NET | CLOCK",
        "birim<f64, m>",
        "gizli<birim<f64, m*s^-1>>",
        "tanım speed:",
        "eğer speed > 0.0",
        "değilse",
        "döndür gizli(speed);",
    ] {
        assert!(tr.contains(kw), "TR projection missing `{kw}`:\n{tr}");
    }
}

#[test]
fn project_clean_code_covers_additional_expr_and_type_variants() {
    let target = NodeHash::from_blake3(b"verify");
    let func = FnDef {
        name: "quantum_audit".to_string(),
        params: vec![Param {
            name: "key".to_string(),
            ownership: Ownership::Shared,
            ty: TypeExpr::Secret(Box::new(TypeExpr::Int64)),
        }],
        return_type: TypeExpr::Result(Box::new(TypeExpr::Bool), "AuditErr".to_string()),
        capabilities: CapabilityMask::QUANTUM | CapabilityMask::MESH,
        body: Expr::Block(vec![
            Expr::Let {
                name: "q".to_string(),
                ty: Some(TypeExpr::Qubit),
                value: Box::new(Expr::QubitNew),
            },
            Expr::Log(Box::new(Expr::SyncRead {
                key: "audit/last".to_string(),
            })),
            Expr::SyncWrite {
                key: "audit/next".to_string(),
                value: Box::new(Expr::Call {
                    target_hash: target,
                    args: vec![Expr::BoolLit(true), Expr::IntLit(7)],
                }),
            },
            Expr::Return(Box::new(Expr::CtEq(
                Box::new(Expr::LocalVar {
                    name: "key".to_string(),
                    debruijn_idx: 1,
                }),
                Box::new(Expr::QubitMeasure(Box::new(Expr::LocalVar {
                    name: "q".to_string(),
                    debruijn_idx: 0,
                }))),
            ))),
        ]),
    };

    let en = project_clean_code(&func, Lang::En);
    let tr = project_clean_code(&func, Lang::Tr);
    assert!(en.contains("shared key: secret<i64>"));
    assert!(en.contains("Result<bool, AuditErr>"));
    assert!(en.contains("qubit_new()"));
    assert!(en.contains("qubit_measure(q)"));
    assert!(tr.contains("paylaşımlı key: gizli<i64>"));
    assert!(tr.contains("Sonuç<bool, AuditErr>"));
    assert!(tr.contains("kübit_yeni()"));
    assert!(tr.contains("kübit_ölç(q)"));
}

#[test]
fn project_mermaid_graph_emits_valid_flowchart_td() {
    let func = sample_physics_fn(
        "velocity",
        "d",
        "t",
        "v",
        CapabilityMask::PURE,
        BinOp::Div,
    );

    let graph = project_mermaid_graph(&func);
    assert!(graph.starts_with("flowchart TD\n"));
    assert!(graph.contains("fn velocity("));
    assert!(graph.contains("-->|body|"));
    assert!(graph.contains("-->|cond|"));
    assert!(graph.contains("-->|then|"));
    assert!(graph.contains("-->|else|"));
    assert!(graph.contains("BinOp: /"));
    assert!(graph.contains("Return"));
}

#[test]
fn semantic_diff_detects_identical_rename_only_and_modified() {
    let base = sample_physics_fn(
        "compute_velocity",
        "distance",
        "elapsed",
        "speed",
        CapabilityMask::PURE,
        BinOp::Div,
    );

    // Identical clone.
    assert_eq!(semantic_diff(&base, &base), SemanticDiff::Identical);
    assert!(semantic_diff(&base, &base)
        .summary()
        .contains("Identical"));

    // Alpha-equivalent rename across fn, params, let binding, and LocalVar metadata.
    let renamed = sample_physics_fn(
        "hiz_hesapla",
        "mesafe",
        "sure",
        "hiz",
        CapabilityMask::PURE,
        BinOp::Div,
    );
    assert_eq!(semantic_diff(&base, &renamed), SemanticDiff::RenamedOnly);
    assert!(semantic_diff(&base, &renamed)
        .summary()
        .contains("RenamedOnly"));

    // Semantic change: different operator, same capabilities.
    let changed_op = sample_physics_fn(
        "compute_velocity",
        "distance",
        "elapsed",
        "speed",
        CapabilityMask::PURE,
        BinOp::Mul,
    );
    assert_eq!(
        semantic_diff(&base, &changed_op),
        SemanticDiff::Modified {
            old_hash: base.semantic_hash(),
            new_hash: changed_op.semantic_hash(),
            cap_changed: false,
        }
    );

    // Semantic change: capability added.
    let changed_cap = sample_physics_fn(
        "compute_velocity",
        "distance",
        "elapsed",
        "speed",
        CapabilityMask::NET,
        BinOp::Div,
    );
    let cap_diff = semantic_diff(&base, &changed_cap);
    assert_eq!(
        cap_diff,
        SemanticDiff::Modified {
            old_hash: base.semantic_hash(),
            new_hash: changed_cap.semantic_hash(),
            cap_changed: true,
        }
    );
    assert!(cap_diff.summary().contains("cap_changed=true"));
}

#[test]
fn test_project_math_formula() {
    let func = FnDef {
        name: "net_kasa".to_string(),
        params: vec![
            Param {
                name: "ciro".to_string(),
                ownership: Ownership::Own,
                ty: TypeExpr::Qty(Box::new(TypeExpr::Int64), DimVec( [0, 0, 0, 0, 0, 1, 0] )),
            },
            Param {
                name: "indirim".to_string(),
                ownership: Ownership::Own,
                ty: TypeExpr::Int64,
            },
        ],
        return_type: TypeExpr::Int64,
        capabilities: CapabilityMask::PURE,
        body: Expr::Block(vec![
            Expr::Let {
                name: "net".to_string(),
                ty: Some(TypeExpr::Int64),
                value: Box::new(Expr::BinOp {
                    op: BinOp::Sub,
                    left: Box::new(Expr::LocalVar { name: "ciro".to_string(), debruijn_idx: 1 }),
                    right: Box::new(Expr::LocalVar { name: "indirim".to_string(), debruijn_idx: 0 }),
                }),
            },
            Expr::If {
                cond: Box::new(Expr::BinOp {
                    op: BinOp::Lt,
                    left: Box::new(Expr::LocalVar { name: "net".to_string(), debruijn_idx: 0 }),
                    right: Box::new(Expr::IntLit(0)),
                }),
                then_branch: Box::new(Expr::Return(Box::new(Expr::IntLit(0)))),
                else_branch: Box::new(Expr::Return(Box::new(Expr::LocalVar { name: "net".to_string(), debruijn_idx: 0 }))),
            },
        ]),
    };

    let math_str = project_math_formula(&func);
    assert!(math_str.contains("net_kasa(ciro : qty<ℤ, USD>, indirim : ℤ) -> ℤ"));
    assert!(math_str.contains("·") || math_str.contains("-") || math_str.contains("÷"));
    assert!(math_str.contains("{ 0, if net < 0; else, net }"));
}

#[test]
fn test_math_formula_quantum_and_symbols() {
    let func = FnDef {
        name: "quantum_op".to_string(),
        params: vec![
            Param {
                name: "q".to_string(),
                ownership: Ownership::Own,
                ty: TypeExpr::Qubit,
            },
        ],
        return_type: TypeExpr::Bool,
        capabilities: CapabilityMask::QUANTUM,
        body: Expr::Block(vec![
            Expr::Return(Box::new(Expr::QubitMeasure(Box::new(Expr::LocalVar { name: "q".to_string(), debruijn_idx: 0 }))))
        ]),
    };
    let math_str = project_math_formula(&func);
    assert!(math_str.contains("quantum_op(q : |ψ⟩) -> 𝔹"));
    assert!(math_str.contains("measure(q)"));
}
