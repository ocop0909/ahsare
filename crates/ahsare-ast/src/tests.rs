use super::*;
use std::collections::HashSet;

fn sample_fn(
    fn_name: &str,
    param_a_name: &str,
    param_b_name: &str,
    let_name: &str,
    var_a_name: &str,
    var_b_name: &str,
    op: BinOp,
    debruijn_a: u32,
    caps: CapabilityMask,
    ret_ty: TypeExpr,
) -> FnDef {
    FnDef {
        name: fn_name.to_string(),
        params: vec![
            Param {
                name: param_a_name.to_string(),
                ownership: Ownership::Own,
                ty: TypeExpr::Qty(Box::new(TypeExpr::Float64), DimVec::METER),
            },
            Param {
                name: param_b_name.to_string(),
                ownership: Ownership::Ref,
                ty: TypeExpr::Qty(Box::new(TypeExpr::Float64), DimVec::SECOND),
            },
        ],
        return_type: ret_ty,
        capabilities: caps,
        body: Expr::Block(vec![
            Expr::Let {
                name: let_name.to_string(),
                ty: Some(TypeExpr::Float64),
                value: Box::new(Expr::BinOp {
                    op,
                    left: Box::new(Expr::LocalVar {
                        name: var_a_name.to_string(),
                        debruijn_idx: debruijn_a,
                    }),
                    right: Box::new(Expr::LocalVar {
                        name: var_b_name.to_string(),
                        debruijn_idx: 1,
                    }),
                }),
            },
            Expr::Return(Box::new(Expr::LocalVar {
                name: let_name.to_string(),
                debruijn_idx: 0,
            })),
        ]),
    }
}

#[test]
fn node_hash_blake3_and_hex_display() {
    let empty_hash = NodeHash::from_blake3(b"");
    assert_eq!(
        empty_hash.to_hex(),
        "af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262"
    );
    assert_eq!(format!("{empty_hash}"), empty_hash.to_hex());
    assert_eq!(empty_hash.to_hex().len(), 64);
    assert!(empty_hash
        .to_hex()
        .chars()
        .all(|c| matches!(c, '0'..='9' | 'a'..='f')));

    let a = NodeHash::from_blake3(b"ahsare");
    let b = NodeHash::from_blake3(b"ahsare");
    let c = NodeHash::from_blake3(b"other");
    assert_eq!(a, b);
    assert_ne!(a, c);
    assert_eq!(a.as_bytes(), blake3::hash(b"ahsare").as_bytes());
}

#[test]
fn capability_mask_operations_and_names() {
    assert_eq!(CapabilityMask::PURE.0, 0);
    assert!(CapabilityMask::PURE.is_pure());
    assert!(CapabilityMask::PURE.names().is_empty());
    assert_eq!(CapabilityMask::default(), CapabilityMask::PURE);

    let all = [
        CapabilityMask::NET,
        CapabilityMask::FS,
        CapabilityMask::CLOCK,
        CapabilityMask::DB,
        CapabilityMask::ENCLAVE,
        CapabilityMask::ACCEL,
        CapabilityMask::QUANTUM,
        CapabilityMask::MESH,
    ];
    let distinct: HashSet<CapabilityMask> = all.iter().copied().collect();
    assert_eq!(distinct.len(), 8);

    let mask = CapabilityMask::NET.union(CapabilityMask::DB) | CapabilityMask::QUANTUM;
    assert!(mask.contains(CapabilityMask::NET));
    assert!(mask.contains(CapabilityMask::DB));
    assert!(mask.contains(CapabilityMask::QUANTUM));
    assert!(mask.contains(CapabilityMask::PURE));
    assert!(!mask.contains(CapabilityMask::FS));
    assert_eq!(mask.names(), vec!["NET", "DB", "QUANTUM"]);

    let allowed = CapabilityMask::NET | CapabilityMask::FS;
    let missing = mask.missing_from(allowed);
    assert_eq!(missing, CapabilityMask::DB | CapabilityMask::QUANTUM);
    assert_eq!(missing.names(), vec!["DB", "QUANTUM"]);
    assert_eq!(allowed.missing_from(mask), CapabilityMask::FS);
    assert_eq!(
        (CapabilityMask::NET | CapabilityMask::FS).missing_from(CapabilityMask::NET | CapabilityMask::FS | CapabilityMask::DB),
        CapabilityMask::PURE
    );

    assert_eq!(mask & allowed, CapabilityMask::NET);
    assert_eq!((!CapabilityMask::PURE).contains(CapabilityMask::MESH), true);
}

