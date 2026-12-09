//! Native executable compilation driver delegating to `ahsare-mlir`.

use crate::{BuildReport, CompilerError};
use ahsare_ast::FnDef;
use std::path::Path;

/// Compiles `func` to a native executable at `output_path` via
/// [`ahsare_mlir::compile_native_executable`] with sample arguments `(sample_a, sample_b)`.
pub fn compile_fn_to_native(
    func: &FnDef,
    sample_a: i64,
    sample_b: i64,
    output_path: &Path,
) -> Result<BuildReport, CompilerError> {
    let native_report =
        ahsare_mlir::compile_native_executable(func, sample_a, sample_b, output_path)?;

    let trimmed_stdout = native_report.stdout_output.trim();
    Ok(BuildReport {
        target: "native".to_string(),
        output_path: Some(native_report.output_path),
        size_bytes: native_report.binary_size_bytes,
        summary: format!(
            "Compiled native executable ({} bytes, clang_used={}); stdout={}",
            native_report.binary_size_bytes, native_report.clang_used, trimmed_stdout
        ),
    })
}
