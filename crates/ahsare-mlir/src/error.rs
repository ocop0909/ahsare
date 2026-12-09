//! Error types for the `ahsare-mlir` crate.

use thiserror::Error;

/// Errors returned by MLIR lowering, LLVM IR emission, tensor autodiff, and native compilation.
#[derive(Error, Debug)]
pub enum MlirError {
    /// Encountered an AST expression or type not supported by the lowering pass.
    #[error("Unsupported expression: {0}")]
    UnsupportedExpr(&'static str),

    /// Tensor dimensions or shapes are incompatible with the requested operation.
    #[error("Shape mismatch: expected {expected}, found {found}")]
    ShapeMismatch {
        /// Expected shape description.
        expected: String,
        /// Actual shape description found.
        found: String,
    },

    /// Underlying filesystem or process I/O error.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// Native compilation or execution with `clang` failed.
    #[error("Clang compilation failed: {0}")]
    ClangFailed(String),
}
