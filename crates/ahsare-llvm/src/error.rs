//! Error types for the `ahsare-llvm` crate.

use thiserror::Error;

/// Errors returned by native LLVM compilation and cross-target project bundling.
#[derive(Error, Debug)]
pub enum LlvmError {
    /// Error propagated from MLIR / LLVM IR emission.
    #[error("MLIR/LLVM IR error: {0}")]
    Mlir(#[from] ahsare_mlir::MlirError),

    /// Error propagated from C89/WAT/QASM code generation.
    #[error("Codegen error: {0}")]
    Codegen(#[from] ahsare_codegen::CodegenError),

    /// Error propagated from the WebAssembly binary compiler.
    #[error("Compiler error: {0}")]
    Compiler(#[from] ahsare_compiler::CompilerError),

    /// Filesystem or process I/O error.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// `clang` invocation or compiled native binary execution failed.
    #[error("Clang compilation failed: {0}")]
    ClangFailed(String),
}