#[test]
fn dim_vec_arithmetic() {
    assert!(DimVec::SCALAR.is_scalar());
    assert!(!DimVec::METER.is_scalar());

    assert_eq!(DimVec::METER.div_dims(DimVec::SECOND), DimVec::VELOCITY);
    assert_eq!(
        DimVec::VELOCITY.div_dims(DimVec::SECOND),
        DimVec::ACCELERATION
    );
    assert_eq!(
        DimVec::ACCELERATION
            .mul_dims(DimVec::SECOND)
            .mul_dims(DimVec::SECOND),
        DimVec::METER
    );
    assert_eq!(DimVec::METER.div_dims(DimVec::METER), DimVec::SCALAR);

    let force = DimVec::KILOGRAM.mul_dims(DimVec::ACCELERATION);
    assert_eq!(force, DimVec([1, 1, -2, 0, 0, 0, 0]));
    let energy = force.mul_dims(DimVec::METER);
    assert_eq!(energy, DimVec([2, 1, -2, 0, 0, 0, 0]));

    let bw = DimVec::BYTE.div_dims(DimVec::SECOND);
    assert_eq!(bw, DimVec([0, 0, -1, 0, 0, 0, 1]));

    let unit_price = DimVec::USD.div_dims(DimVec::KILOGRAM);
    assert_eq!(unit_price, DimVec([0, -1, 0, 0, 0, 1, 0]));

    let power = DimVec::AMPERE.mul_dims(DimVec::KELVIN);
    assert_eq!(power, DimVec([0, 0, 0, 1, 1, 0, 0]));
}

#[test]
fn semantic_hash_is_alpha_equivalent_across_renames() {
    let f1 = sample_fn(
        "compute_velocity",
        "distance",
        "elapsed",
        "speed",
        "distance",
        "elapsed",
        BinOp::Div,
        0,
        CapabilityMask::PURE,
        TypeExpr::Qty(Box::new(TypeExpr::Float64), DimVec::VELOCITY),
    );

    let f2 = sample_fn(
        "completely_different_fn_name",
        "x0",
        "x1",
        "tmp_result",
        "renamed_x0",
        "renamed_x1",
        BinOp::Div,
        0,
        CapabilityMask::PURE,
        TypeExpr::Qty(Box::new(TypeExpr::Float64), DimVec::VELOCITY),
    );

    assert_ne!(f1, f2);
    assert_eq!(f1.semantic_hash(), f2.semantic_hash());
}

#[test]
fn semantic_hash_distinguishes_semantic_changes() {
    let base = sample_fn(
        "f",
        "a",
        "b",
        "r",
        "a",
        "b",
        BinOp::Div,
        0,
        CapabilityMask::PURE,
        TypeExpr::Qty(Box::new(TypeExpr::Float64), DimVec::VELOCITY),
    );
    let base_hash = base.semantic_hash();

    // Changing operator changes hash.
    let diff_op = sample_fn(
        "f",
        "a",
        "b",
        "r",
        "a",
        "b",
        BinOp::Mul,
        0,
        CapabilityMask::PURE,
        TypeExpr::Qty(Box::new(TypeExpr::Float64), DimVec::VELOCITY),
    );
    assert_ne!(base_hash, diff_op.semantic_hash());

    // Changing capability mask changes hash.
    let diff_cap = sample_fn(
        "f",
        "a",
        "b",
        "r",
        "a",
        "b",
        BinOp::Div,
        0,
        CapabilityMask::NET,
        TypeExpr::Qty(Box::new(TypeExpr::Float64), DimVec::VELOCITY),
    );
    assert_ne!(base_hash, diff_cap.semantic_hash());

    // Changing return type changes hash.
    let diff_ret = sample_fn(
        "f",
        "a",
        "b",
        "r",
        "a",
        "b",
        BinOp::Div,
        0,
        CapabilityMask::PURE,
        TypeExpr::Qty(Box::new(TypeExpr::Float64), DimVec::ACCELERATION),
    );
    assert_ne!(base_hash, diff_ret.semantic_hash());

    // Changing De Bruijn index changes hash.
    let diff_idx = sample_fn(
        "f",
        "a",
        "b",
        "r",
        "a",
        "b",
        BinOp::Div,
        2,
        CapabilityMask::PURE,
        TypeExpr::Qty(Box::new(TypeExpr::Float64), DimVec::VELOCITY),
    );
    assert_ne!(base_hash, diff_idx.semantic_hash());

    // Changing parameter ownership changes hash.
    let mut diff_own = base.clone();
    diff_own.params[0].ownership = Ownership::Shared;
    assert_ne!(base_hash, diff_own.semantic_hash());

    // Changing Result error tag changes hash.
    let mut err1 = base.clone();
    err1.return_type = TypeExpr::Result(Box::new(TypeExpr::Int64), "ErrA".to_string());
    let mut err2 = base.clone();
    err2.return_type = TypeExpr::Result(Box::new(TypeExpr::Int64), "ErrB".to_string());
    assert_ne!(err1.semantic_hash(), err2.semantic_hash());
}

