//! Error types for the Ahsare content-addressed store, name index, CRDT log, and revocation ledger.

use ahsare_ast::{AstError, NodeHash};
use thiserror::Error;

/// Errors returned by [`crate::AhsareVault`], [`crate::RevocationLedger`], and related store operations.
#[derive(Debug, Error)]
pub enum StoreError {
    /// Underlying AST serialization, checksum, or format error.
    #[error("AST error: {0}")]
    Ast(#[from] AstError),
    /// Filesystem I/O failure while reading or writing `.ahsr` modules.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    /// The requested function has been revoked by a security or correctness advisory.
    #[error("function {hash} revoked: {reason} (replacement: {replacement})")]
    FunctionRevoked {
        /// Semantic hash of the revoked function.
        hash: NodeHash,
        /// Human-readable reason for revocation.
        reason: String,
        /// Semantic hash of the recommended replacement function.
        replacement: NodeHash,
    },
    /// No function matching the requested [`NodeHash`] exists in the store.
    #[error("function not found: {0}")]
    NotFound(NodeHash),
}
