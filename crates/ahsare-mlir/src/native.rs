//! Native binary compilation via `ahsare-codegen` C89 emission and `clang`.

use crate::MlirError;
use ahsare_ast::FnDef;
use ahsare_codegen::{emit_c89, CodegenError, OptimizeProfile};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Report produced after compiling and executing a native binary via `clang`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct NativeBuildReport {
    /// Path to the compiled native executable.
    pub output_path: PathBuf,
    /// Whether `clang` was invoked to compile the executable.
    pub clang_used: bool,
    /// Size of the compiled binary on disk in bytes.
    pub binary_size_bytes: u64,
    /// Standard output captured from running the compiled binary.
    pub stdout_output: String,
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

/// Emits C89 via `ahsare_codegen::emit_c89`, appends a `main` harness invoking
/// `func` with `(sample_a, sample_b)`, compiles it with `clang -O2` to `output_path`,
/// and runs the resulting native executable to capture `stdout_output` and `binary_size_bytes`.
pub fn compile_native_executable(
    func: &FnDef,
    sample_a: i64,
    sample_b: i64,
    output_path: &Path,
) -> Result<NativeBuildReport, MlirError> {
    let c89 = emit_c89(func, OptimizeProfile::Latency).map_err(|err| match err {
        CodegenError::UnsupportedExpr(msg) | CodegenError::UnsupportedType(msg) => {
            MlirError::UnsupportedExpr(msg)
        }
    })?;

    let call_args = match func.params.len() {
        0 => String::new(),
        1 => format_c_long(sample_a),
        2 => format!("{}, {}", format_c_long(sample_a), format_c_long(sample_b)),
        _ => {
            return Err(MlirError::UnsupportedExpr(
                "native test harness supports at most 2 parameters",
            ))
        }
    };

    let c_source = format!(
        "#include <stdio.h>\n\n{c89}\nint main(void) {{\n    long long res = (long long){}({call_args});\n    printf(\"%lld\\n\", res);\n    return 0;\n}}\n",
        func.name
    );

    if let Some(parent) = output_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }

    let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let temp_c_path = std::env::temp_dir().join(format!(
        "ahsare_mlir_{}_{}_{}.c",
        std::process::id(),
        seq,
        sanitize_filename(&func.name)
    ));
    std::fs::write(&temp_c_path, c_source)?;

    let resolved_out = resolve_exe_path(output_path);

    let compile_res = Command::new("clang")
        .arg("-O2")
        .arg(&temp_c_path)
        .arg("-o")
        .arg(&resolved_out)
        .output();

    let _ = std::fs::remove_file(&temp_c_path);

    let compile_out = match compile_res {
        Ok(out) => out,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Err(MlirError::ClangFailed(
                "clang executable not found on PATH".to_string(),
            ))
        }
        Err(err) => return Err(MlirError::Io(err)),
    };

    if !compile_out.status.success() {
        let stderr = String::from_utf8_lossy(&compile_out.stderr).trim().to_string();
        return Err(MlirError::ClangFailed(if stderr.is_empty() {
            format!("clang exited with status {}", compile_out.status)
        } else {
            stderr
        }));
    }

    let binary_size_bytes = std::fs::metadata(&resolved_out)?.len();
    let run_out = Command::new(&resolved_out).output()?;
    if !run_out.status.success() {
        return Err(MlirError::ClangFailed(format!(
            "compiled binary exited with status {}",
            run_out.status
        )));
    }

    Ok(NativeBuildReport {
        output_path: resolved_out,
        clang_used: true,
        binary_size_bytes,
        stdout_output: String::from_utf8_lossy(&run_out.stdout).to_string(),
    })
}

fn format_c_long(val: i64) -> String {
    if val == i64::MIN {
        "(-9223372036854775807L - 1L)".to_string()
    } else {
        format!("{val}L")
    }
}

fn sanitize_filename(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' })
        .collect();
    if cleaned.is_empty() {
        "fn".to_string()
    } else {
        cleaned
    }
}
