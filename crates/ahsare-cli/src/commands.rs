use std::path::Path;

use ahsare_lang::{
    compile_general_native, format_source, trace_source, AhsareInterpreter, Value,
};
use ahsare_safetensors::{quantize_safetensors_to_ahsq, AhsqModel, QuantizeOptions};
use thiserror::Error;

/// CLI error type.
#[derive(Debug, Error)]
pub enum CliError {
    /// Filesystem or stdio I/O failure.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// Source-mapped Ahsare language diagnostic.
    #[error("{0}")]
    Diagnostic(String),

    /// Invalid CLI arguments or DSL/GPU/SafeTensors verification error.
    #[error("Error: {0}")]
    InvalidArgs(String),

    /// Requested input file does not exist.
    #[error("File not found: {0}")]
    FileNotFound(String),
}

/// Result alias for CLI command handlers.
pub type Result<T> = std::result::Result<T, CliError>;

/// Prints CLI usage and version information.
pub fn print_help() {
    println!(
        "ahsare {} - General-Purpose & 1.58-Bit AI Systems Language\n",
        env!("CARGO_PKG_VERSION")
    );
    println!("Usage:");
    println!("  ahsare run <file.ahs>                    Execute an Ahsare program");
    println!("  ahsare check <file.ahs>                  Verify types, units, secrets, and capabilities");
    println!("  ahsare build <file.ahs> -o <out>         Compile to standalone native binary (-O3 -g)");
    println!("  ahsare trace <file.ahs>                  Execute with call-tree & microsecond profiling");
    println!("  ahsare fmt <file.ahs> [--write]          Format Ahsare source code (stdout or in-place)");
    println!("  ahsare repl                              Launch interactive Ahsare REPL");
    println!();
    println!("AI Kernel & Matrix Compute:");
    println!("  ahsare kernel-check <file.ahs>           Verify 3-line AI-DSL kernel shapes (alias: ai-check)");
    println!("  ahsare gpu-emit <file.ahs> --target wgsl|cuda [-o out]");
    println!("                                           Emit WebGPU WGSL or CUDA .cu compute kernel");
    println!("  ahsare gpu-bench                         Run WebGPU (wgpu) 1.58-bit compute benchmark");
    println!("  ahsare quantize <file.safetensors|--demo> [-o <out.ahsq>] [--group-size N]");
    println!("                                           Quantize SafeTensors weights to 1.58-bit .ahsq");
    println!("  ahsare inspect <model.ahsq>              Inspect a checksum-verified .ahsq quantized model");
    println!("  ahsare bench                             Run CPU T-MAC SIMD vs Dense/Sparse/LowRank suite");
    println!("  ahsare mcp                               Start stdio MCP JSON-RPC 2.0 server");
    println!("  ahsare version                           Print version information");
}

/// Prints the CLI version banner.
pub fn print_version() {
    println!("ahsare {}", env!("CARGO_PKG_VERSION"));
}

fn read_source_file(file_path: &str) -> Result<String> {
    let path = Path::new(file_path);
    if !path.exists() {
        return Err(CliError::FileNotFound(file_path.to_string()));
    }
    Ok(std::fs::read_to_string(path)?)
}

fn format_observable_value(val: &Value) -> String {
    if val.contains_secret() {
        "<secret>".to_string()
    } else {
        val.to_string()
    }
}

fn format_opt_metric(val: Option<f64>) -> String {
    match val {
        Some(v) => format!("{v:.6}"),
        None => "N/A".to_string(),
    }
}

/// Runs static type, unit, secret-taint, and capability checks on an Ahsare source file.
pub fn cmd_check(file_path: &str) -> Result<()> {
    let source = read_source_file(file_path)?;
    let interp = AhsareInterpreter::from_source(&source)
        .map_err(|e| CliError::Diagnostic(e.format_diagnostic(file_path, &source)))?;
    let sem_hex = interp.semantic_hash().to_hex();
    let module = interp.lower_to_binary_ast("check_mod");

    println!("Check passed for '{file_path}'");
    println!("  Semantic Hash: 0x{sem_hex}");
    println!("  Functions: {}", module.functions.len());
    Ok(())
}

