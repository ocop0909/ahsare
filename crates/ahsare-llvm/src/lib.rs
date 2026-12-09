//! LLVM IR to native executable compilation via `clang` and universal
//! cross-target project bundlers for Android, iOS, WebGPU/Wasm, and Cortex-M.

mod cross;
mod error;
mod native;

pub use cross::{export_cross_target, CrossBuildReport, CrossTarget};
pub use error::LlvmError;
pub use native::{compile_llvm_ir_native, LlvmOptLevel, NativeLlvmReport};

#[cfg(test)]
mod tests;

pub(crate) fn sanitize_ident(s: &str, fallback: &str) -> String {
    let cleaned: String = s
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() {
        fallback.to_string()
    } else {
        cleaned
    }
}
