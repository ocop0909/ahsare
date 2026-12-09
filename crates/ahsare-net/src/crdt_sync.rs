//! Real TCP socket synchronization for `ahsare_runtime::DeltaCrdtMap<i64>`.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};

use ahsare_runtime::{CrdtDelta, DeltaCrdtMap};
use serde::{Deserialize, Serialize};

use crate::NetError;

const MAX_SYNC_FRAME_BYTES: usize = 64 * 1024 * 1024;
const MAX_CLOCK_ADVANCE_STEPS: u64 = 10_000;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct WireSyncEntries {
    entries: Vec<(String, i64, u64)>,
}

/// Real TCP socket peer-to-peer synchronization helper for [`DeltaCrdtMap<i64>`].
pub struct CrdtPeerSync;

impl CrdtPeerSync {
    /// Extracts active `(key, value, clock)` entries from `map` for peer transmission.
    pub fn extract_i64_entries(map: &DeltaCrdtMap<i64>) -> Vec<(String, i64, u64)> {
        let clock = map.clock();
        map.sync_subset(|_, _| true)
            .into_iter()
            .map(|(k, v)| (k, v, clock))
            .collect()
    }

    /// Serializes `entries` as length-prefixed `bincode` and transmits them over a TCP stream to
    /// `addr`.
    pub fn send_i64_entries(
        addr: SocketAddr,
        entries: &[(String, i64, u64)],
    ) -> Result<(), NetError> {
        let packet = WireSyncEntries {
            entries: entries.to_vec(),
        };
        let payload = bincode::serialize(&packet).map_err(|e| NetError::Codec(e.to_string()))?;
        let frame_len = u32::try_from(payload.len())
            .map_err(|_| NetError::Codec("sync payload exceeds u32 length".to_string()))?;

        let mut stream = TcpStream::connect(addr)?;
        stream.write_all(&frame_len.to_be_bytes())?;
        stream.write_all(&payload)?;
        stream.flush()?;
        Ok(())
    }

    /// Accepts a single TCP connection on `listener`, decodes the length-prefixed `bincode`
    /// entries, constructs a [`CrdtDelta<i64>`] attributed to `target_peer_id`, and merges it
    /// into `map`.
    ///
    /// Returns the number of entries merged via [`DeltaCrdtMap::merge_delta`].
    pub fn receive_and_merge(
        listener: &TcpListener,
        target_peer_id: u64,
        map: &mut DeltaCrdtMap<i64>,
    ) -> Result<usize, NetError> {
        let (mut stream, _) = listener.accept()?;

        let mut len_buf = [0u8; 4];
        stream.read_exact(&mut len_buf)?;
        let frame_len = u32::from_be_bytes(len_buf) as usize;
        if frame_len > MAX_SYNC_FRAME_BYTES {
            return Err(NetError::Codec(format!(
                "sync frame length {frame_len} exceeds limit"
            )));
        }

        let mut payload = vec![0u8; frame_len];
        stream.read_exact(&mut payload)?;

        let packet: WireSyncEntries =
            bincode::deserialize(&payload).map_err(|e| NetError::Codec(e.to_string()))?;

        if packet.entries.is_empty() {
            return Ok(0);
        }

        let received_count = packet.entries.len();
        for (key, value, remote_clock) in packet.entries {
            let mut staging = DeltaCrdtMap::new();
            let steps = remote_clock.clamp(1, MAX_CLOCK_ADVANCE_STEPS);
            for _ in 0..steps {
                staging.set(target_peer_id, key.as_str(), value);
            }
            let delta: CrdtDelta<i64> = staging.delta_since(0);
            map.merge_delta(delta);
        }

        Ok(received_count)
    }
}
