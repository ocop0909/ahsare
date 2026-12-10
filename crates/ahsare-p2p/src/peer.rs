//! Authenticated encrypted P2P peer over OS TCP sockets for `DeltaCrdtMap<i64>`.

use std::collections::BTreeMap;
use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ahsare_runtime::{CrdtDelta, DeltaCrdtMap};
use serde::{Deserialize, Serialize};

use crate::crypto::{decrypt_frame, encrypt_frame, NONCE_LEN};
use crate::P2pError;

const MAX_FRAME_BYTES: usize = 64 * 1024 * 1024;
const MAX_CLOCK_ADVANCE_STEPS: u64 = 10_000;
const SOCKET_IO_TIMEOUT: Duration = Duration::from_secs(2);

static GLOBAL_NONCE_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Serialize, Deserialize)]
struct WireSyncPacket {
    entries: Vec<(String, i64, u64, u64)>,
}

/// An authenticated, encrypted P2P replica holding a [`DeltaCrdtMap<i64>`] and listening on
/// a localhost TCP socket.
#[derive(Debug)]
pub struct EncryptedP2pPeer {
    /// Logical identifier of this replica used to attribute CRDT writes.
    pub peer_id: u64,
    /// Local TCP socket address bound by this peer.
    pub addr: SocketAddr,
    /// Replicated Delta-CRDT map state.
    pub crdt: DeltaCrdtMap<i64>,
    room_key: [u8; 32],
    listener: TcpListener,
    nonce_counter: u64,
    entry_versions: BTreeMap<String, (u64, u64)>,
}

impl EncryptedP2pPeer {
    /// Binds a non-blocking TCP listener on `127.0.0.1:0` and initializes an empty CRDT replica
    /// authenticated with `room_key`.
    pub fn bind(peer_id: u64, room_key: [u8; 32]) -> Result<Self, P2pError> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        listener.set_nonblocking(true)?;
        let addr = listener.local_addr()?;

