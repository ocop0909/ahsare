//! Error types for `ahsare-matrix` operations.

use thiserror::Error;

/// Errors returned by matrix construction and kernel execution.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum MatrixError {
    /// Matrix or buffer dimensions do not match the expected shape.
    #[error("dimension mismatch: expected {expected}, found {found}")]
    DimensionMismatch {
        /// Human-readable description of expected dimensions.
        expected: String,
        /// Human-readable description of observed dimensions.
        found: String,
    },

    /// Requested factorization rank is invalid (for example, `0` or exceeding matrix bounds).
    #[error("invalid rank: {0}")]
    InvalidRank(usize),

    /// An input value that must be finite (weight, scale, ...) was NaN or infinite.
    #[error("non-finite value: {0}")]
    NonFinite(String),
}
