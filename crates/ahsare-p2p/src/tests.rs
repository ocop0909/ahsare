use std::io::Write;
use std::net::TcpStream;

use crate::{decrypt_frame, encrypt_frame, EncryptedP2pPeer, P2pError, NONCE_LEN, TAG_LEN};

#[test]
fn encrypt_decrypt_round_trip_various_sizes() {
    let room_key = [0x42u8; 32];
    let nonce = [0x11u8; NONCE_LEN];

    for payload in [
        Vec::new(),
        b"hello ahsare p2p".to_vec(),
        (0..1024).map(|i| (i % 251) as u8).collect::<Vec<u8>>(),
    ] {
        let frame = encrypt_frame(&room_key, nonce, &payload);
        assert_eq!(frame.len(), NONCE_LEN + payload.len() + TAG_LEN);

        let decrypted = decrypt_frame(&room_key, &frame).expect("valid frame should decrypt");
        assert_eq!(decrypted, payload);
    }
}

#[test]
fn decrypt_rejects_bit_flip_tampering() {
    let room_key = [0x99u8; 32];
    let nonce = [0x22u8; NONCE_LEN];
    let plaintext = b"critical crdt state update";
    let frame = encrypt_frame(&room_key, nonce, plaintext);

    // Flip every byte position across nonce, ciphertext, and MAC tag.
    for idx in 0..frame.len() {
        let mut tampered = frame.clone();
        tampered[idx] ^= 0x01;
        let err = decrypt_frame(&room_key, &tampered);
        assert!(
            matches!(err, Err(P2pError::AuthenticationFailed)),
            "bit flip at byte {idx} must fail authentication"
        );
    }
}

#[test]
fn decrypt_rejects_truncation_and_wrong_key() {
    let room_key = [0xAAu8; 32];
    let wrong_key = [0xABu8; 32];
    let nonce = [0x33u8; NONCE_LEN];
    let frame = encrypt_frame(&room_key, nonce, b"delta payload");

    assert!(matches!(
        decrypt_frame(&wrong_key, &frame),
        Err(P2pError::AuthenticationFailed)
    ));

    for cut in [0, 10, NONCE_LEN + TAG_LEN - 1, frame.len() - 1] {
        assert!(
            matches!(
                decrypt_frame(&room_key, &frame[..cut]),
                Err(P2pError::AuthenticationFailed)
            ),
            "truncated frame of len {cut} must fail authentication"
        );
    }
}

#[test]
fn nonblocking_accept_returns_zero_when_idle() {
    let room_key = [0x55u8; 32];
    let mut peer = EncryptedP2pPeer::bind(1, room_key).expect("bind peer");
    assert_eq!(peer.accept_and_merge_one().expect("nonblocking poll"), 0);
}

#[test]
fn gossip_round_converges_three_peers_over_tcp() {
    let room_key = [0x7Fu8; 32];
    let mut p1 = EncryptedP2pPeer::bind(1, room_key).expect("bind p1");
    let mut p2 = EncryptedP2pPeer::bind(2, room_key).expect("bind p2");
    let mut p3 = EncryptedP2pPeer::bind(3, room_key).expect("bind p3");

    assert_ne!(p1.addr(), p2.addr());
    assert_ne!(p2.addr(), p3.addr());
    assert_ne!(p1.addr(), p3.addr());

    p1.set("alpha", 10);
    p1.set("shared", 100);
    p2.set("beta", 20);
    p2.set("shared", 200);
    p3.set("gamma", 30);
    p3.set("delta", 40);

    let mut peers = [p1, p2, p3];
    let merged = EncryptedP2pPeer::gossip_round(&mut peers).expect("gossip round 1");
    assert!(merged > 0);

    let expected_keys = vec!["alpha", "beta", "delta", "gamma", "shared"];
    for peer in &peers {
        assert_eq!(peer.crdt().active_keys(), expected_keys);
        assert_eq!(peer.get("alpha"), Some(10));
        assert_eq!(peer.get("beta"), Some(20));
        assert_eq!(peer.get("gamma"), Some(30));
        assert_eq!(peer.get("delta"), Some(40));
        // Equal clock (1), higher peer_id (2 > 1) wins deterministically.
        assert_eq!(peer.get("shared"), Some(200));
    }
    assert_eq!(peers[0].crdt().sync_subset(|_, _| true), peers[1].crdt().sync_subset(|_, _| true));
    assert_eq!(peers[1].crdt().sync_subset(|_, _| true), peers[2].crdt().sync_subset(|_, _| true));

    // Mutate one peer further and run a second gossip round to verify incremental convergence.
    peers[0].set("shared", 999);
    EncryptedP2pPeer::gossip_round(&mut peers).expect("gossip round 2");
    for peer in &peers {
        assert_eq!(peer.get("shared"), Some(999));
    }
}

