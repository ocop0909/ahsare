use super::*;
use std::collections::HashSet;

/// Builds a sample function; `names` is `[fn, param a, param b, let, var a, var b]`.
fn sample_fn(
    names: [&str; 6],
    op: BinOp,
    debruijn_a: u32,
    caps: CapabilityMask,
    ret_ty: TypeExpr,
) -> FnDef {
    let [fn_name, param_a_name, param_b_name, let_name, var_a_name, var_b_name] = names;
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
        (CapabilityMask::NET | CapabilityMask::FS)
            .missing_from(CapabilityMask::NET | CapabilityMask::FS | CapabilityMask::DB),
        CapabilityMask::PURE
    );

    assert_eq!(mask & allowed, CapabilityMask::NET);
    assert!((!CapabilityMask::PURE).contains(CapabilityMask::MESH));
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
fn dim_vec_exponent_overflow_is_detected_and_never_panics() {
    let m64 = DimVec([64, 0, 0, 0, 0, 0, 0]);
    // 64 + 64 = 128 does not fit in i8: checked variant reports it, plain variant saturates.
    assert_eq!(m64.checked_mul_dims(m64), None);
    assert_eq!(m64.mul_dims(m64), DimVec([127, 0, 0, 0, 0, 0, 0]));
    let neg = DimVec([-100, 0, 0, 0, 0, 0, 0]);
    assert_eq!(neg.checked_mul_dims(neg), None);
    assert_eq!(neg.mul_dims(neg), DimVec([-128, 0, 0, 0, 0, 0, 0]));
    // Division: -100 - 100 = -200 overflows, 100 - (-100) = 200 overflows.
    let pos = DimVec([100, 0, 0, 0, 0, 0, 0]);
    assert_eq!(neg.checked_div_dims(pos), None);
    assert_eq!(neg.div_dims(pos), DimVec([-128, 0, 0, 0, 0, 0, 0]));
    assert_eq!(pos.checked_div_dims(neg), None);
    assert_eq!(pos.div_dims(neg), DimVec([127, 0, 0, 0, 0, 0, 0]));
    // In-range results are identical for both variants.
    assert_eq!(
        DimVec::METER.checked_mul_dims(DimVec::METER),
        Some(DimVec([2, 0, 0, 0, 0, 0, 0]))
    );
    assert_eq!(
        DimVec::METER.checked_div_dims(DimVec::SECOND),
        Some(DimVec::VELOCITY)
    );
}