/// Executes a general-purpose Ahsare program using the interpreter.
pub fn cmd_run(file_path: &str) -> Result<()> {
    let source = read_source_file(file_path)?;
    let mut interp = AhsareInterpreter::from_source(&source)
        .map_err(|e| CliError::Diagnostic(e.format_diagnostic(file_path, &source)))?;

    let module = interp.lower_to_binary_ast("run_mod");
    let entry_fn = if module.functions.iter().any(|f| f.name == "ana") {
        Some("ana".to_string())
    } else if module.functions.iter().any(|f| f.name == "main") {
        Some("main".to_string())
    } else if interp.logs().is_empty() {
        module
            .functions
            .first()
            .filter(|f| f.params.is_empty())
            .map(|f| f.name.clone())
    } else {
        None
    };

    let ret_val = if let Some(fn_name) = entry_fn {
        interp
            .eval_fn(&fn_name, &[])
            .map_err(|e| CliError::Diagnostic(e.format_diagnostic(file_path, &source)))?
    } else {
        Value::Unit
    };

    for log in interp.logs() {
        println!("{log}");
    }

    if ret_val != Value::Unit {
        println!("Return value: {}", format_observable_value(&ret_val));
    }
    Ok(())
}

/// Compiles a general-purpose Ahsare source file to a standalone native binary (`-O3 -g`).
pub fn cmd_build(file_path: &str, out_path: &str) -> Result<()> {
    let source = read_source_file(file_path)?;
    let report = compile_general_native(&source, file_path, Path::new(out_path))
        .map_err(|e| CliError::Diagnostic(e.format_diagnostic(file_path, &source)))?;

    println!(
        "Built native binary '{}' ({} bytes C99 -> {} bytes binary)",
        report.output_path.display(),
        report.c_bytes,
        report.binary_bytes
    );
    Ok(())
}

/// Executes an Ahsare program with function-call tracing and microsecond profiling.
pub fn cmd_trace(file_path: &str) -> Result<()> {
    let source = read_source_file(file_path)?;
    let report = trace_source(&source)
        .map_err(|e| CliError::Diagnostic(e.format_diagnostic(file_path, &source)))?;

    for log in &report.logs {
        println!("{log}");
    }

    println!("Trace ({} call(s), {} µs total):", report.events.len(), report.total_us);
    for ev in &report.events {
        let indent = "  ".repeat(ev.depth);
        let args = ev.args.join(", ");
        println!(
            "{indent}├─ {}({args}) -> {} [{} µs]",
            ev.fn_name, ev.result, ev.elapsed_us
        );
    }

    if report.return_value != Value::Unit {
        println!("Return value: {}", format_observable_value(&report.return_value));
    }
    Ok(())
}

/// Formats an Ahsare source file to stdout or overwrites it in place when `write` is `true`.
pub fn cmd_fmt(file_path: &str, write: bool) -> Result<()> {
    let source = read_source_file(file_path)?;
    let formatted = format_source(&source);

    if write {
        std::fs::write(file_path, &formatted)?;
        println!("Formatted '{file_path}'");
    } else {
        print!("{formatted}");
    }
    Ok(())
}

/// Launches the interactive general-purpose Ahsare REPL.
pub fn cmd_repl() -> Result<()> {
    crate::repl::run_repl()?;
    Ok(())
}

/// Runs the full CPU T-MAC SIMD vs Dense/Sparse/LowRank/Bare-Metal C99 benchmark suite.
pub fn cmd_bench() -> Result<()> {
    let report = crate::bench::run_full_benchmark()?;
    print!("{}", report.format_table());
    Ok(())
}

