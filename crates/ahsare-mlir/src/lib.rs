//! Ahsare MLIR Dialects, LLVM IR Emission, Reverse-Mode Autodiff & Native Compilation
//!
//! Provides:
//! - Multi-dialect MLIR module emission (`emit_mlir_dialects`)
//! - Valid LLVM IR (`.ll`) emission (`emit_llvm_ir`)
//! - 2D tensor ops and reverse-mode autodiff (`Tensor2D`, `AutodiffResult`, `autodiff_mse_linear`)
//! - Native ELF binary compilation via `ahsare-codegen` C89 + `clang` (`compile_native_executable`)

mod error;
mod llvm;
mod mlir;
mod native;
mod tensor;

pub use error::MlirError;
pub use llvm::emit_llvm_ir;
pub use mlir::emit_mlir_dialects;
pub use native::{compile_native_executable, NativeBuildReport};
pub use tensor::{autodiff_mse_linear, AutodiffResult, Tensor2D};

#[cfg(test)]
mod tests;
