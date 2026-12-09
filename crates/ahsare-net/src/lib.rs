//! Networking, persistence, and peer-to-peer Delta-CRDT synchronization primitives for Ahsare.

pub mod crdt_sync;
pub mod http;
pub mod kv;

pub use crdt_sync::CrdtPeerSync;
pub use http::{AhsareHttpServer, HttpLogEntry, RouteHandler};
pub use kv::AhsareKvStore;

use thiserror::Error;

/// Unified error type returned by `ahsare-net` operations.
#[derive(Debug, Error)]
pub enum NetError {
    /// Underlying operating system I/O error.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    /// Disk-persisted store failed magic, checksum, or payload validation.
    #[error("corrupted store: {0}")]
    CorruptedStore(String),
    /// Binary framing or serialization/deserialization failure.
    #[error("codec error: {0}")]
    Codec(String),
}
