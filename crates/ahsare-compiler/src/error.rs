//! Error and build report types for `ahsare-compiler`.

use std::path::PathBuf;
use thiserror::Error;

/// Errors produced during WebAssembly emission, web packaging, or native compilation.
#[derive(Error, Debug)]
pub enum CompilerError {
    /// Encountered an AST expression not supported by the target backend.
    #[error("Unsupported expression: {0}")]
    UnsupportedExpr(&'static str),

    /// Encountered an AST type not supported by the target backend.
    #[error("Unsupported type: {0}")]
    UnsupportedType(&'static str),

    /// Referenced a De Bruijn local variable index outside the active lexical scope.
    #[error("Unbound local variable at De Bruijn index {0}")]
    UnboundVariable(u32),

    /// Underlying filesystem or process I/O error.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// Native compilation or lowering error propagated from `ahsare-mlir`.
    #[error("MLIR error: {0}")]
    Mlir(#[from] ahsare_mlir::MlirError),
}

/// Summary report returned after packaging a WebAssembly app or compiling a native binary.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct BuildReport {
    /// Identifier of the compilation target (e.g., `"wasm32-web"` or `"native"`).
    pub target: String,
    /// Path to the generated output artifact on disk, if written to a file.
    pub output_path: Option<PathBuf>,
    /// Size of the generated output artifact in bytes.
    pub size_bytes: u64,
    /// Human-readable summary of the build result.
    pub summary: String,
}