/// Parses an AI-DSL kernel, verifies symbolic shapes, computes BLAKE3 hash, token savings, and C preview.
pub fn cmd_kernel_check(file_path: &str) -> Result<()> {
    let source = read_source_file(file_path)?;
    let kernel = ahsare_ai_dsl::parse_ai_kernel(&source)
        .map_err(|e| CliError::InvalidArgs(e.to_string()))?;
    let proof = ahsare_ai_dsl::verify_shapes(&kernel)
        .map_err(|e| CliError::InvalidArgs(e.to_string()))?;
    let tokens = ahsare_ai_dsl::compare_tokens(ahsare_ai_dsl::PYTORCH_FFN_REF, &source);
    let c_preview = ahsare_ai_dsl::emit_bare_metal_c(&kernel)
        .map_err(|e| CliError::InvalidArgs(e.to_string()))?;

    let hash_hex = kernel
        .kernel_hash
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();

    println!("AI-DSL Kernel Check Passed for '{file_path}'");
    println!("  Kernel Name: {}", kernel.name);
    println!("  Kernel Hash (BLAKE3): 0x{hash_hex}");
    println!("  Verified Steps ({}):", proof.steps.len());
    for step in &proof.steps {
        println!("    - {step}");
    }
    println!(
        "  Token Savings vs Triton/Packing Ref: {:.2}% ({}/{}) | vs PyTorch High-Level Ref: {:.2}% ({}/{})",
        tokens.savings_percent,
        tokens.ahsare_tokens,
        tokens.pytorch_tokens,
        tokens.savings_vs_highlevel_percent,
        tokens.ahsare_tokens,
        tokens.pytorch_highlevel_tokens
    );
    println!("  Generated Bare-Metal C Preview (first 10 lines):");
    for line in c_preview.lines().take(10) {
        println!("    {line}");
    }

    Ok(())
}

/// Emits standalone WebGPU WGSL or NVIDIA CUDA `.cu` code for a verified AI-DSL kernel.
pub fn cmd_gpu_emit(file_path: &str, target: &str, out_path: Option<&str>) -> Result<()> {
    let source = read_source_file(file_path)?;
    let kernel = ahsare_ai_dsl::parse_ai_kernel(&source)
        .map_err(|e| CliError::InvalidArgs(e.to_string()))?;
    ahsare_ai_dsl::verify_shapes(&kernel).map_err(|e| CliError::InvalidArgs(e.to_string()))?;

    let code = match target.to_ascii_lowercase().as_str() {
        "wgsl" | "webgpu" => ahsare_gpu::emit_wgsl_shader(&kernel)
            .map_err(|e| CliError::InvalidArgs(e.to_string()))?,
        "cuda" | "cu" => ahsare_gpu::emit_cuda_kernel(&kernel)
            .map_err(|e| CliError::InvalidArgs(e.to_string()))?,
        other => {
            return Err(CliError::InvalidArgs(format!(
                "unsupported gpu-emit target '{other}' (expected 'wgsl' or 'cuda')"
            )));
        }
    };

    if let Some(out) = out_path {
        if let Some(parent) = Path::new(out).parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        std::fs::write(out, &code)?;
        println!("Emitted {target} GPU kernel ({} bytes) -> {out}", code.len());
    } else {
        print!("{code}");
    }
    Ok(())
}

/// Runs a real WebGPU (`wgpu`) 1.58-bit FFN compute benchmark on the local GPU adapter.
pub fn cmd_gpu_bench() -> Result<()> {
    let batch = 8;
    let dim = 256;
    let hidden = 512;
    let w1_dense = ahsare_matrix::DenseMatF32::deterministic_init(dim, hidden, 42);
    let w2_dense = ahsare_matrix::DenseMatF32::deterministic_init(hidden, dim, 43);
    let x_mat = ahsare_matrix::DenseMatF32::deterministic_init(batch, dim, 7);
    let w1 = ahsare_matrix::BitMat158::from_f32_absmean(&w1_dense.data, dim, hidden)
        .map_err(|e| CliError::InvalidArgs(e.to_string()))?;
    let w2 = ahsare_matrix::BitMat158::from_f32_absmean(&w2_dense.data, hidden, dim)
        .map_err(|e| CliError::InvalidArgs(e.to_string()))?;

    match ahsare_gpu::run_wgsl_gpu_benchmark(&w1, &w2, &x_mat.data, batch) {
        Ok(rep) => {
            println!("========================================================================================");
            println!(
                "                    AHSARE {} WEBGPU (WGSL) GPU BENCHMARK",
                env!("CARGO_PKG_VERSION")
            );
            println!("========================================================================================");
            println!("  GPU Adapter:    {}", rep.adapter_name);
            println!("  GPU Backend:    {}", rep.backend);
            println!(
                "  Shape:          batch={}, dim={}, hidden={} (output_len={})",
                rep.batch, rep.dim, rep.hidden, rep.output_len
            );
            println!("  WGSL Size:      {} bytes", rep.wgsl_bytes);
            println!(
                "  Timing ({} warmup, {} timed): elapsed={} µs | min={} µs | p50={} µs | p90={} µs | p99={} µs | max={} µs",
                rep.warmup_iters,
                rep.timed_iters,
                rep.elapsed_us,
                rep.min_us,
                rep.p50_us,
                rep.p90_us,
                rep.p99_us,
                rep.max_us
            );
            println!(
                "  Timing Stats:   mean={:.2} µs | std_dev={:.2} µs",
                rep.mean_us, rep.std_dev_us
            );
            println!(
                "  Error vs CPU:   MAE={:.6} | RMSE={:.6} | MaxAbsErr={:.6} | RelL2={:.6} | CosSim={:.6}",
                rep.mae, rep.rmse, rep.max_abs_err, rep.rel_l2_err, rep.cosine_sim_vs_cpu
            );
            println!(
                "  Stability:      NaN={} | Inf={} | Checksum={:.6}",
                rep.nan_count, rep.inf_count, rep.checksum
            );
            println!("========================================================================================");
            Ok(())
        }
        Err(ahsare_gpu::GpuError::NoAdapter) => {
            println!("No GPU hardware adapter available in this environment (headless/CI mode).");
            Ok(())
        }
        Err(e) => Err(CliError::InvalidArgs(format!("GPU benchmark error: {e}"))),
    }
}

