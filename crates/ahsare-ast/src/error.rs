//! Error types for AST operations and `.ahsr` binary serialization.

use thiserror::Error;

/// Errors produced when encoding or decoding `.ahsr` AST modules.
#[derive(Debug, Clone, Eq, PartialEq, Error)]
pub enum AstError {
    /// The input bytes do not start with [`crate::AHSR_MAGIC`].
    #[error("invalid AHSR magic header")]
    InvalidMagic,
    /// The input buffer ended before a complete `.ahsr` header or payload.
    #[error("truncated AHSR file")]
    TruncatedFile,
    /// The embedded 32-byte BLAKE3 checksum did not match the payload.
    #[error("AHSR BLAKE3 checksum mismatch")]
    ChecksumMismatch,
    /// Bincode serialization or deserialization failed.
    #[error("serialization error: {0}")]
    Serialization(String),
}
