use std::collections::BTreeMap;

use ahsare_ast::NodeHash;

use crate::{
    channel, spawn_task, CapabilityEvent, DeltaCrdtMap, Endpoint, FaultKind, FieldChange,
    FieldDef, FieldType, ImmuneSupervisor, LocationTransparentRouter, RuntimeError, SchemaMigrator,
    TimeTravelLog,
};

#[test]
fn time_travel_record_rewind_and_branch_truncates_future() {
    let mut log = TimeTravelLog::new();
    assert!(log.is_empty());
    assert_eq!(log.rewind(0), None);
    assert_eq!(log.latest_verified(), None);

    log.record(
        10,
        CapabilityEvent::new("io.read", "loaded config"),
        "state_10".to_string(),
        true,
    );
    log.record(
        20,
        CapabilityEvent::new("compute", "step 1"),
        "state_20".to_string(),
        false,
    );
    log.record(
        30,
        CapabilityEvent::new("compute", "step 2"),
        "state_30".to_string(),
        true,
    );
    log.record(
        40,
        CapabilityEvent::new("net.send", "speculative write"),
        "state_40".to_string(),
        false,
    );

    assert_eq!(log.len(), 4);
    assert_eq!(log.rewind(5), None);
    assert_eq!(log.rewind(10).map(String::as_str), Some("state_10"));
    assert_eq!(log.rewind(25).map(String::as_str), Some("state_20"));
    assert_eq!(log.rewind(99).map(String::as_str), Some("state_40"));
    assert_eq!(log.latest_verified().map(|e| e.tick), Some(30));

    let branched = log.branch_from(20);
    assert_eq!(branched.as_deref(), Some("state_20"));
    assert_eq!(log.len(), 2);
    assert_eq!(
        log.entries().iter().map(|e| e.tick).collect::<Vec<_>>(),
        vec![10, 20]
    );
    assert_eq!(log.latest_verified().map(|e| e.tick), Some(10));
    assert_eq!(log.rewind(40).map(String::as_str), Some("state_20"));
}

#[test]
fn time_travel_out_of_order_record_maintains_sorted_timeline() {
    let mut log = TimeTravelLog::new();
    log.record(30, CapabilityEvent::new("step", "c"), 300, false);
    log.record(10, CapabilityEvent::new("step", "a"), 100, true);
    log.record(20, CapabilityEvent::new("step", "b"), 200, true);

    assert_eq!(
        log.entries().iter().map(|e| e.tick).collect::<Vec<_>>(),
        vec![10, 20, 30]
    );
    assert_eq!(log.rewind(25), Some(&200));
    assert_eq!(log.latest_verified().map(|e| e.tick), Some(20));
}

#[test]
fn immune_supervisor_quarantine_rollback_and_verified_hotfix() {
    let mut log = TimeTravelLog::new();
    log.record(
        1,
        CapabilityEvent::new("init", "boot"),
        vec!["clean_v1"],
        true,
    );
    log.record(
        2,
        CapabilityEvent::new("actor.exec", "mutated"),
        vec!["clean_v1", "corrupted"],
        false,
    );
    log.record(
        3,
        CapabilityEvent::new("actor.exec", "more corruption"),
        vec!["clean_v1", "corrupted", "worse"],
        false,
    );

    let mut supervisor = ImmuneSupervisor::new();
    assert!(!supervisor.is_quarantined("worker-7"));

    let restored = supervisor
        .handle_fault("worker-7", FaultKind::MemoryCorruption, 3, &mut log)
        .expect("verified checkpoint at tick 1 should restore state");

    assert_eq!(restored, vec!["clean_v1"]);
    assert!(supervisor.is_quarantined("worker-7"));
    assert_eq!(log.len(), 1);
    assert_eq!(log.entries()[0].tick, 1);

    let patch_hash = NodeHash::from_blake3(b"verified-hotfix-v2");
    supervisor
        .apply_verified_hotfix("worker-7", patch_hash, 4)
        .expect("hotfix should clear quarantine");

    assert!(!supervisor.is_quarantined("worker-7"));
    assert_eq!(supervisor.history().len(), 3);
    assert_eq!(supervisor.history()[0].action, "quarantine");
    assert_eq!(
        supervisor.history()[0].fault,
        Some(FaultKind::MemoryCorruption)
    );
    assert_eq!(supervisor.history()[1].action, "rollback_to_tick_1");
    assert_eq!(supervisor.history()[2].fault, None);
    assert!(supervisor.history()[2].action.contains(&patch_hash.to_hex()));
}