/// Loads a Hugging Face `.safetensors` file (or `--demo`), quantizes weights to 1.58-bit
/// `BitMat158`, optionally writes a checksum-verified `.ahsq` archive, and verifies reload.
pub fn cmd_quantize(
    path_or_demo: &str,
    out_path: Option<&str>,
    group_size: Option<usize>,
) -> Result<()> {
    let bytes = if path_or_demo == "--demo" || path_or_demo == "demo" {
        ahsare_safetensors::write_demo_safetensors(256, 512)
    } else {
        let p = Path::new(path_or_demo);
        if !p.exists() {
            return Err(CliError::FileNotFound(path_or_demo.to_string()));
        }
        std::fs::read(p)?
    };

    let (ahsq_bytes, report) =
        quantize_safetensors_to_ahsq(&bytes, QuantizeOptions { group_size })
            .map_err(|e| CliError::InvalidArgs(e.to_string()))?;

    let verified_model =
        AhsqModel::load(&ahsq_bytes).map_err(|e| CliError::InvalidArgs(e.to_string()))?;

    if let Some(out) = out_path {
        if let Some(parent) = Path::new(out).parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        std::fs::write(out, &ahsq_bytes)?;
        let reloaded_bytes = std::fs::read(out)?;
        let reloaded =
            AhsqModel::load(&reloaded_bytes).map_err(|e| CliError::InvalidArgs(e.to_string()))?;
        if reloaded.quantized_layers().len() != report.layers.len()
            || reloaded.preserved_tensors().len() != report.preserved_tensors
        {
            return Err(CliError::InvalidArgs(
                "AHSQ verification failed after writing to disk".into(),
            ));
        }
    } else if verified_model.quantized_layers().len() != report.layers.len() {
        return Err(CliError::InvalidArgs(
            "AHSQ in-memory verification failed".into(),
        ));
    }

    println!("========================================================================================");
    println!(
        "            AHSARE {} SAFETENSORS -> 1.58-BIT (.ahsq) QUANTIZATION",
        env!("CARGO_PKG_VERSION")
    );
    println!("========================================================================================");
    println!(
        "  Layers Quantized: {} | Preserved Non-2D Tensors: {} | Group Size: {}",
        report.layers.len(),
        report.preserved_tensors,
        group_size
            .map(|g| g.to_string())
            .unwrap_or_else(|| "per-tensor".to_string())
    );
    for layer in &report.layers {
        println!(
            "  - {:<36} {:?} {:?}: source_bytes={} B -> t158={} B ({:.2}x vs FP32, cos_sim={:.6}, MAE={:.6}, RMSE={:.6}, MaxAbsErr={:.6})",
            layer.name,
            layer.source_dtype,
            layer.shape,
            layer.source_bytes,
            layer.t158_bytes,
            layer.ram_reduction_vs_fp32,
            layer.cosine_sim_tmac_vs_dense,
            layer.mae,
            layer.rmse,
            layer.max_abs_err
        );
    }
    println!("----------------------------------------------------------------------------------------");
    println!(
        "  source_bytes={} B | FP32 Equivalent={} B | total_t158_bytes={} B | estimated_peak_ram_bytes={} B",
        report.total_source_bytes,
        report.total_fp32_bytes,
        report.total_t158_bytes,
        report.estimated_peak_ram_bytes
    );
    println!(
        "  Overall RAM Reduction (vs FP32): {:.2}x | quantized_coverage_pct={:.2}% | preserved_tensors={}",
        report.overall_ram_reduction_vs_fp32,
        report.quantized_coverage_pct,
        report.preserved_tensors
    );
    println!(
        "  min_cosine_sim={} | MAE={} | RMSE={} | MaxAbsErr={}",
        format_opt_metric(report.min_cosine_sim),
        format_opt_metric(report.mae),
        format_opt_metric(report.rmse),
        format_opt_metric(report.max_abs_err)
    );
    if let Some(out) = out_path {
        println!(
            "  Written & Verified .ahsq: '{out}' ({} bytes, layers={}, preserved={})",
            ahsq_bytes.len(),
            verified_model.quantized_layers().len(),
            verified_model.preserved_tensors().len()
        );
    }
    println!("========================================================================================");
    Ok(())
}