#[test]
fn semantic_hash_covers_all_expr_variants_without_structural_collisions() {
    let target = NodeHash::from_blake3(b"callee");
    let fn_a = FnDef {
        name: "alpha".to_string(),
        params: vec![Param {
            name: "s".to_string(),
            ownership: Ownership::RefMut,
            ty: TypeExpr::Secret(Box::new(TypeExpr::Int64)),
        }],
        return_type: TypeExpr::Bool,
        capabilities: CapabilityMask::QUANTUM | CapabilityMask::MESH,
        body: Expr::Block(vec![
            Expr::Let {
                name: "q".to_string(),
                ty: Some(TypeExpr::Qubit),
                value: Box::new(Expr::QubitNew),
            },
            Expr::If {
                cond: Box::new(Expr::QubitMeasure(Box::new(Expr::LocalVar {
                    name: "q".to_string(),
                    debruijn_idx: 0,
                }))),
                then_branch: Box::new(Expr::SyncWrite {
                    key: "state/k".to_string(),
                    value: Box::new(Expr::SecretWrap(Box::new(Expr::IntLit(42)))),
                }),
                else_branch: Box::new(Expr::Log(Box::new(Expr::SyncRead {
                    key: "state/k".to_string(),
                }))),
            },
            Expr::Call {
                target_hash: target,
                args: vec![Expr::float(3.5), Expr::BoolLit(true)],
            },
            Expr::CtEq(
                Box::new(Expr::LocalVar {
                    name: "s".to_string(),
                    debruijn_idx: 1,
                }),
                Box::new(Expr::SecretWrap(Box::new(Expr::IntLit(7)))),
            ),
        ]),
    };

    let mut fn_b = fn_a.clone();
    fn_b.name = "beta".to_string();
    fn_b.params[0].name = "secret_input".to_string();
    if let Expr::Block(ref mut items) = fn_b.body {
        if let Expr::Let { ref mut name, .. } = items[0] {
            *name = "qubit_handle".to_string();
        }
    }
    assert_eq!(fn_a.semantic_hash(), fn_b.semantic_hash());

    // Verify Let type annotation None vs Some changes hash.
    let mut fn_c = fn_a.clone();
    if let Expr::Block(ref mut items) = fn_c.body {
        if let Expr::Let { ref mut ty, .. } = items[0] {
            *ty = None;
        }
    }
    assert_ne!(fn_a.semantic_hash(), fn_c.semantic_hash());

    // Verify SyncRead key difference changes hash.
    let read_a = FnDef {
        name: "r".into(),
        params: vec![],
        return_type: TypeExpr::Unit,
        capabilities: CapabilityMask::MESH,
        body: Expr::Block(vec![Expr::SyncRead { key: "ab".into() }]),
    };
    let read_b = FnDef {
        name: "r".into(),
        params: vec![],
        return_type: TypeExpr::Unit,
        capabilities: CapabilityMask::MESH,
        body: Expr::Block(vec![Expr::SyncRead { key: "a".into() }]),
    };
    assert_ne!(read_a.semantic_hash(), read_b.semantic_hash());
}