#[test]
fn immune_supervisor_errors_without_checkpoint_or_quarantine() {
    let mut empty_log = TimeTravelLog::<i32>::new();
    empty_log.record(1, CapabilityEvent::new("exec", "unverified"), 99, false);

    let mut supervisor = ImmuneSupervisor::new();
    let err = supervisor
        .handle_fault("actor-a", FaultKind::CapabilityProbe, 5, &mut empty_log)
        .unwrap_err();
    assert_eq!(err, RuntimeError::NoCheckpointForTick(5));
    assert!(supervisor.is_quarantined("actor-a"));

    let hotfix_err = supervisor
        .apply_verified_hotfix("unknown-actor", NodeHash::ZERO, 6)
        .unwrap_err();
    assert_eq!(
        hotfix_err,
        RuntimeError::ActorNotQuarantined("unknown-actor".to_string())
    );
}

#[test]
fn delta_crdt_merge_tombstone_compaction_and_rls_subset() {
    let mut peer_a = DeltaCrdtMap::new();
    let mut peer_b = DeltaCrdtMap::new();

    peer_a.set(1, "tenant:1:balance", "100".to_string());
    peer_a.set(1, "tenant:2:balance", "250".to_string());
    peer_a.set(1, "tenant:1:temp", "scratch".to_string());
    peer_a.remove(1, "tenant:1:temp");

    let delta_from_a = peer_a.delta_since(0);
    assert_eq!(delta_from_a.len(), 3);
    assert!(!delta_from_a.is_empty());

    peer_b.merge_delta(delta_from_a);
    assert_eq!(peer_b.get("tenant:1:balance").map(String::as_str), Some("100"));
    assert_eq!(peer_b.get("tenant:2:balance").map(String::as_str), Some("250"));
    assert_eq!(peer_b.get("tenant:1:temp"), None);
    assert_eq!(
        peer_b.active_keys(),
        vec!["tenant:1:balance", "tenant:2:balance"]
    );

    // Concurrent add at same clock beats concurrent remove (OR-Map add-wins),
    // and incremental delta_since only transfers updates after the watermark.
    let watermark = peer_b.clock();
    peer_b.set(2, "tenant:1:role", "admin".to_string());
    let delta_b_to_a = peer_b.delta_since(watermark);
    assert_eq!(delta_b_to_a.len(), 1);
    peer_a.merge_delta(delta_b_to_a);
    assert_eq!(peer_a.get("tenant:1:role").map(String::as_str), Some("admin"));

    // Epoch tombstone compaction purges tombstones <= stable_clock without affecting active keys.
    let removed_count = peer_b.compact_tombstones(4);
    assert_eq!(removed_count, 1);
    assert_eq!(peer_b.compact_tombstones(100), 0);
    assert_eq!(peer_b.get("tenant:1:balance").map(String::as_str), Some("100"));

    // RLS partial sync subset filters keys/values per tenant predicate.
    let tenant_1_subset = peer_a.sync_subset(|key, _val| key.starts_with("tenant:1:"));
    assert_eq!(
        tenant_1_subset,
        vec![
            ("tenant:1:balance".to_string(), "100".to_string()),
            ("tenant:1:role".to_string(), "admin".to_string()),
        ]
    );
}

#[test]
fn delta_crdt_concurrent_tie_breaking_is_commutative_and_add_wins() {
    let mut left = DeltaCrdtMap::new();
    let mut right = DeltaCrdtMap::new();

    // Both start at clock 0; both mutate at clock 1 concurrently.
    left.set(1, "key", "from_peer_1");
    right.remove(2, "key");

    let d_left = left.delta_since(0);
    let d_right = right.delta_since(0);

    left.merge_delta(d_right);
    right.merge_delta(d_left);

    assert_eq!(left.get("key"), Some(&"from_peer_1"));
    assert_eq!(right.get("key"), Some(&"from_peer_1"));
}

