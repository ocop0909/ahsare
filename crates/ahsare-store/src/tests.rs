use crate::{
    AhsareVault, AstCrdtLog, AstOp, CrdtEntry, Lang, NameIndex, RevocationLedger,
    RevocationRecord, Severity, StoreError,
};
use ahsare_ast::{BinOp, CapabilityMask, Expr, FnDef, NodeHash, Ownership, Param, TypeExpr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_ahsr_path(label: &str) -> PathBuf {
    let id = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    std::env::temp_dir().join(format!("ahsare_store_test_{label}_{pid}_{id}.ahsr"))
}

fn make_add_fn(fn_name: &str, lhs_name: &str, rhs_name: &str, tmp_name: &str) -> FnDef {
    FnDef {
        name: fn_name.to_string(),
        params: vec![
            Param {
                name: lhs_name.to_string(),
                ownership: Ownership::Own,
                ty: TypeExpr::Int64,
            },
            Param {
                name: rhs_name.to_string(),
                ownership: Ownership::Own,
                ty: TypeExpr::Int64,
            },
        ],
        return_type: TypeExpr::Int64,
        capabilities: CapabilityMask::PURE,
        body: Expr::Block(vec![
            Expr::Let {
                name: tmp_name.to_string(),
                ty: Some(TypeExpr::Int64),
                value: Box::new(Expr::BinOp {
                    op: BinOp::Add,
                    left: Box::new(Expr::LocalVar {
                        name: lhs_name.to_string(),
                        debruijn_idx: 0,
                    }),
                    right: Box::new(Expr::LocalVar {
                        name: rhs_name.to_string(),
                        debruijn_idx: 1,
                    }),
                }),
            },
            Expr::LocalVar {
                name: tmp_name.to_string(),
                debruijn_idx: 0,
            },
        ]),
    }
}

fn make_mul_fn(fn_name: &str) -> FnDef {
    FnDef {
        name: fn_name.to_string(),
        params: vec![
            Param {
                name: "x".to_string(),
                ownership: Ownership::Own,
                ty: TypeExpr::Int64,
            },
            Param {
                name: "y".to_string(),
                ownership: Ownership::Own,
                ty: TypeExpr::Int64,
            },
        ],
        return_type: TypeExpr::Int64,
        capabilities: CapabilityMask::PURE,
        body: Expr::BinOp {
            op: BinOp::Mul,
            left: Box::new(Expr::LocalVar {
                name: "x".to_string(),
                debruijn_idx: 0,
            }),
            right: Box::new(Expr::LocalVar {
                name: "y".to_string(),
                debruijn_idx: 1,
            }),
        },
    }
}

#[test]
fn vault_deduplicates_alpha_equivalent_functions() {
    let mut vault = AhsareVault::new();
    assert!(vault.is_empty());

    let fn_en = make_add_fn("add_numbers", "a", "b", "sum");
    let fn_tr = make_add_fn("sayi_topla", "birinci", "ikinci", "toplam");

    let hash_en = vault.insert(fn_en);
    let hash_tr = vault.insert(fn_tr);

    assert_eq!(hash_en, hash_tr);
    assert_eq!(vault.len(), 1);
    assert!(!vault.is_empty());
    assert!(vault.contains(&hash_en));
    assert!(vault.get(&hash_en).is_some());

    let fn_mul = make_mul_fn("multiply");
    let hash_mul = vault.insert(fn_mul);
    assert_ne!(hash_en, hash_mul);
    assert_eq!(vault.len(), 2);
}

#[test]
fn vault_ahsr_disk_round_trip_and_error_handling() {
    let path = temp_ahsr_path("round_trip");

    let mut original = AhsareVault::new();
    let f1 = make_add_fn("add", "x", "y", "res");
    let f2 = make_mul_fn("mul");
    let h1 = original.insert(f1.clone());
    let h2 = original.insert(f2.clone());

    original
        .save_ahsr("math_core", &path)
        .expect("saving .ahsr file should succeed");

    let loaded = AhsareVault::load_ahsr(&path).expect("loading .ahsr file should succeed");
    assert_eq!(loaded.len(), 2);
    assert_eq!(loaded.get(&h1), Some(&f1));
    assert_eq!(loaded.get(&h2), Some(&f2));

    // Corrupting payload should surface as StoreError::Ast(AstError::ChecksumMismatch).
    let mut corrupted = std::fs::read(&path).expect("reading saved .ahsr should succeed");
    let last_idx = corrupted.len() - 1;
    corrupted[last_idx] ^= 0xFF;
    std::fs::write(&path, &corrupted).expect("writing corrupted .ahsr should succeed");

    let err = AhsareVault::load_ahsr(&path).expect_err("corrupted .ahsr must fail checksum");
    assert!(matches!(err, StoreError::Ast(_)));

    let _ = std::fs::remove_file(&path);

    let missing = temp_ahsr_path("does_not_exist");
    let io_err = AhsareVault::load_ahsr(&missing).expect_err("missing file must return IO error");
    assert!(matches!(io_err, StoreError::Io(_)));
}

#[test]
fn name_index_bilingual_binding_and_rename_invariance() {
    let mut vault = AhsareVault::new();
    let func = make_add_fn("compute_sum", "left", "right", "total");
    let semantic_hash = vault.insert(func);

    let mut index = NameIndex::new();
    index.bind(Lang::En, "compute_sum", semantic_hash);
    index.bind(Lang::Tr, "toplam_hesapla", semantic_hash);

    assert_eq!(index.resolve(Lang::En, "compute_sum"), Some(semantic_hash));
    assert_eq!(
        index.resolve(Lang::Tr, "toplam_hesapla"),
        Some(semantic_hash)
    );
    assert_eq!(
        index.display_name(Lang::En, &semantic_hash),
        Some("compute_sum")
    );
    assert_eq!(
        index.display_name(Lang::Tr, &semantic_hash),
        Some("toplam_hesapla")
    );

    // Rename only updates NameIndex; the semantic NodeHash stays identical.
    let renamed_hash = index.rename(Lang::Tr, "toplam_hesapla", "topla");
    assert_eq!(renamed_hash, Some(semantic_hash));
    assert_eq!(index.resolve(Lang::Tr, "toplam_hesapla"), None);
    assert_eq!(index.resolve(Lang::Tr, "topla"), Some(semantic_hash));
    assert_eq!(index.display_name(Lang::Tr, &semantic_hash), Some("topla"));
    assert_eq!(index.resolve(Lang::En, "compute_sum"), Some(semantic_hash));
    assert!(vault.contains(&semantic_hash));

    // Renaming a nonexistent symbol returns None.
    assert_eq!(index.rename(Lang::En, "missing_symbol", "new_name"), None);
}

#[test]
fn crdt_log_out_of_order_merge_convergence_across_peers() {
    let fn_add = make_add_fn("add", "a", "b", "out");
    let hash_add = fn_add.semantic_hash();

    let fn_mul = make_mul_fn("mul");
    let hash_mul = fn_mul.semantic_hash();

    let e1 = CrdtEntry {
        lamport_ts: 1,
        peer_id: 1,
        op: AstOp::UpsertFn {
            hash: hash_add,
            func: fn_add,
        },
    };
    let e2 = CrdtEntry {
        lamport_ts: 2,
        peer_id: 2,
        op: AstOp::UpsertFn {
            hash: hash_mul,
            func: fn_mul,
        },
    };
    let e3_peer1 = CrdtEntry {
        lamport_ts: 3,
        peer_id: 1,
        op: AstOp::BindName {
            lang: Lang::En,
            name: "sum_v1".to_string(),
            hash: hash_add,
        },
    };
    // Concurrent bind at same lamport_ts=3 from higher peer_id=2 wins LWW tie-break.
    let e3_peer2 = CrdtEntry {
        lamport_ts: 3,
        peer_id: 2,
        op: AstOp::BindName {
            lang: Lang::En,
            name: "sum_final".to_string(),
            hash: hash_add,
        },
    };
    let e4 = CrdtEntry {
        lamport_ts: 4,
        peer_id: 1,
        op: AstOp::BindName {
            lang: Lang::Tr,
            name: "carp".to_string(),
            hash: hash_mul,
        },
    };

    // Peer 1 receives operations in chronological order.
    let mut peer1 = AstCrdtLog::new();
    peer1.apply(e1.clone());
    peer1.apply(e3_peer1.clone());
    peer1.apply(e4.clone());

    // Peer 2 receives its operations and e3_peer1 out of order.
    let mut peer2 = AstCrdtLog::new();
    peer2.apply(e3_peer2.clone());
    peer2.apply(e2.clone());

    // Merge in both directions and also construct a reverse-applied log.
    let mut merged_1_then_2 = peer1.clone();
    merged_1_then_2.merge(&peer2);

    let mut merged_2_then_1 = peer2.clone();
    merged_2_then_1.merge(&peer1);

    let mut reverse_log = AstCrdtLog::new();
    for entry in [e4, e3_peer2, e3_peer1, e2, e1] {
        reverse_log.apply(entry);
    }

    // Idempotency check.
    let snapshot = merged_1_then_2.clone();
    merged_1_then_2.merge(&snapshot);

    assert_eq!(merged_1_then_2, merged_2_then_1);
    assert_eq!(merged_1_then_2, reverse_log);
    assert_eq!(merged_1_then_2.len(), 5);

    let (vault_a, index_a) = merged_1_then_2.materialize();
    let (vault_b, index_b) = merged_2_then_1.materialize();
    assert_eq!(vault_a, vault_b);
    assert_eq!(index_a, index_b);

    assert_eq!(vault_a.len(), 2);
    assert!(vault_a.contains(&hash_add));
    assert!(vault_a.contains(&hash_mul));
    assert_eq!(index_a.resolve(Lang::En, "sum_final"), Some(hash_add));
    assert_eq!(index_a.resolve(Lang::En, "sum_v1"), None);
    assert_eq!(index_a.display_name(Lang::En, &hash_add), Some("sum_final"));
    assert_eq!(index_a.resolve(Lang::Tr, "carp"), Some(hash_mul));
}

#[test]
fn revocation_ledger_blocks_revoked_and_resolves_transitive_upgrades() {
    let h1 = NodeHash::from_blake3(b"fn_v1");
    let h2 = NodeHash::from_blake3(b"fn_v2");
    let h3 = NodeHash::from_blake3(b"fn_v3_patched");

    let mut ledger = RevocationLedger::new();
    assert!(ledger.is_empty());
    assert!(ledger.check(&h1).is_ok());

    ledger.revoke(RevocationRecord {
        revoked: h1,
        severity: Severity::High,
        reason: "timing side-channel in comparison".to_string(),
        replacement: h2,
    });
    ledger.revoke(RevocationRecord {
        revoked: h2,
        severity: Severity::Critical,
        reason: "integer overflow in bounds check".to_string(),
        replacement: h3,
    });

    assert_eq!(ledger.len(), 2);
    assert!(ledger.is_revoked(&h1));
    assert!(ledger.is_revoked(&h2));
    assert!(!ledger.is_revoked(&h3));

    match ledger.check(&h1) {
        Err(StoreError::FunctionRevoked {
            hash,
            reason,
            replacement,
        }) => {
            assert_eq!(hash, h1);
            assert_eq!(reason, "timing side-channel in comparison");
            assert_eq!(replacement, h2);
        }
        other => panic!("expected FunctionRevoked error, got {other:?}"),
    }

    assert!(ledger.check(&h2).is_err());
    assert!(ledger.check(&h3).is_ok());

    // Transitive resolution: h1 -> h2 -> h3.
    assert_eq!(ledger.resolve_latest(h1), h3);
    assert_eq!(ledger.resolve_latest(h2), h3);
    assert_eq!(ledger.resolve_latest(h3), h3);

    // Cycle guard: c1 -> c2 -> c1 and self-cycle s1 -> s1 must terminate cleanly.
    let c1 = NodeHash::from_blake3(b"cycle_1");
    let c2 = NodeHash::from_blake3(b"cycle_2");
    let s1 = NodeHash::from_blake3(b"self_cycle");

    ledger.revoke(RevocationRecord {
        revoked: c1,
        severity: Severity::Medium,
        reason: "cycle A".to_string(),
        replacement: c2,
    });
    ledger.revoke(RevocationRecord {
        revoked: c2,
        severity: Severity::Medium,
        reason: "cycle B".to_string(),
        replacement: c1,
    });
    ledger.revoke(RevocationRecord {
        revoked: s1,
        severity: Severity::Low,
        reason: "self cycle".to_string(),
        replacement: s1,
    });

    assert_eq!(ledger.resolve_latest(c1), c1);
    assert_eq!(ledger.resolve_latest(s1), s1);
}