        Ok(Self {
            peer_id,
            addr,
            crdt: DeltaCrdtMap::new(),
            room_key,
            listener,
            nonce_counter: 0,
            entry_versions: BTreeMap::new(),
        })
    }

    /// Returns this peer's identifier.
    pub fn peer_id(&self) -> u64 {
        self.peer_id
    }

    /// Returns the bound local socket address of this peer.
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Returns a shared reference to the underlying [`DeltaCrdtMap<i64>`].
    pub fn crdt(&self) -> &DeltaCrdtMap<i64> {
        &self.crdt
    }

    /// Returns a mutable reference to the underlying [`DeltaCrdtMap<i64>`].
    pub fn crdt_mut(&mut self) -> &mut DeltaCrdtMap<i64> {
        &mut self.crdt
    }

    /// Inserts or updates `key` with `value` on behalf of this peer.
    pub fn set(&mut self, key: impl Into<String>, value: i64) {
        let key = key.into();
        self.crdt.set(self.peer_id, key.clone(), value);
        self.entry_versions
            .insert(key, (self.crdt.clock(), self.peer_id));
    }

    /// Returns the active value for `key`, if present.
    pub fn get(&self, key: &str) -> Option<i64> {
        self.crdt.get(key).copied()
    }

    /// Serializes current CRDT entries, encrypts them with a unique nonce, and sends a
    /// length-prefixed frame to `target_addr` over TCP.
    ///
    /// Returns the number of CRDT entries transmitted.
    pub fn sync_to_peer(&mut self, target_addr: SocketAddr) -> Result<usize, P2pError> {
        let fallback_clock = self.crdt.clock();
        let entries: Vec<(String, i64, u64, u64)> = self
            .crdt
            .sync_subset(|_, _| true)
            .into_iter()
            .map(|(k, v)| {
                let (clock, origin_peer_id) = self
                    .entry_versions
                    .get(&k)
                    .copied()
                    .unwrap_or((fallback_clock, self.peer_id));
                (k, v, clock, origin_peer_id)
            })
            .collect();
        let entry_count = entries.len();

        let packet = WireSyncPacket { entries };
        let plaintext =
            bincode::serialize(&packet).map_err(|e| P2pError::Codec(e.to_string()))?;

        let nonce = self.next_unique_nonce();
        let frame = encrypt_frame(&self.room_key, nonce, &plaintext);

        if frame.len() > MAX_FRAME_BYTES {
            return Err(P2pError::Codec(format!(
                "encrypted sync frame length {} exceeds limit",
                frame.len()
            )));
        }
        let frame_len = u32::try_from(frame.len())
            .map_err(|_| P2pError::Codec("encrypted sync frame exceeds u32 length".to_string()))?;

        let mut stream = TcpStream::connect(target_addr)?;
        stream.set_write_timeout(Some(SOCKET_IO_TIMEOUT))?;
        stream.write_all(&frame_len.to_be_bytes())?;
        stream.write_all(&frame)?;
        stream.flush()?;

        Ok(entry_count)
    }

    /// Polls for at most one incoming TCP connection, reads and authenticates its encrypted
    /// frame, and merges the decoded entries into `self.crdt` via [`DeltaCrdtMap::merge_delta`].
    ///
    /// Returns `Ok(0)` immediately if no connection is currently pending.
    pub fn accept_and_merge_one(&mut self) -> Result<usize, P2pError> {
        Ok(self.try_accept_and_merge_one()?.unwrap_or(0))
    }

    /// Waits up to `timeout` for an incoming TCP connection (mitigating OS loopback
    /// delivery latency on macOS XNU/Windows), then reads, authenticates, and merges one frame.
    pub fn accept_and_merge_one_wait(&mut self, timeout: Duration) -> Result<usize, P2pError> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(merged) = self.try_accept_and_merge_one()? {
                return Ok(merged);
            }
            if Instant::now() >= deadline {
                return Ok(0);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn try_accept_and_merge_one(&mut self) -> Result<Option<usize>, P2pError> {
        let (mut stream, _) = match self.listener.accept() {
            Ok(conn) => conn,
            Err(e) if e.kind() == ErrorKind::WouldBlock => return Ok(None),
            Err(e) => return Err(P2pError::Io(e)),
        };

        stream.set_nonblocking(false)?;
        stream.set_read_timeout(Some(SOCKET_IO_TIMEOUT))?;

        let mut len_buf = [0u8; 4];
        stream.read_exact(&mut len_buf)?;
        let frame_len = u32::from_be_bytes(len_buf) as usize;
        if frame_len > MAX_FRAME_BYTES {
            return Err(P2pError::Codec(format!(
                "incoming frame length {frame_len} exceeds limit"
            )));
        }

        let mut frame = vec![0u8; frame_len];
        stream.read_exact(&mut frame)?;

        let plaintext = decrypt_frame(&self.room_key, &frame)?;
        let packet: WireSyncPacket =
            bincode::deserialize(&plaintext).map_err(|e| P2pError::Codec(e.to_string()))?;

        if packet.entries.is_empty() {
            return Ok(Some(0));
        }

        let merged_count = packet.entries.len();
        for (key, value, remote_clock, origin_peer_id) in packet.entries {
            let mut staging = DeltaCrdtMap::new();
            let steps = remote_clock.clamp(1, MAX_CLOCK_ADVANCE_STEPS);
            for _ in 0..steps {
                staging.set(origin_peer_id, key.as_str(), value);
            }
            let delta: CrdtDelta<i64> = staging.delta_since(0);
            self.crdt.merge_delta(delta);

            let incoming_ver = (steps, origin_peer_id);
            let should_update = self
                .entry_versions
                .get(&key)
                .map(|existing| incoming_ver > *existing)
                .unwrap_or(true);
            if should_update {
                self.entry_versions.insert(key, incoming_ver);
            }
        }

        Ok(Some(merged_count))
    }

    /// Executes a full all-to-all gossip round across `peers`, syncing every peer to every other
    /// peer and draining all incoming connections so all peers converge.
    ///
    /// Returns the total number of CRDT entries merged across all peers in this round.
    pub fn gossip_round(peers: &mut [EncryptedP2pPeer]) -> Result<usize, P2pError> {
        let count = peers.len();
        for i in 0..count {
            for j in 0..count {
                if i == j {
                    continue;
                }
                let target_addr = peers[j].addr;
                peers[i].sync_to_peer(target_addr)?;
            }
        }

        let mut total_merged = 0usize;
        let expected_incoming = count.saturating_sub(1);
        for peer in peers.iter_mut() {
            for _ in 0..expected_incoming {
                total_merged += peer.accept_and_merge_one_wait(SOCKET_IO_TIMEOUT)?;
            }
            while let Some(merged) = peer.try_accept_and_merge_one()? {
                total_merged += merged;
            }
        }

        Ok(total_merged)
    }

    fn next_unique_nonce(&mut self) -> [u8; NONCE_LEN] {
        let local_seq = self.nonce_counter;
        self.nonce_counter = self.nonce_counter.wrapping_add(1);
        let global_seq = GLOBAL_NONCE_SEQ.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0);
        let pid_mix = (std::process::id() as u64).rotate_left(32) ^ nanos;

        let mut nonce = [0u8; NONCE_LEN];
        nonce[..8].copy_from_slice(&self.peer_id.to_le_bytes());
        nonce[8..16].copy_from_slice(&local_seq.to_le_bytes());
        nonce[16..24].copy_from_slice(&global_seq.wrapping_add(pid_mix).to_le_bytes());
        nonce
    }
}