/// Loads a `.ahsq` quantized model archive, verifies its checksum, and prints its inspection summary.
pub fn cmd_inspect(file_path: &str) -> Result<()> {
    let path = Path::new(file_path);
    if !path.exists() {
        return Err(CliError::FileNotFound(file_path.to_string()));
    }
    let bytes = std::fs::read(path)?;
    let model = AhsqModel::load(&bytes).map_err(|e| CliError::InvalidArgs(e.to_string()))?;
    print!("{}", model.inspect_summary());
    Ok(())
}

/// Starts the stdio MCP JSON-RPC 2.0 server for AI coding agents.
pub fn cmd_mcp() -> Result<()> {
    ahsare_mcp::run_stdio_server()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example_path(name: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples")
            .join(name)
    }

    #[test]
    fn test_cmd_bench_and_kernel_check() {
        assert!(cmd_bench().is_ok());

        let ffn_example = example_path("ffn_t158.ahs");
        assert!(ffn_example.exists());
        assert!(cmd_kernel_check(ffn_example.to_str().unwrap()).is_ok());

        let tmp = std::env::temp_dir().join(format!("ahsare_kcheck_{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();
        let ahs_file = tmp.join("ffn.ahs");
        std::fs::write(&ahs_file, ahsare_ai_dsl::AHSARE_FFN_V2).unwrap();
        assert!(cmd_kernel_check(ahs_file.to_str().unwrap()).is_ok());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_cmd_gpu_emit_and_quantize_demo() {
        let ffn_example = example_path("ffn_t158.ahs");
        let tmp = std::env::temp_dir().join(format!("ahsare_gpu_cli_{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();

        let wgsl_out = tmp.join("ffn.wgsl");
        let cuda_out = tmp.join("ffn.cu");
        cmd_gpu_emit(
            ffn_example.to_str().unwrap(),
            "wgsl",
            Some(wgsl_out.to_str().unwrap()),
        )
        .unwrap();
        cmd_gpu_emit(
            ffn_example.to_str().unwrap(),
            "cuda",
            Some(cuda_out.to_str().unwrap()),
        )
        .unwrap();

        let wgsl = std::fs::read_to_string(&wgsl_out).unwrap();
        let cuda = std::fs::read_to_string(&cuda_out).unwrap();
        assert!(wgsl.contains("@compute"));
        assert!(cuda.contains("__global__"));

        let ahsq_out = tmp.join("demo.ahsq");
        cmd_quantize("--demo", Some(ahsq_out.to_str().unwrap()), None).unwrap();
        assert!(ahsq_out.exists());
        cmd_inspect(ahsq_out.to_str().unwrap()).unwrap();

        let loaded = AhsqModel::load(&std::fs::read(&ahsq_out).unwrap()).unwrap();
        assert_eq!(loaded.quantized_layers().len(), 3);
        assert_eq!(loaded.preserved_tensors().len(), 1);
        assert!(loaded.inspect_summary().contains("AHSQ Model Summary"));

        // Group-size quantization also writes and inspects cleanly.
        let ahsq_grouped = tmp.join("demo_g64.ahsq");
        cmd_quantize("--demo", Some(ahsq_grouped.to_str().unwrap()), Some(64)).unwrap();
        cmd_inspect(ahsq_grouped.to_str().unwrap()).unwrap();

        assert!(cmd_gpu_bench().is_ok());

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_cmd_inspect_missing_or_corrupt_file_fails_cleanly() {
        let missing = std::env::temp_dir().join("ahsare_does_not_exist_12345.ahsq");
        assert!(matches!(
            cmd_inspect(missing.to_str().unwrap()),
            Err(CliError::FileNotFound(_))
        ));

        let tmp = std::env::temp_dir().join(format!("ahsare_inspect_bad_{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();
        let bad_ahsq = tmp.join("bad.ahsq");
        std::fs::write(&bad_ahsq, b"NOT_AHSQ").unwrap();
        assert!(matches!(
            cmd_inspect(bad_ahsq.to_str().unwrap()),
            Err(CliError::InvalidArgs(_))
        ));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_cmd_run_and_check_examples() {
        for name in ["word_freq.ahs", "finance_units.ahs", "fib_native.ahs"] {
            let path = example_path(name);
            if path.exists() {
                cmd_check(path.to_str().unwrap()).unwrap();
                cmd_run(path.to_str().unwrap()).unwrap();
            }
        }
    }

    #[test]
    fn test_cmd_run_formats_rich_diagnostic_on_error() {
        let tmp = std::env::temp_dir().join(format!("ahsare_diag_cli_{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();
        let bad_file = tmp.join("bad_units.ahs");
        std::fs::write(
            &bad_file,
            "fn main() -> Meter:\n    return 10 Meter + 5 Second\n",
        )
        .unwrap();

        let err = cmd_run(bad_file.to_str().unwrap()).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("error: dimension mismatch"), "got: {msg}");
        assert!(msg.contains("bad_units.ahs"), "got: {msg}");

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_cmd_build_and_run_native_binary() {
        let fib_example = example_path("fib_native.ahs");
        assert!(fib_example.exists(), "examples/fib_native.ahs should exist");

        let tmp = std::env::temp_dir().join(format!("ahsare_aot_cli_{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();
        let out_bin = tmp.join("fib_native_bin");

        cmd_build(fib_example.to_str().unwrap(), out_bin.to_str().unwrap()).unwrap();

        let actual_bin = if cfg!(windows) {
            out_bin.with_extension("exe")
        } else {
            out_bin
        };
        assert!(actual_bin.exists(), "compiled binary must exist");

        let exec_out = std::process::Command::new(&actual_bin).output().unwrap();
        assert!(
            exec_out.status.success(),
            "compiled binary failed: {}",
            String::from_utf8_lossy(&exec_out.stderr)
        );
        let stdout = String::from_utf8_lossy(&exec_out.stdout);
        assert!(
            stdout.contains("fib(10) = 55, primes(<50) = 15"),
            "unexpected native stdout: {stdout}"
        );

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_cmd_trace_and_fmt() {
        let fib_example = example_path("fib_native.ahs");
        assert!(fib_example.exists());
        cmd_trace(fib_example.to_str().unwrap()).unwrap();

        let tmp = std::env::temp_dir().join(format!("ahsare_fmt_cli_{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();
        let fmt_file = tmp.join("messy.ahs");
        std::fs::write(&fmt_file, "fn add(a: Int, b: Int) -> Int:   \n\treturn a + b   \n\n\n").unwrap();

        // Dry run (stdout) leaves file untouched
        cmd_fmt(fmt_file.to_str().unwrap(), false).unwrap();
        let before = std::fs::read_to_string(&fmt_file).unwrap();
        assert!(before.contains('\t'));

        // --write overwrites in-place with canonical 4-space formatting
        cmd_fmt(fmt_file.to_str().unwrap(), true).unwrap();
        let after = std::fs::read_to_string(&fmt_file).unwrap();
        assert_eq!(after, "fn add(a: Int, b: Int) -> Int:\n    return a + b\n");

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
