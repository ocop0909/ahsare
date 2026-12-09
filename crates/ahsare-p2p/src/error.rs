//! Error types for authenticated P2P Delta-CRDT synchronization.

use thiserror::Error;

/// Errors returned by [`crate::EncryptedP2pPeer`] and frame encryption/decryption helpers.
#[derive(Debug, Error)]
pub enum P2pError {
    /// Underlying OS socket or stream I/O failure.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// Frame MAC verification failed due to tampering, truncation, or a mismatched room key.
    #[error("frame authentication failed")]
    AuthenticationFailed,

    /// Frame length or payload serialization/deserialization error.
    #[error("codec error: {0}")]
    Codec(String),
}