#[test]
fn gossip_round_preserves_per_key_versions_across_concurrent_rounds() {
    let room_key = [0x66u8; 32];
    let p1 = EncryptedP2pPeer::bind(1, room_key).expect("bind p1");
    let p2 = EncryptedP2pPeer::bind(2, room_key).expect("bind p2");
    let p3 = EncryptedP2pPeer::bind(3, room_key).expect("bind p3");
    let mut peers = [p1, p2, p3];

    peers[0].set("x", 1);
    EncryptedP2pPeer::gossip_round(&mut peers).expect("round 1");

    // Peer 0 writes a newer "x" (clock 2), while Peer 1 performs two unrelated writes (clock 3).
    // Peer 1's stale "x=1" (at clock 1) must not overwrite Peer 0's newer "x=100" (at clock 2).
    peers[0].set("x", 100);
    peers[1].set("y", 200);
    peers[1].set("z", 300);

    EncryptedP2pPeer::gossip_round(&mut peers).expect("round 2");

    for peer in &peers {
        assert_eq!(peer.get("x"), Some(100));
        assert_eq!(peer.get("y"), Some(200));
        assert_eq!(peer.get("z"), Some(300));
    }
}

#[test]
fn wrong_key_peer_is_rejected_without_corrupting_honest_state() {
    let honest_key = [0x10u8; 32];
    let rogue_key = [0x20u8; 32];

    let mut honest = EncryptedP2pPeer::bind(10, honest_key).expect("bind honest");
    honest.set("safe_key", 777);
    let clock_before = honest.crdt().clock();

    let mut rogue = EncryptedP2pPeer::bind(99, rogue_key).expect("bind rogue");
    rogue.set("evil_key", -666);
    rogue.set("safe_key", -1);

    rogue
        .sync_to_peer(honest.addr())
        .expect("TCP frame write succeeds");

    let merge_res = honest.accept_and_merge_one_wait(std::time::Duration::from_secs(2));
    assert!(matches!(merge_res, Err(P2pError::AuthenticationFailed)));

    // Honest peer state and clock remain untouched.
    assert_eq!(honest.get("safe_key"), Some(777));
    assert_eq!(honest.get("evil_key"), None);
    assert_eq!(honest.crdt().active_keys(), vec!["safe_key"]);
    assert_eq!(honest.crdt().clock(), clock_before);
}

#[test]
fn tampered_wire_frame_over_tcp_is_rejected_without_corrupting_state() {
    let room_key = [0x31u8; 32];
    let mut honest = EncryptedP2pPeer::bind(1, room_key).expect("bind honest");
    honest.set("balance", 500);

    let mut frame = encrypt_frame(&room_key, [0x44u8; NONCE_LEN], b"corrupted payload");
    let last = frame.len() - 1;
    frame[last] ^= 0x80;

    let frame_len = u32::try_from(frame.len()).expect("frame fits u32");
    let mut stream = TcpStream::connect(honest.addr()).expect("connect honest");
    stream
        .write_all(&frame_len.to_be_bytes())
        .expect("write length");
    stream.write_all(&frame).expect("write frame");
    stream.flush().expect("flush");
    drop(stream);

    let res = honest.accept_and_merge_one_wait(std::time::Duration::from_secs(2));
    assert!(matches!(res, Err(P2pError::AuthenticationFailed)));
    assert_eq!(honest.get("balance"), Some(500));
    assert_eq!(honest.crdt().active_keys(), vec!["balance"]);
}