#[test]
fn ahsr_roundtrip_and_tamper_detection() {
    let target = NodeHash::from_blake3(b"helper");
    let module = AstModule {
        name: "physics_and_crypto".to_string(),
        functions: vec![
            sample_fn(
                "velocity",
                "d",
                "t",
                "v",
                "d",
                "t",
                BinOp::Div,
                0,
                CapabilityMask::PURE,
                TypeExpr::Qty(Box::new(TypeExpr::Float64), DimVec::VELOCITY),
            ),
            FnDef {
                name: "audit".to_string(),
                params: vec![Param {
                    name: "token".to_string(),
                    ownership: Ownership::Shared,
                    ty: TypeExpr::Secret(Box::new(TypeExpr::Int64)),
                }],
                return_type: TypeExpr::Result(Box::new(TypeExpr::Bool), "AuthErr".to_string()),
                capabilities: CapabilityMask::ENCLAVE | CapabilityMask::DB,
                body: Expr::Block(vec![
                    Expr::Let {
                        name: "measured".to_string(),
                        ty: None,
                        value: Box::new(Expr::QubitMeasure(Box::new(Expr::QubitNew))),
                    },
                    Expr::If {
                        cond: Box::new(Expr::LocalVar {
                            name: "measured".to_string(),
                            debruijn_idx: 0,
                        }),
                        then_branch: Box::new(Expr::Call {
                            target_hash: target,
                            args: vec![Expr::float(1.25), Expr::IntLit(-9), Expr::BoolLit(false)],
                        }),
                        else_branch: Box::new(Expr::CtEq(
                            Box::new(Expr::LocalVar {
                                name: "token".to_string(),
                                debruijn_idx: 1,
                            }),
                            Box::new(Expr::SecretWrap(Box::new(Expr::IntLit(0)))),
                        )),
                    },
                    Expr::SyncWrite {
                        key: "audit/last".to_string(),
                        value: Box::new(Expr::Log(Box::new(Expr::SyncRead {
                            key: "audit/prev".to_string(),
                        }))),
                    },
                    Expr::Return(Box::new(Expr::BoolLit(true))),
                ]),
            },
        ],
    };

    let encoded = module.encode_ahsr().expect("encode_ahsr should succeed");
    assert_eq!(&encoded[..6], AHSR_MAGIC);

    let decoded = AstModule::decode_ahsr(&encoded).expect("decode_ahsr should succeed");
    assert_eq!(decoded, module);

    // Tamper with payload byte -> ChecksumMismatch.
    let mut tampered_payload = encoded.clone();
    let last = tampered_payload.len() - 1;
    tampered_payload[last] ^= 0x01;
    assert_eq!(
        AstModule::decode_ahsr(&tampered_payload),
        Err(AstError::ChecksumMismatch)
    );

    // Tamper with checksum byte -> ChecksumMismatch.
    let mut tampered_checksum = encoded.clone();
    tampered_checksum[10] ^= 0x80;
    assert_eq!(
        AstModule::decode_ahsr(&tampered_checksum),
        Err(AstError::ChecksumMismatch)
    );

    // Tamper with magic header -> InvalidMagic.
    let mut bad_magic = encoded.clone();
    bad_magic[0] = b'X';
    assert_eq!(
        AstModule::decode_ahsr(&bad_magic),
        Err(AstError::InvalidMagic)
    );

    // Short invalid magic -> InvalidMagic.
    assert_eq!(AstModule::decode_ahsr(b"BAD"), Err(AstError::InvalidMagic));

    // Truncated files -> TruncatedFile.
    assert_eq!(AstModule::decode_ahsr(b""), Err(AstError::TruncatedFile));
    assert_eq!(
        AstModule::decode_ahsr(b"AHSR"),
        Err(AstError::TruncatedFile)
    );
    assert_eq!(
        AstModule::decode_ahsr(&encoded[..20]),
        Err(AstError::TruncatedFile)
    );

    // Truncated payload with valid checksum -> ChecksumMismatch (when un-recomputed)
    // and Serialization error when checksum is updated for invalid bincode payload.
    let corrupt_payload = b"\xff\xff\xff\xff";
    let corrupt_hash = blake3::hash(corrupt_payload);
    let mut corrupt_file = Vec::new();
    corrupt_file.extend_from_slice(AHSR_MAGIC);
    corrupt_file.extend_from_slice(corrupt_hash.as_bytes());
    corrupt_file.extend_from_slice(corrupt_payload);
    assert!(matches!(
        AstModule::decode_ahsr(&corrupt_file),
        Err(AstError::Serialization(_))
    ));
}
