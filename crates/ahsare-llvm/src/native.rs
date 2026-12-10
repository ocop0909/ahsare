//! Native LLVM IR to ELF executable compilation pipeline via `clang`.

use crate::{sanitize_ident, LlvmError};
use ahsare_ast::{FnDef, TypeExpr};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Optimization level passed to `clang` when compiling emitted LLVM IR.
#[derive(Copy, Clone, Eq, PartialEq, Ord, PartialOrd, Hash, Debug)]
pub enum LlvmOptLevel {
    /// Aggressive latency optimization (`-O3`).
    LatencyO3,
    /// Aggressive code-size / energy optimization (`-Oz`).
    EnergyOz,
}

impl LlvmOptLevel {
    fn clang_flag(self) -> &'static str {
        match self {
            LlvmOptLevel::LatencyO3 => "-O3",
            LlvmOptLevel::EnergyOz => "-Oz",
        }
    }
}

/// Report produced after compiling LLVM IR via `clang` and executing the native binary.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct NativeLlvmReport {
    /// Path to the compiled native executable.
    pub output_path: PathBuf,
    /// Size of the compiled native binary on disk in bytes.
    pub binary_size_bytes: u64,
    /// Standard output captured from executing the compiled binary.
    pub stdout_output: String,
    /// Size in bytes of the emitted LLVM IR passed to `clang`.
    pub llvm_ir_bytes: usize,
}

pub fn resolve_exe_path(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        if path.extension().is_none() || path.extension().unwrap().is_empty() {
            return path.with_extension("exe");
        }
    }
    path.to_path_buf()
}

/// Emits LLVM IR via `ahsare_mlir::emit_llvm_ir`, appends a `@printf` declaration
/// and `@main` entrypoint calling `func` with `(sample_a, sample_b)` (or 0/1 args),
/// compiles the `.ll` IR with `clang` (`-O3` or `-Oz`), runs the resulting binary,
/// and returns a [`NativeLlvmReport`].
pub fn compile_llvm_ir_native(
    func: &FnDef,
    sample_a: i64,
    sample_b: i64,
    opt: LlvmOptLevel,
    output_path: &Path,
) -> Result<NativeLlvmReport, LlvmError> {
    let base_ir = ahsare_mlir::emit_llvm_ir(func)?;
    let full_ir = build_executable_llvm_ir(func, &base_ir, sample_a, sample_b)?;
    let llvm_ir_bytes = full_ir.len();

    if let Some(parent) = output_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }

    let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let temp_ll_path = std::env::temp_dir().join(format!(
        "ahsare_llvm_{}_{}_{}.ll",
        std::process::id(),
        seq,
        sanitize_ident(&func.name, "fn")
    ));
    std::fs::write(&temp_ll_path, &full_ir)?;

    let resolved_out = resolve_exe_path(output_path);

    let compile_res = Command::new("clang")
        .arg(opt.clang_flag())
        .arg("-x")
        .arg("ir")
        .arg(&temp_ll_path)
        .arg("-o")
        .arg(&resolved_out)
        .output();

    let _ = std::fs::remove_file(&temp_ll_path);

    let compile_out = match compile_res {
        Ok(out) => out,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Err(LlvmError::ClangFailed(
                "clang executable not found on PATH".to_string(),
            ))
        }
        Err(err) => return Err(LlvmError::Io(err)),
    };

    if !compile_out.status.success() {
        let stderr = String::from_utf8_lossy(&compile_out.stderr)
            .trim()
            .to_string();
        return Err(LlvmError::ClangFailed(if stderr.is_empty() {
            format!("clang exited with status {}", compile_out.status)
        } else {
            stderr
        }));
    }

    let binary_size_bytes = std::fs::metadata(&resolved_out)?.len();
    let run_out = Command::new(&resolved_out).output()?;
    if !run_out.status.success() {
        return Err(LlvmError::ClangFailed(format!(
            "compiled binary exited with status {}",
            run_out.status
        )));
    }

    Ok(NativeLlvmReport {
        output_path: resolved_out,
        binary_size_bytes,
        stdout_output: String::from_utf8_lossy(&run_out.stdout).to_string(),
        llvm_ir_bytes,
    })
}

fn build_executable_llvm_ir(
    func: &FnDef,
    base_ir: &str,
    sample_a: i64,
    sample_b: i64,
) -> Result<String, LlvmError> {
    let fn_sym = sanitize_ident(&func.name, "fn");
    let call_args = match func.params.len() {
        0 => String::new(),
        1 => format_llvm_arg(&func.params[0].ty, sample_a)?,
        2 => format!(
            "{}, {}",
            format_llvm_arg(&func.params[0].ty, sample_a)?,
            format_llvm_arg(&func.params[1].ty, sample_b)?
        ),
        _ => {
            return Err(LlvmError::ClangFailed(
                "native LLVM harness supports at most 2 parameters".to_string(),
            ))
        }
    };

    let ret_ty = unwrap_llvm_type(&func.return_type)?;
    let (call_stmt, print_val) = match ret_ty {
        LlvmScalarTy::I64 => (
            format!("  %res = call i64 @{fn_sym}({call_args})"),
            "%res",
        ),
        LlvmScalarTy::I1 => (
            format!("  %raw = call i1 @{fn_sym}({call_args})\n  %res = zext i1 %raw to i64"),
            "%res",
        ),
        LlvmScalarTy::Void => (
            format!("  call void @{fn_sym}({call_args})"),
            "0",
        ),
    };

    let mut out = String::with_capacity(base_ir.len() + 320);
    out.push_str(base_ir);
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(
        &format!(
            "\n@.ahsare_fmt_ld = private unnamed_addr constant [6 x i8] c\"%lld\\0A\\00\", align 1\n\
             declare i32 @printf(ptr, ...)\n\n\
             define i32 @main() {{\n\
             entry:\n\
             {call_stmt}\n\
               %printed = call i32 (ptr, ...) @printf(ptr @.ahsare_fmt_ld, i64 {print_val})\n\
               ret i32 0\n\
             }}\n"
        ),
    );
    Ok(out)
}

#[derive(Copy, Clone, Eq, PartialEq)]
enum LlvmScalarTy {
    I64,
    I1,
    Void,
}

fn unwrap_llvm_type(ty: &TypeExpr) -> Result<LlvmScalarTy, LlvmError> {
    match ty {
        TypeExpr::Int64 => Ok(LlvmScalarTy::I64),
        TypeExpr::Bool => Ok(LlvmScalarTy::I1),
        TypeExpr::Unit => Ok(LlvmScalarTy::Void),
        TypeExpr::Secret(inner) | TypeExpr::Qty(inner, _) => unwrap_llvm_type(inner),
        _ => Err(LlvmError::ClangFailed(
            "unsupported type in native LLVM harness".to_string(),
        )),
    }
}

fn format_llvm_arg(ty: &TypeExpr, val: i64) -> Result<String, LlvmError> {
    match unwrap_llvm_type(ty)? {
        LlvmScalarTy::I64 => Ok(format!("i64 {val}")),
        LlvmScalarTy::I1 => Ok(format!(
            "i1 {}",
            if val != 0 { "true" } else { "false" }
        )),
        LlvmScalarTy::Void => Err(LlvmError::ClangFailed(
            "void parameter is not supported in LLVM IR".to_string(),
        )),
    }
}
