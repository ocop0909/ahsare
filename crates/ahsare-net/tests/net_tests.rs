use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use ahsare_net::{AhsareHttpServer, AhsareKvStore, CrdtPeerSync, NetError, RouteHandler};
use ahsare_runtime::DeltaCrdtMap;

static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        let seq = TEST_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "ahsare_net_test_{prefix}_{}_{}",
            std::process::id(),
            seq
        ));
        fs::create_dir_all(&dir).expect("create temp test dir");
        Self { path: dir }
    }

    fn file(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn parse_http_response(raw: &str) -> (u16, String, String) {
    let (head, body) = raw
        .split_once("\r\n\r\n")
        .expect("valid HTTP response separator");
    let mut lines = head.split("\r\n");
    let status_line = lines.next().expect("status line");
    let status = status_line
        .split_whitespace()
        .nth(1)
        .expect("status code")
        .parse::<u16>()
        .expect("numeric status code");
    (status, head.to_string(), body.to_string())
}

#[test]
fn http_server_handles_get_and_post_and_records_logs() {
    let handler: RouteHandler = Arc::new(|method, path, body| match (method, path) {
        ("GET", "/health") => (200, "text/plain".to_string(), "ok-ahsare".to_string()),
        ("POST", "/echo") => (
            200,
            "application/json".to_string(),
            format!(r#"{{"echo":"{body}"}}"#),
        ),
        _ => (404, "text/plain".to_string(), "not found".to_string()),
    });

    let mut server = AhsareHttpServer::start("127.0.0.1:0", handler).expect("start server");
    let addr = server.local_addr();
    assert_eq!(server.url(), format!("http://{addr}"));

    // 1. GET /health
    {
        let mut stream = TcpStream::connect(addr).expect("connect for GET");
        stream
            .write_all(b"GET /health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .expect("write GET");
        stream.flush().expect("flush GET");

        let mut response = String::new();
        stream.read_to_string(&mut response).expect("read GET");
        let (status, headers, body) = parse_http_response(&response);
        assert_eq!(status, 200);
        assert!(headers.contains("Content-Length: 9"));
        assert!(headers.contains("Connection: close"));
        assert_eq!(body, "ok-ahsare");
    }

    // 2. POST /echo (without shutting down client write side, testing Content-Length framing)
    {
        let payload = "hello-crdt-net";
        let req = format!(
            "POST /echo HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\n\r\n{payload}",
            payload.len()
        );
        let mut stream = TcpStream::connect(addr).expect("connect for POST");
        stream.write_all(req.as_bytes()).expect("write POST");
        stream.flush().expect("flush POST");

        let mut response = String::new();
        stream.read_to_string(&mut response).expect("read POST");
        let (status, headers, body) = parse_http_response(&response);
        assert_eq!(status, 200);
        assert!(headers.contains("Content-Type: application/json"));
        assert!(headers.contains("Connection: close"));
        assert_eq!(body, r#"{"echo":"hello-crdt-net"}"#);
    }

    // 3. Verify logs recorded both requests accurately
    let logs = server.logs();
    assert_eq!(logs.len(), 2);
    assert_eq!(logs[0].method, "GET");
    assert_eq!(logs[0].path, "/health");
    assert_eq!(logs[0].status, 200);
    assert_eq!(logs[1].method, "POST");
    assert_eq!(logs[1].path, "/echo");
    assert_eq!(logs[1].status, 200);

    // 4. Verify shutdown finishes cleanly in < 50ms and is idempotent
    let t0 = Instant::now();
    server.shutdown();
    let elapsed = t0.elapsed();
    assert!(
        elapsed < Duration::from_millis(50),
        "shutdown took {:?}, expected < 50ms",
        elapsed
    );
    server.shutdown();
}

#[test]
fn http_server_handles_fragmented_post_and_bad_request() {
    let handler: RouteHandler = Arc::new(|method, path, body| {
        (
            200,
            "text/plain".to_string(),
            format!("{method}:{path}:{body}"),
        )
    });

    let server = AhsareHttpServer::start("127.0.0.1:0", handler).expect("start server");
    let addr = server.local_addr();

    // Send headers first, then body separately.
    {
        let mut stream = TcpStream::connect(addr).expect("connect");
        stream
            .write_all(b"POST /split HTTP/1.1\r\nContent-Length: 10\r\n\r\n12345")
            .expect("write part 1");
        stream.flush().expect("flush part 1");
        thread::sleep(Duration::from_millis(5));
        stream.write_all(b"67890").expect("write part 2");
        stream.flush().expect("flush part 2");

        let mut response = String::new();
        stream.read_to_string(&mut response).expect("read response");
        let (status, _, body) = parse_http_response(&response);
        assert_eq!(status, 200);
        assert_eq!(body, "POST:/split:1234567890");
    }

    // Malformed HTTP request should yield 400 without crashing the server.
    {
        let mut stream = TcpStream::connect(addr).expect("connect bad");
        stream.write_all(b"GARBAGE\r\n\r\n").expect("write bad");
        stream.flush().expect("flush bad");

        let mut response = String::new();
        stream.read_to_string(&mut response).expect("read 400");
        let (status, _, _) = parse_http_response(&response);
        assert_eq!(status, 400);
    }
}

#[test]
fn kv_store_persists_atomically_and_detects_tampering() {
    let temp = TempDir::new("kv");
    let store_path = temp.file("state.ahkv");

    // Create, write, update, and delete entries.
    {
        let mut store = AhsareKvStore::open(&store_path).expect("open new store");
        assert!(store.is_empty());
        assert_eq!(store.len(), 0);

        store.put("alpha", b"one".to_vec()).expect("put alpha");
        store.put("beta", b"two".to_vec()).expect("put beta");
        store
            .put("alpha", b"one-updated".to_vec())
            .expect("overwrite alpha");
        assert_eq!(store.len(), 2);
        assert_eq!(store.get("alpha"), Some(b"one-updated".as_slice()));

        let deleted = store.delete("beta").expect("delete beta");
        assert_eq!(deleted, Some(b"two".to_vec()));
        assert_eq!(store.delete("missing").expect("delete missing"), None);
        assert_eq!(store.len(), 1);
    }

    // Reopen from disk and verify persisted data + magic header.
    {
        let raw = fs::read(&store_path).expect("read store bytes");
        assert!(raw.starts_with(b"AHKV\x01"));

        let reopened = AhsareKvStore::open(&store_path).expect("reopen store");
        assert_eq!(reopened.len(), 1);
        assert_eq!(reopened.get("alpha"), Some(b"one-updated".as_slice()));
        assert_eq!(reopened.get("beta"), None);
    }

    // Tamper with payload byte -> must fail with CorruptedStore.
    {
        let mut tampered = fs::read(&store_path).expect("read for tamper");
        let last = tampered.len() - 1;
        tampered[last] ^= 0xFF;
        let tampered_path = temp.file("tampered_payload.ahkv");
        fs::write(&tampered_path, &tampered).expect("write tampered");

        let err = AhsareKvStore::open(&tampered_path).expect_err("payload tamper must fail");
        assert!(matches!(err, NetError::CorruptedStore(_)));
    }

    // Tamper with BLAKE3 checksum byte -> must fail with CorruptedStore.
    {
        let mut tampered = fs::read(&store_path).expect("read for hash tamper");
        tampered[6] ^= 0x01;
        let tampered_path = temp.file("tampered_hash.ahkv");
        fs::write(&tampered_path, &tampered).expect("write hash tampered");

        let err = AhsareKvStore::open(&tampered_path).expect_err("hash tamper must fail");
        assert!(matches!(err, NetError::CorruptedStore(_)));
    }

    // Tamper with magic header -> must fail with CorruptedStore.
    {
        let mut tampered = fs::read(&store_path).expect("read for magic tamper");
        tampered[0] = b'X';
        let tampered_path = temp.file("tampered_magic.ahkv");
        fs::write(&tampered_path, &tampered).expect("write magic tampered");

        let err = AhsareKvStore::open(&tampered_path).expect_err("magic tamper must fail");
        assert!(matches!(err, NetError::CorruptedStore(_)));
    }

    // Truncated / zero-byte existing file -> must fail with CorruptedStore.
    {
        let empty_path = temp.file("truncated.ahkv");
        OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&empty_path)
            .expect("create empty file");
        let err = AhsareKvStore::open(&empty_path).expect_err("empty file must fail");
        assert!(matches!(err, NetError::CorruptedStore(_)));
    }
}

#[test]
fn crdt_peer_sync_converges_over_real_tcp_sockets() {
    let mut peer_a = DeltaCrdtMap::<i64>::new();
    peer_a.set(1, "counter", 10); // clock = 1
    peer_a.set(1, "shared", 100); // clock = 2

    let mut peer_b = DeltaCrdtMap::<i64>::new();
    peer_b.set(2, "only_b", 55); // clock = 1
    peer_b.set(2, "shared", 200); // clock = 2

    let listener_b = TcpListener::bind("127.0.0.1:0").expect("bind peer B");
    let addr_b = listener_b.local_addr().expect("addr B");

    let listener_a = TcpListener::bind("127.0.0.1:0").expect("bind peer A");
    let addr_a = listener_a.local_addr().expect("addr A");

    // Snapshot entries to exchange before syncing.
    let entries_from_a = CrdtPeerSync::extract_i64_entries(&peer_a);
    let entries_from_b = CrdtPeerSync::extract_i64_entries(&peer_b);

    // Send A -> B over real TCP socket.
    let sender_a = thread::spawn(move || {
        CrdtPeerSync::send_i64_entries(addr_b, &entries_from_a).expect("send A->B");
    });
    let merged_into_b =
        CrdtPeerSync::receive_and_merge(&listener_b, 1, &mut peer_b).expect("recv at B");
    sender_a.join().expect("join sender A");
    assert_eq!(merged_into_b, 2);

    // Send B -> A over real TCP socket.
    let sender_b = thread::spawn(move || {
        CrdtPeerSync::send_i64_entries(addr_a, &entries_from_b).expect("send B->A");
    });
    let merged_into_a =
        CrdtPeerSync::receive_and_merge(&listener_a, 2, &mut peer_a).expect("recv at A");
    sender_b.join().expect("join sender B");
    assert_eq!(merged_into_a, 2);

    // Verify convergence across both replicas!
    assert_eq!(peer_a.active_keys(), vec!["counter", "only_b", "shared"]);
    assert_eq!(peer_b.active_keys(), vec!["counter", "only_b", "shared"]);
    assert_eq!(peer_a.get("counter"), Some(&10));
    assert_eq!(peer_b.get("counter"), Some(&10));
    assert_eq!(peer_a.get("only_b"), Some(&55));
    assert_eq!(peer_b.get("only_b"), Some(&55));
    assert_eq!(peer_a.get("shared"), peer_b.get("shared"));
}

#[test]
fn crdt_peer_sync_handles_empty_batch_and_invalid_payload() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind listener");
    let addr = listener.local_addr().expect("local addr");

    let mut map = DeltaCrdtMap::<i64>::new();
    map.set(1, "keep", 42);

    let t = thread::spawn(move || {
        CrdtPeerSync::send_i64_entries(addr, &[]).expect("send empty batch");
    });
    let count = CrdtPeerSync::receive_and_merge(&listener, 2, &mut map).expect("recv empty");
    t.join().expect("join empty sender");
    assert_eq!(count, 0);
    assert_eq!(map.get("keep"), Some(&42));

    // Invalid bincode payload should return NetError::Codec.
    let t_bad = thread::spawn(move || {
        let mut s = TcpStream::connect(addr).expect("connect bad");
        s.write_all(&4_u32.to_be_bytes()).expect("write len");
        s.write_all(&[0xFF, 0xFF, 0xFF, 0xFF]).expect("write bad bytes");
        s.flush().expect("flush");
    });
    let err = CrdtPeerSync::receive_and_merge(&listener, 2, &mut map).expect_err("must fail");
    t_bad.join().expect("join bad sender");
    assert!(matches!(err, NetError::Codec(_)));
}

#[test]
fn crdt_peer_sync_preserves_newer_local_clock_over_stale_remote() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind listener");
    let addr = listener.local_addr().expect("local addr");

    let mut map = DeltaCrdtMap::<i64>::new();
    for i in 1..=5 {
        map.set(2, "versioned", i * 10); // local clock = 5, value = 50
    }

    // Stale remote write at clock = 1 should not clobber local clock = 5.
    let stale_entries = vec![("versioned".to_string(), 999_i64, 1_u64)];
    let t = thread::spawn(move || {
        CrdtPeerSync::send_i64_entries(addr, &stale_entries).expect("send stale");
    });
    let count = CrdtPeerSync::receive_and_merge(&listener, 1, &mut map).expect("recv stale");
    t.join().expect("join stale sender");
    assert_eq!(count, 1);
    assert_eq!(map.get("versioned"), Some(&50));
}