#[test]
fn schema_migrator_preserves_existing_adds_defaults_and_drops_removed() {
    let old_schema = vec![
        FieldDef::new("id", FieldType::Int64, "0"),
        FieldDef::new("legacy_note", FieldType::Text, ""),
        FieldDef::new("active", FieldType::Bool, "false"),
        FieldDef::new("balance", FieldType::Int64, "0"),
    ];

    let new_schema = vec![
        FieldDef::new("id", FieldType::Int64, "0"),
        FieldDef::new("active", FieldType::Int64, "0"),
        FieldDef::new("balance", FieldType::Usd, "0.00"),
        FieldDef::new("tier", FieldType::Text, "standard"),
    ];

    let changes = SchemaMigrator::diff_schemas(&old_schema, &new_schema);
    assert_eq!(
        changes,
        vec![
            FieldChange::Removed("legacy_note".to_string()),
            FieldChange::TypeChanged {
                name: "active".to_string(),
                from: FieldType::Bool,
                to: FieldType::Int64,
            },
            FieldChange::TypeChanged {
                name: "balance".to_string(),
                from: FieldType::Int64,
                to: FieldType::Usd,
            },
            FieldChange::Added(FieldDef::new("tier", FieldType::Text, "standard")),
        ]
    );

    let mut old_record = BTreeMap::new();
    old_record.insert("id".to_string(), "42".to_string());
    old_record.insert("legacy_note".to_string(), "drop me".to_string());
    old_record.insert("active".to_string(), "true".to_string());
    old_record.insert("balance".to_string(), "500".to_string());

    let migrated = SchemaMigrator::migrate_record(&old_record, &changes);

    assert_eq!(migrated.get("id").map(String::as_str), Some("42"));
    assert!(!migrated.contains_key("legacy_note"));
    assert_eq!(migrated.get("active").map(String::as_str), Some("1"));
    assert_eq!(migrated.get("balance").map(String::as_str), Some("500"));
    assert_eq!(migrated.get("tier").map(String::as_str), Some("standard"));

    assert_eq!(SchemaMigrator::validate_record(&migrated, &new_schema), Ok(()));

    let mut incomplete = migrated.clone();
    incomplete.remove("tier");
    assert_eq!(
        SchemaMigrator::validate_record(&incomplete, &new_schema),
        Err(RuntimeError::FieldMissing("tier".to_string()))
    );
}

#[test]
fn concurrency_spawn_task_and_typed_channel_roundtrip() {
    let (tx, rx) = channel::<String>();
    assert!(rx.try_recv().is_err());

    let tx_clone = tx.clone();
    let t1 = spawn_task(move || {
        tx.send("alpha".to_string()).expect("send alpha");
        10usize
    });
    let t2 = spawn_task(move || {
        tx_clone.send("beta".to_string()).expect("send beta");
        20usize
    });

    assert_eq!(t1.join().expect("t1 join"), 10);
    assert_eq!(t2.join().expect("t2 join"), 20);

    let mut received = vec![
        rx.recv().expect("recv first"),
        rx.recv().expect("recv second"),
    ];
    received.sort();
    assert_eq!(received, vec!["alpha".to_string(), "beta".to_string()]);
    assert!(rx.try_recv().is_err());
}

#[test]
fn location_transparent_router_local_and_remote_tcp() {
    // 1. Local in-process endpoint routing
    let (tx, rx) = channel::<i64>();
    let local_endpoint = Endpoint::Local(tx);
    LocationTransparentRouter::send_i64(&local_endpoint, -987_654_321)
        .expect("local send should succeed");
    assert_eq!(rx.recv().expect("local recv"), -987_654_321);

    // 2. Remote TCP endpoint routing over loopback
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
    let addr = listener.local_addr().expect("local addr");

    let server = spawn_task(move || LocationTransparentRouter::listen_remote_one(&listener));

    let remote_endpoint = Endpoint::Remote(addr);
    LocationTransparentRouter::send_i64(&remote_endpoint, 42_000_000_007)
        .expect("remote tcp send should succeed");

    let received = server
        .join()
        .expect("server join")
        .expect("listen_remote_one should receive i64");
    assert_eq!(received, 42_000_000_007);
}

#[test]
fn location_transparent_router_reports_dropped_local_receiver() {
    let (tx, rx) = channel::<i64>();
    drop(rx);
    let err = LocationTransparentRouter::send_i64(&Endpoint::Local(tx), 1)
        .expect_err("sending to dropped receiver must fail");
    assert!(err.contains("local channel send failed"));
}