#[test]
fn semantic_hash_is_alpha_equivalent_across_renames() {
    let f1 = sample_fn(
        [
            "compute_velocity",
            "distance",
            "elapsed",
            "speed",
            "distance",
            "elapsed",
        ],
        BinOp::Div,
        0,
        CapabilityMask::PURE,
        TypeExpr::Qty(Box::new(TypeExpr::Float64), DimVec::VELOCITY),
    );

    let f2 = sample_fn(
        [
            "completely_different_fn_name",
            "x0",
            "x1",
            "tmp_result",
            "renamed_x0",
            "renamed_x1",
        ],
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
        ["f", "a", "b", "r", "a", "b"],
        BinOp::Div,
        0,
        CapabilityMask::PURE,
        TypeExpr::Qty(Box::new(TypeExpr::Float64), DimVec::VELOCITY),
    );
    let base_hash = base.semantic_hash();

    // Changing operator changes hash.
    let diff_op = sample_fn(
        ["f", "a", "b", "r", "a", "b"],
        BinOp::Mul,
        0,
        CapabilityMask::PURE,
        TypeExpr::Qty(Box::new(TypeExpr::Float64), DimVec::VELOCITY),
    );
    assert_ne!(base_hash, diff_op.semantic_hash());

    // Changing capability mask changes hash.
    let diff_cap = sample_fn(
        ["f", "a", "b", "r", "a", "b"],
        BinOp::Div,
        0,
        CapabilityMask::NET,
        TypeExpr::Qty(Box::new(TypeExpr::Float64), DimVec::VELOCITY),
    );
    assert_ne!(base_hash, diff_cap.semantic_hash());

    // Changing return type changes hash.
    let diff_ret = sample_fn(
        ["f", "a", "b", "r", "a", "b"],
        BinOp::Div,
        0,
        CapabilityMask::PURE,
        TypeExpr::Qty(Box::new(TypeExpr::Float64), DimVec::ACCELERATION),
    );
    assert_ne!(base_hash, diff_ret.semantic_hash());

    // Changing De Bruijn index changes hash.
    let diff_idx = sample_fn(
        ["f", "a", "b", "r", "a", "b"],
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
                ["velocity", "d", "t", "v", "d", "t"],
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

fn crafted_module_bytes(depth: usize) -> Vec<u8> {
    let mut payload = Vec::new();
    payload.extend_from_slice(&0u64.to_le_bytes()); // module name ""
    payload.extend_from_slice(&1u64.to_le_bytes()); // one function
    payload.extend_from_slice(&0u64.to_le_bytes()); // fn name ""
    payload.extend_from_slice(&0u64.to_le_bytes()); // no params
    payload.extend_from_slice(&3u32.to_le_bytes()); // return type Unit
    payload.extend_from_slice(&0u64.to_le_bytes()); // capabilities
    for _ in 0..depth {
        payload.extend_from_slice(&10u32.to_le_bytes()); // Expr::Log(..)
    }
    payload.extend_from_slice(&11u32.to_le_bytes()); // Expr::QubitNew
    let mut out = Vec::new();
    out.extend_from_slice(AHSR_MAGIC);
    out.extend_from_slice(blake3::hash(&payload).as_bytes());
    out.extend_from_slice(&payload);
    out
}

#[test]
fn decode_ahsr_rejects_pathologically_deep_nesting_instead_of_overflowing_the_stack() {
    // A payload with a valid checksum but 1M nested `Log(..)` nodes must be rejected, not abort.
    let err = AstModule::decode_ahsr(&crafted_module_bytes(1_000_000))
        .expect_err("deeply nested payload must be rejected");
    assert!(
        matches!(&err, AstError::Serialization(msg) if msg.contains("nesting")),
        "unexpected error: {err:?}"
    );

    // Reasonable nesting still round-trips, and the depth counter is reset after the failure.
    let decoded = AstModule::decode_ahsr(&crafted_module_bytes(400))
        .expect("moderately nested payload should decode");
    assert_eq!(decoded.functions.len(), 1);
    let _ = decoded.functions[0].semantic_hash();
    let reencoded = decoded.encode_ahsr().expect("re-encode");
    assert_eq!(AstModule::decode_ahsr(&reencoded), Ok(decoded));

    // Deeply nested types are bounded as well.
    let mut payload = Vec::new();
    payload.extend_from_slice(&0u64.to_le_bytes());
    payload.extend_from_slice(&1u64.to_le_bytes());
    payload.extend_from_slice(&0u64.to_le_bytes());
    payload.extend_from_slice(&1u64.to_le_bytes()); // one param
    payload.extend_from_slice(&0u64.to_le_bytes()); // param name ""
    payload.extend_from_slice(&0u32.to_le_bytes()); // Ownership::Own
    for _ in 0..1_000_000 {
        payload.extend_from_slice(&6u32.to_le_bytes()); // TypeExpr::Secret(..)
    }
    payload.extend_from_slice(&0u32.to_le_bytes()); // TypeExpr::Int64
    let mut file = Vec::new();
    file.extend_from_slice(AHSR_MAGIC);
    file.extend_from_slice(blake3::hash(&payload).as_bytes());
    file.extend_from_slice(&payload);
    assert!(matches!(
        AstModule::decode_ahsr(&file),
        Err(AstError::Serialization(_))
    ));
}

fn wrap_payload(payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(AHSR_MAGIC);
    out.extend_from_slice(blake3::hash(payload).as_bytes());
    out.extend_from_slice(payload);
    out
}

/// Module "" with one function whose body is `Block([QubitNew; claimed])` backed by `actual` elements.
fn wide_block_bytes(claimed: u64, actual: usize) -> Vec<u8> {
    let mut payload = Vec::new();
    payload.extend_from_slice(&0u64.to_le_bytes()); // module name
    payload.extend_from_slice(&1u64.to_le_bytes()); // one function
    payload.extend_from_slice(&0u64.to_le_bytes()); // fn name
    payload.extend_from_slice(&0u64.to_le_bytes()); // no params
    payload.extend_from_slice(&3u32.to_le_bytes()); // return type Unit
    payload.extend_from_slice(&0u64.to_le_bytes()); // capabilities
    payload.extend_from_slice(&16u32.to_le_bytes()); // Expr::Block
    payload.extend_from_slice(&claimed.to_le_bytes());
    for _ in 0..actual {
        payload.extend_from_slice(&11u32.to_le_bytes()); // Expr::QubitNew
    }
    wrap_payload(&payload)
}

#[test]
fn decode_budget_rejects_wide_shallow_node_bombs() {
    let limits = DecodeLimits {
        max_nodes: 1_000,
        ..DecodeLimits::DEFAULT
    };
    assert!(AstModule::decode_with_limits(&wide_block_bytes(900, 900), &limits).is_ok());
    assert_eq!(
        AstModule::decode_with_limits(&wide_block_bytes(5_000, 5_000), &limits),
        Err(AstError::LimitExceeded {
            limit: "max_nodes",
            max: 1_000
        })
    );
    // A payload that merely claims an astronomically long sequence is refused up front.
    assert_eq!(
        AstModule::decode_with_limits(&wide_block_bytes(1 << 40, 0), &limits),
        Err(AstError::LimitExceeded {
            limit: "max_nodes",
            max: 1_000
        })
    );
    // The default budget rejects it too, and a raised budget accepts the same bytes.
    let wide = wide_block_bytes(1_500_000, 1_500_000);
    assert!(matches!(
        AstModule::decode_ahsr(&wide),
        Err(AstError::LimitExceeded {
            limit: "max_nodes",
            ..
        })
    ));
    let raised = DecodeLimits {
        max_nodes: 2_000_000,
        ..DecodeLimits::DEFAULT
    };
    assert!(AstModule::decode_with_limits(&wide, &raised).is_ok());
    // The counter is per decode: a later small decode is unaffected.
    assert!(AstModule::decode_with_limits(&wide_block_bytes(10, 10), &limits).is_ok());
}

#[test]
fn decode_budget_rejects_oversized_input_before_hashing() {
    let bytes = wide_block_bytes(100, 100);
    let limits = DecodeLimits {
        max_input_bytes: bytes.len() - 1,
        ..DecodeLimits::DEFAULT
    };
    assert_eq!(
        AstModule::decode_with_limits(&bytes, &limits),
        Err(AstError::LimitExceeded {
            limit: "max_input_bytes",
            max: bytes.len() - 1
        })
    );
    let exact = DecodeLimits {
        max_input_bytes: bytes.len(),
        ..DecodeLimits::DEFAULT
    };
    assert!(AstModule::decode_with_limits(&bytes, &exact).is_ok());
    // Even a corrupted checksum is reported as a size violation first.
    let mut corrupt = bytes.clone();
    corrupt[10] ^= 0xFF;
    assert!(matches!(
        AstModule::decode_with_limits(&corrupt, &limits),
        Err(AstError::LimitExceeded { .. })
    ));
}

#[test]
fn decode_budget_rejects_oversized_strings() {
    let module = AstModule {
        name: "x".repeat(100),
        functions: vec![],
    };
    let bytes = module.encode_ahsr().unwrap();
    let tight = DecodeLimits {
        max_string_bytes: 99,
        ..DecodeLimits::DEFAULT
    };
    assert_eq!(
        AstModule::decode_with_limits(&bytes, &tight),
        Err(AstError::LimitExceeded {
            limit: "max_string_bytes",
            max: 99
        })
    );
    let exact = DecodeLimits {
        max_string_bytes: 100,
        ..DecodeLimits::DEFAULT
    };
    assert_eq!(AstModule::decode_with_limits(&bytes, &exact), Ok(module));
    // Default budget: a 1 MiB name is refused, a normal one passes.
    let huge = AstModule {
        name: "y".repeat(1 << 20),
        functions: vec![],
    };
    assert!(matches!(
        AstModule::decode_ahsr(&huge.encode_ahsr().unwrap()),
        Err(AstError::LimitExceeded {
            limit: "max_string_bytes",
            ..
        })
    ));
}

#[test]
fn default_limits_are_applied_by_decode_ahsr_and_keep_normal_modules_working() {
    let defaults = DecodeLimits::default();
    assert_eq!(defaults, DecodeLimits::DEFAULT);
    assert!(defaults.max_nodes >= 100_000 && defaults.max_input_bytes >= 1 << 20);
    let module = AstModule {
        name: "m".into(),
        functions: vec![],
    };
    let bytes = module.encode_ahsr().unwrap();
    assert_eq!(AstModule::decode_ahsr(&bytes), Ok(module));
}
