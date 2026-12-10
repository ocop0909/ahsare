//! Ahsare AI-DSL parser, compile-time symbolic shape proof
//! engine, subword token savings analyzer, and bare-metal `-O3 -march=native`
//! C99/SIMD compiler.

pub mod codegen;
pub mod ir;
pub mod parser;
pub mod proof;
pub mod reference;
pub mod tokens;

pub use codegen::{
    compile_and_capture_bare_metal_outputs, compile_and_run_bare_metal,
    compile_and_run_bare_metal_iters, deterministic_test_inputs, emit_bare_metal_c,
    BareMetalRunReport,
};
pub use ir::{lower_to_ir, IrOp, TensorIr};
pub use parser::{
    parse_ai_kernel, Activation, AiKernel, KernelParam, MatrixDType, PipeOp, SymbolicShape,
};
pub use proof::{is_literal_dim, validate_signature, verify_shapes, ShapeProof};
pub use reference::{compute_error_metrics, eval_ir_reference, NumericalErrorMetrics};
pub use tokens::{
    compare_tokens, count_llm_tokens, TokenSavingsReport, PYTORCH_HIGHLEVEL_FFN_REF,
};

/// Realistic PyTorch + Triton zero-alloc tiled RMSNorm + 2-bit packed ternary FFN reference.
pub const PYTORCH_FFN_REF: &str = r#"import torch
import torch.nn as nn
import torch.nn.functional as F
import triton
import triton.language as tl


@triton.jit
def tiled_rmsnorm_ternary_kernel(
    x_ptr, w1_ptr, out_ptr, stride_xb, stride_w1k,
    B, D: tl.constexpr, H: tl.constexpr, TILE: tl.constexpr, eps: tl.constexpr
):
    row = tl.program_id(0)
    col_block = tl.program_id(1)
    offs_d = tl.arange(0, TILE)
    var = tl.zeros([TILE], dtype=tl.float32)
    for k in range(0, D, TILE):
        mask = (k + offs_d) < D
        x_val = tl.load(x_ptr + row * stride_xb + k + offs_d, mask=mask, other=0.0).to(tl.float32)
        var += x_val * x_val
    inv_rms = tl.rsqrt(tl.sum(var, axis=0) / D + eps)
    acc = tl.zeros([TILE], dtype=tl.float32)
    offs_h = col_block * TILE + tl.arange(0, TILE)
    for k in range(0, D):
        x_norm = tl.load(x_ptr + row * stride_xb + k).to(tl.float32) * inv_rms
        packed = tl.load(w1_ptr + k * stride_w1k + (offs_h // 4), mask=offs_h < H, other=0)
        shift = (offs_h % 4) * 2
        code = (packed >> shift) & 0x03
        w_val = tl.where(code == 1, 1.0, tl.where(code == 2, -1.0, 0.0))
        acc += x_norm * w_val
    silu_out = acc * tl.sigmoid(acc)
    tl.store(out_ptr + row * H + offs_h, silu_out.to(tl.float16), mask=offs_h < H)


class TernaryPackedFFN(nn.Module):
    def __init__(self, dim: int, hidden_dim: int, tile_size: int = 64, eps: float = 1e-6):
        super().__init__()
        if dim <= 0 or hidden_dim <= 0 or tile_size <= 0:
            raise ValueError("Dimensions and tile_size must be strictly positive")
        if hidden_dim % 4 != 0 or dim % 4 != 0:
            raise ValueError("Dimensions must be divisible by 4 for 2-bit ternary packing")
        self.dim = dim
        self.hidden_dim = hidden_dim
        self.tile_size = tile_size
        self.eps = eps
        self.register_buffer("w1_packed", torch.empty((dim, hidden_dim // 4), dtype=torch.uint8))
        self.register_buffer("w2_packed", torch.empty((hidden_dim, dim // 4), dtype=torch.uint8))

    def unpack_ternary(self, packed: torch.Tensor, cols: int) -> torch.Tensor:
        shifts = torch.arange(0, 8, 2, device=packed.device, dtype=torch.uint8)
        codes = (packed.unsqueeze(-1) >> shifts) & 0x03
        unpacked = torch.where(codes == 1, 1.0, torch.where(codes == 2, -1.0, 0.0))
        return unpacked.reshape(packed.shape[0], cols).to(torch.float16)

    def forward(self, x: torch.Tensor) -> torch.Tensor:
        assert x.ndim == 2 and x.shape[1] == self.dim, f"Expected [B, {self.dim}], got {tuple(x.shape)}"
        assert x.dtype == torch.float16, f"Expected float16 input, got {x.dtype}"
        rms = torch.rsqrt(x.float().pow(2).mean(dim=-1, keepdim=True) + self.eps)
        x_norm = (x.float() * rms).to(torch.float16)
        w1 = self.unpack_ternary(self.w1_packed, self.hidden_dim)
        h = F.silu(torch.matmul(x_norm, w1))
        w2 = self.unpack_ternary(self.w2_packed, self.dim)
        return torch.matmul(h, w2)
"#;

/// Minimal 3-line zero-alloc tiled ternary FFN kernel in the Ahsare AI-DSL.
pub const AHSARE_FFN_V2: &str = "\
@bare @noalloc @tile(64)
fn ffn[B,D,H](x:f16[B,D], w1:t158[D,H], w2:t158[H,D]) -> f16[B,D]:
    rms(x) |> (w1 ⊕ silu) |> w2";

/// Errors returned during AI-DSL parsing, shape verification, and bare-metal compilation.
#[derive(Debug, thiserror::Error)]
pub enum AiDslError {
    /// Lexical or syntactic error while parsing an AI-DSL kernel.
    #[error("parse error: {0}")]
    ParseError(String),
    /// Compile-time symbolic shape verification failure.
    #[error("shape mismatch at {step}: expected {expected}, found {found}")]
    ShapeMismatch {
        /// Pipeline stage where the mismatch occurred.
        step: String,
        /// Expected symbolic shape constraint.
        expected: String,
        /// Actual symbolic shape encountered.
        found: String,
    },
    /// Kernel signature is inconsistent (undeclared or duplicate dimensions or parameters).
    #[error("invalid kernel signature: {0}")]
    InvalidSignature(String),
    /// Unsupported activation identifier encountered during parsing or lowering.
    #[error("unsupported activation: `{0}`")]
    UnsupportedActivation(String),
    /// Unsupported pipeline operation or projection count during IR lowering.
    #[error("unsupported operation: {0}")]
    UnsupportedOperation(String),
    /// Unsupported `@tile(N)` cache tile size.
    #[error("unsupported @tile size {0} (expected one of 16, 32, 64, 128, 256)")]
    UnsupportedTileSize(usize),
    /// Native `clang` compilation or compiled-binary execution failure.
    #[error("clang failed: {0}")]
    ClangFailed(String),
    /// Underlying filesystem or process I/O error.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

#[cfg(test)]
mod fuzz_tests;

#[cfg(test)]
mod semantic_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_verify_ahsare_ffn_v2() {
        let kernel = parse_ai_kernel(AHSARE_FFN_V2).expect("AHSARE_FFN_V2 should parse");
        assert_eq!(kernel.name, "ffn");
        assert!(kernel.bare);
        assert!(kernel.noalloc);
        assert_eq!(kernel.tile_size, 64);
        assert_eq!(kernel.symbolic_dims, vec!["B", "D", "H"]);
        assert_eq!(kernel.params.len(), 3);
        assert_eq!(kernel.return_dtype, MatrixDType::F16);
        assert_eq!(kernel.return_shape.dims, vec!["B", "D"]);
        assert_eq!(
            kernel.pipeline,
            vec![
                PipeOp::RmsNorm("x".into()),
                PipeOp::MatMulAct {
                    weight: "w1".into(),
                    ternary_add_only: true,
                    activation: Some(Activation::Silu),
                },
                PipeOp::MatMul {
                    weight: "w2".into(),
                    ternary_add_only: true,
                },
            ]
        );

        let proof = verify_shapes(&kernel).expect("shape proof should succeed");
        assert!(proof.verified);
        assert_eq!(proof.steps.len(), 4);
    }

    #[test]
    fn ascii_fused_operator_plus_caret_parses_identically() {
        let ascii_src = "\
@bare @noalloc @tile(64)
fn ffn[B,D,H](x:f16[B,D], w1:t158[D,H], w2:t158[H,D]) -> f16[B,D]:
    rms(x) |> (w1 +^ silu) |> w2";
        let unicode_k = parse_ai_kernel(AHSARE_FFN_V2).unwrap();
        let ascii_k = parse_ai_kernel(ascii_src).unwrap();
        assert_eq!(unicode_k.kernel_hash, ascii_k.kernel_hash);
    }

    #[test]
    fn shape_mismatch_detected_for_bad_w2_dims() {
        let bad_src = "\
@bare @noalloc @tile(64)
fn ffn[B,D,H](x:f16[B,D], w1:t158[D,H], w2:t158[D,D]) -> f16[B,D]:
    rms(x) |> (w1 ⊕ silu) |> w2";
        let kernel = parse_ai_kernel(bad_src).expect("syntax is valid");
        let err = verify_shapes(&kernel).expect_err("w2[D,D] must fail shape check");
        match err {
            AiDslError::ShapeMismatch {
                step,
                expected,
                found,
            } => {
                assert!(step.contains("w2"));
                assert!(expected.contains("[B,H] @ [H,?]"));
                assert!(found.contains("[D,D]"));
            }
            other => panic!("expected ShapeMismatch, got {other:?}"),
        }
    }

    #[test]
    fn shape_mismatch_detected_on_return_shape() {
        let bad_ret = "\
@bare @noalloc @tile(64)
fn ffn[B,D,H](x:f16[B,D], w1:t158[D,H], w2:t158[H,D]) -> f16[B,H]:
    rms(x) |> (w1 ⊕ silu) |> w2";
        let kernel = parse_ai_kernel(bad_ret).unwrap();
        let err = verify_shapes(&kernel).unwrap_err();
        assert!(matches!(
            err,
            AiDslError::ShapeMismatch { ref step, .. } if step == "return"
        ));
    }

    #[test]
    fn token_savings_exceeds_75_percent() {
        let report = compare_tokens(PYTORCH_FFN_REF, AHSARE_FFN_V2);
        assert!(
            report.pytorch_tokens >= 150,
            "expected >=150 PyTorch tokens, got {}",
            report.pytorch_tokens
        );
        assert!(
            report.savings_percent >= 75.0,
            "expected >=75% token savings, got {:.2}% (pytorch={}, ahsare={})",
            report.savings_percent,
            report.pytorch_tokens,
            report.ahsare_tokens
        );
    }

    #[test]
    fn bare_metal_compile_and_run_ffn_v2() {
        let kernel = parse_ai_kernel(AHSARE_FFN_V2).unwrap();
        let c_code = emit_bare_metal_c(&kernel).unwrap();
        assert!(c_code.contains(env!("CARGO_PKG_VERSION")));
        assert!(!c_code.contains("malloc("));
        assert!(!c_code.contains("free("));
        assert!(c_code.contains("restrict"));

        let out_path = std::env::temp_dir().join(format!(
            "ahsare_ffn_v2_test_{}",
            std::process::id()
        ));
        let report = compile_and_run_bare_metal(&kernel, 8, 256, 512, &out_path)
            .expect("clang bare-metal compile and run should succeed");

        assert!(report.binary_size_bytes > 0);
        assert!(report.c_bytes > 0);
        assert!(report.checksum.is_finite() && report.checksum != 0.0);
        assert!(
            report.elapsed_us < 1_000_000,
            "expected sub-second execution, got {} us",
            report.elapsed_us
        );

        #[cfg(target_os = "linux")]
        {
            let bytes = std::fs::read(&report.output_path).expect("ELF binary readable");
            assert!(
                bytes.starts_with(b"\x7fELF"),
                "expected ELF magic header on Linux"
            );
        }

        let _ = std::fs::remove_file(&report.output_path);
    }

    #[test]
    fn unfused_plain_weight_and_activation_pipeline_parses_and_verifies() {
        let src = "\
@bare @noalloc @tile(32)
fn mlp[B,D,H](x:f32[B,D], w1:t158[D,H], w2:sp24[H,D]) -> f32[B,D]:
    rms(x) |> w1 |> silu |> w2";
        let kernel = parse_ai_kernel(src).unwrap();
        assert_eq!(kernel.tile_size, 32);
        assert_eq!(
            kernel.pipeline,
            vec![
                PipeOp::RmsNorm("x".into()),
                PipeOp::MatMul {
                    weight: "w1".into(),
                    ternary_add_only: true,
                },
                PipeOp::Activation(Activation::Silu),
                PipeOp::MatMul {
                    weight: "w2".into(),
                    ternary_add_only: false,
                },
            ]
        );
        let proof = verify_shapes(&kernel).unwrap();
        assert!(proof.verified);
        assert_eq!(proof.steps.len(), 5);
    }

    #[test]
    fn parser_rejects_malformed_inputs() {
        assert!(matches!(
            parse_ai_kernel(""),
            Err(AiDslError::ParseError(_))
        ));
        assert!(matches!(
            parse_ai_kernel("@tile(0)\nfn f[B,D](x:f16[B,D]) -> f16[B,D]: rms(x)"),
            Err(AiDslError::ParseError(_))
        ));
        assert!(matches!(
            parse_ai_kernel("fn f[B,D](x:badtype[B,D]) -> f16[B,D]: rms(x)"),
            Err(AiDslError::ParseError(_))
        ));
    }

    #[test]
    fn bare_metal_handles_non_multiple_of_4_dims() {
        let kernel = parse_ai_kernel(AHSARE_FFN_V2).unwrap();
        let out_path = std::env::temp_dir().join(format!(
            "ahsare_ffn_v2_odd_{}",
            std::process::id()
        ));
        let report = compile_and_run_bare_metal(&kernel, 3, 65, 130, &out_path).unwrap();
        assert!(report.binary_size_bytes > 0);
        assert!(report.checksum.is_finite());
        let _ = std::fs::remove_file(&report.output_path);
    }

    #[test]
    fn bare_metal_iters_runs_and_validates_iters() {
        let kernel = parse_ai_kernel(AHSARE_FFN_V2).unwrap();
        let c_code = emit_bare_metal_c(&kernel).unwrap();
        assert!(c_code.contains("#ifndef AHSARE_ITERS"));
        assert!(c_code.contains("_mm256_shuffle_epi8"));
        assert!(c_code.contains("vqtbl1q_s8"));
        assert!(c_code.contains("ahsare_tmac_block64"));
        assert!(c_code.contains("volatile double iter_sink = 0.0;"));

        let out_path = std::env::temp_dir().join(format!(
            "ahsare_ffn_v2_iters_{}",
            std::process::id()
        ));
        let single = compile_and_run_bare_metal(&kernel, 8, 256, 512, &out_path).unwrap();
        let multi =
            compile_and_run_bare_metal_iters(&kernel, 8, 256, 512, 25, &out_path).unwrap();
        assert!(multi.binary_size_bytes > 0);
        assert!(multi.checksum.is_finite() && multi.checksum != 0.0);
        assert!((single.checksum - multi.checksum).abs() < 1e-6);

        let err = compile_and_run_bare_metal_iters(&kernel, 8, 256, 512, 0, &out_path)
            .unwrap_err();
        assert!(matches!(err, AiDslError::ClangFailed(_)));

        let _ = std::fs::remove_file(&multi.output_path);
    }

    #[test]
    fn bare_metal_clang_zero_warnings_avx2_and_portable() {
        let kernel = parse_ai_kernel(AHSARE_FFN_V2).unwrap();
        let c_code = emit_bare_metal_c(&kernel).unwrap();
        let c_path = std::env::temp_dir().join(format!(
            "ahsare_ffn_werror_{}.c",
            std::process::id()
        ));
        let base_bin_path = std::env::temp_dir().join(format!(
            "ahsare_ffn_werror_bin_{}",
            std::process::id()
        ));
        #[cfg(windows)]
        let bin_path = base_bin_path.with_extension("exe");
        #[cfg(not(windows))]
        let bin_path = base_bin_path;
        std::fs::write(&c_path, &c_code).unwrap();

        let mut cmd_native = std::process::Command::new("clang");
        cmd_native.args([
            "-std=c99",
            "-O3",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-DAHSARE_BATCH=3",
            "-DAHSARE_DIM=65",
            "-DAHSARE_HIDDEN=130",
        ]);
        #[cfg(not(windows))]
        {
            cmd_native.arg("-march=native");
        }
        cmd_native.arg(&c_path).arg("-o").arg(&bin_path);
        #[cfg(not(windows))]
        {
            cmd_native.arg("-lm");
        }
        let status_native = cmd_native.output().unwrap();
        assert!(
            status_native.status.success(),
            "native clang -Werror failed: {}",
            String::from_utf8_lossy(&status_native.stderr)
        );

        #[cfg(target_arch = "x86_64")]
        {
            let mut cmd_portable = std::process::Command::new("clang");
            cmd_portable.args([
                "-std=c99",
                "-O3",
                "-mno-avx2",
                "-Wall",
                "-Wextra",
                "-Werror",
                "-DAHSARE_BATCH=3",
                "-DAHSARE_DIM=65",
                "-DAHSARE_HIDDEN=130",
            ]);
            cmd_portable.arg(&c_path).arg("-o").arg(&bin_path);
            #[cfg(not(windows))]
            {
                cmd_portable.arg("-lm");
            }
            let status_portable = cmd_portable.output().unwrap();
            assert!(
                status_portable.status.success(),
                "portable -mno-avx2 clang -Werror failed: {}",
                String::from_utf8_lossy(&status_portable.stderr)
            );
            let run_out = std::process::Command::new(&bin_path).output().unwrap();
            assert!(run_out.status.success());
        }

        let _ = std::fs::remove_file(&c_path);
        let _ = std::fs::remove_file(&bin_path);
    }

    #[test]
    fn unknown_activation_fails_with_unsupported_activation() {
        let bad_fused = "\
@bare @noalloc @tile(64)
fn ffn[B,D,H](x:f16[B,D], w1:t158[D,H], w2:t158[H,D]) -> f16[B,D]:
    rms(x) |> (w1 ⊕ mish) |> w2";
        let err = parse_ai_kernel(bad_fused).unwrap_err();
        assert!(matches!(
            err,
            AiDslError::UnsupportedActivation(ref act) if act == "mish"
        ));

        assert!(matches!(
            Activation::parse("bogus_act"),
            Err(AiDslError::UnsupportedActivation(ref s)) if s == "bogus_act"
        ));
        assert_eq!(Activation::parse("swish").unwrap(), Activation::Silu);
        assert_eq!(Activation::parse("none").unwrap(), Activation::Identity);
        assert_eq!(Activation::parse("softmax").unwrap(), Activation::Softmax);
    }

    #[test]
    fn invalid_tile_size_fails_with_unsupported_tile_size() {
        let bad_tile = "\
@bare @noalloc @tile(24)
fn ffn[B,D,H](x:f16[B,D], w1:t158[D,H], w2:t158[H,D]) -> f16[B,D]:
    rms(x) |> (w1 ⊕ silu) |> w2";
        let kernel = parse_ai_kernel(bad_tile).unwrap();
        let err = lower_to_ir(&kernel).unwrap_err();
        assert!(matches!(err, AiDslError::UnsupportedTileSize(24)));
        assert!(matches!(
            emit_bare_metal_c(&kernel),
            Err(AiDslError::UnsupportedTileSize(24))
        ));
    }

    #[test]
    fn more_than_two_projections_fails_with_unsupported_operation() {
        let three_projs = "\
@bare @noalloc @tile(64)
fn deep[B,D,H](x:f16[B,D], w1:t158[D,H], w2:t158[H,D], w3:t158[D,H]) -> f16[B,H]:
    rms(x) |> w1 |> w2 |> w3";
        let kernel = parse_ai_kernel(three_projs).unwrap();
        let err = lower_to_ir(&kernel).unwrap_err();
        assert!(matches!(err, AiDslError::UnsupportedOperation(_)));
        assert!(matches!(
            emit_bare_metal_c(&kernel),
            Err(AiDslError::UnsupportedOperation(_))
        ));

        let zero_projs = "\
@bare @noalloc @tile(64)
fn rms_only[B,D](x:f16[B,D]) -> f16[B,D]:
    rms(x)";
        let kernel_zero = parse_ai_kernel(zero_projs).unwrap();
        assert!(matches!(
            lower_to_ir(&kernel_zero),
            Err(AiDslError::UnsupportedOperation(_))
        ));
    }

    #[test]
    fn token_comparison_includes_honest_highlevel_pytorch() {
        let report = compare_tokens(PYTORCH_FFN_REF, AHSARE_FFN_V2);
        assert!(report.pytorch_highlevel_tokens > 0);
        assert!(report.pytorch_highlevel_tokens < report.pytorch_tokens);
        assert!(report.savings_vs_highlevel_percent.is_finite());
        assert!(report.savings_percent > report.savings_vs_highlevel_percent);
    }

    #[test]
    fn differential_parity_no_activation_identity() {
        let src = "\
@bare @noalloc @tile(64)
fn lin[B,D,H](x:f16[B,D], w1:t158[D,H], w2:t158[H,D]) -> f16[B,D]:
    rms(x) |> w1 |> w2";
        let kernel = parse_ai_kernel(src).unwrap();
        let ir = lower_to_ir(&kernel).unwrap();
        assert!(!ir.ops.iter().any(|op| matches!(op, IrOp::Activate(_))));

        let (batch, dim, hidden) = (4, 64, 128);
        let (x, w1, w2) = deterministic_test_inputs(batch, dim, hidden);
        let ref_out = eval_ir_reference(&ir, &x, batch, dim, hidden, &w1, Some(&w2)).unwrap();

        // Also ensure it is genuinely different from a SiLU-activated FFN (regression check for #02).
        let silu_kernel = parse_ai_kernel(AHSARE_FFN_V2).unwrap();
        let silu_ir = lower_to_ir(&silu_kernel).unwrap();
        let silu_ref = eval_ir_reference(&silu_ir, &x, batch, dim, hidden, &w1, Some(&w2)).unwrap();
        let diff_vs_silu = compute_error_metrics(&ref_out, &silu_ref);
        assert!(diff_vs_silu.max_abs_err > 0.1);

        let out_path = std::env::temp_dir().join(format!(
            "ahsare_diff_identity_{}",
            std::process::id()
        ));
        let (report, c_out) =
            compile_and_capture_bare_metal_outputs(&kernel, batch, dim, hidden, &out_path).unwrap();
        assert_eq!(c_out.len(), batch * dim);
        assert_eq!(c_out.len(), ref_out.len());
        let metrics = compute_error_metrics(&c_out, &ref_out);
        assert_eq!(metrics.nan_count, 0);
        assert_eq!(metrics.inf_count, 0);
        assert!(
            metrics.cosine_sim > 0.995,
            "identity cosine_sim too low: {:?}",
            metrics
        );
        assert!(
            metrics.rel_l2_err < 0.08,
            "identity rel_l2_err too high: {:?}",
            metrics
        );

        let _ = std::fs::remove_file(&report.output_path);
    }

    #[test]
    fn differential_parity_single_projection_softmax_full_hidden() {
        let src = "\
@bare @noalloc @tile(64)
fn proj_sm[B,D,H](x:f16[B,D], w1:t158[D,H]) -> f16[B,H]:
    rms(x) |> w1 |> softmax";
        let kernel = parse_ai_kernel(src).unwrap();
        let ir = lower_to_ir(&kernel).unwrap();
        assert_eq!(ir.projection_count, 1);

        let (batch, dim, hidden) = (4, 64, 150);
        let (x, w1, _w2) = deterministic_test_inputs(batch, dim, hidden);
        let ref_out = eval_ir_reference(&ir, &x, batch, dim, hidden, &w1, None).unwrap();
        assert_eq!(ref_out.len(), batch * hidden);

        let out_path = std::env::temp_dir().join(format!(
            "ahsare_diff_softmax_{}",
            std::process::id()
        ));
        let (report, c_out) =
            compile_and_capture_bare_metal_outputs(&kernel, batch, dim, hidden, &out_path).unwrap();
        // Regression check for #03: must produce all batch * hidden elements, NOT truncated to dim!
        assert_eq!(c_out.len(), batch * hidden);

        // Verify each softmax row sums to 1.0 and has all positive probabilities.
        for b in 0..batch {
            let row = &c_out[b * hidden..(b + 1) * hidden];
            assert!(row.iter().all(|&v| v.is_finite() && v > 0.0));
            let row_sum: f32 = row.iter().sum();
            assert!(
                (row_sum - 1.0).abs() < 1e-4,
                "row {b} softmax sum = {row_sum}"
            );
        }

        let metrics = compute_error_metrics(&c_out, &ref_out);
        assert_eq!(metrics.nan_count, 0);
        assert_eq!(metrics.inf_count, 0);
        assert!(
            metrics.cosine_sim > 0.995,
            "softmax cosine_sim too low: {:?}",
            metrics
        );
        assert!(
            metrics.rel_l2_err < 0.08,
            "softmax rel_l2_err too high: {:?}",
            metrics
        );

        let _ = std::fs::remove_file(&report.output_path);
    }

    #[test]
    fn differential_parity_two_activations_relu_and_sigmoid() {
        let src = "\
@bare @noalloc @tile(64)
fn two_act[B,D,H](x:f16[B,D], w1:t158[D,H], w2:t158[H,D]) -> f16[B,D]:
    rms(x) |> (w1 ⊕ relu) |> (w2 ⊕ sigmoid)";
        let kernel = parse_ai_kernel(src).unwrap();
        let ir = lower_to_ir(&kernel).unwrap();
        assert_eq!(
            ir.ops,
            vec![
                IrOp::RmsNorm { eps: 1e-6 },
                IrOp::MatMul {
                    weight_index: 0,
                    weight_name: "w1".into(),
                    ternary: true,
                    weight_dtype: MatrixDType::T158,
                    in_dim: "D".into(),
                    out_dim: "H".into(),
                },
                IrOp::Activate(Activation::Relu),
                IrOp::MatMul {
                    weight_index: 1,
                    weight_name: "w2".into(),
                    ternary: true,
                    weight_dtype: MatrixDType::T158,
                    in_dim: "H".into(),
                    out_dim: "D".into(),
                },
                IrOp::Activate(Activation::Sigmoid),
            ]
        );

        let (batch, dim, hidden) = (4, 64, 128);
        let (x, w1, w2) = deterministic_test_inputs(batch, dim, hidden);
        let ref_out = eval_ir_reference(&ir, &x, batch, dim, hidden, &w1, Some(&w2)).unwrap();

        let out_path = std::env::temp_dir().join(format!(
            "ahsare_diff_two_act_{}",
            std::process::id()
        ));
        let (report, c_out) =
            compile_and_capture_bare_metal_outputs(&kernel, batch, dim, hidden, &out_path).unwrap();
        assert_eq!(c_out.len(), batch * dim);
        assert!(c_out.iter().all(|&v| (0.0..=1.0).contains(&v)));

        let metrics = compute_error_metrics(&c_out, &ref_out);
        assert_eq!(metrics.nan_count, 0);
        assert_eq!(metrics.inf_count, 0);
        assert!(
            metrics.cosine_sim > 0.995,
            "two-act cosine_sim too low: {:?}",
            metrics
        );
        assert!(
            metrics.rel_l2_err < 0.08,
            "two-act rel_l2_err too high: {:?}",
            metrics
        );

        let _ = std::fs::remove_file(&report.output_path);
    }

    #[test]
    fn multiple_tile_sizes_compile_and_produce_identical_outputs() {
        let (batch, dim, hidden) = (4, 65, 130);
        let mut baseline: Option<Vec<f32>> = None;

        for tile in [16usize, 32, 64, 128, 256] {
            let src = format!(
                "@bare @noalloc @tile({tile})\n\
                 fn ffn[B,D,H](x:f16[B,D], w1:t158[D,H], w2:t158[H,D]) -> f16[B,D]:\n\
                     rms(x) |> (w1 ⊕ silu) |> w2"
            );
            let kernel = parse_ai_kernel(&src).unwrap();
            let c_code = emit_bare_metal_c(&kernel).unwrap();
            assert!(c_code.contains(&format!("#define AHSARE_TILE {tile}")));

            let out_path = std::env::temp_dir().join(format!(
                "ahsare_tile_{tile}_{}",
                std::process::id()
            ));
            let (report, outputs) =
                compile_and_capture_bare_metal_outputs(&kernel, batch, dim, hidden, &out_path)
                    .unwrap();
            let _ = std::fs::remove_file(&report.output_path);

            match &baseline {
                None => baseline = Some(outputs),
                Some(base) => {
                    assert_eq!(base.len(), outputs.len());
                    for (idx, (a, b)) in base.iter().zip(outputs.iter()).enumerate() {
                        assert_eq!(
                            a, b,
                            "tile({tile}) output mismatch at index {idx}: {a} vs {b}"
                        );
                    }
                }
            }
        }
    }
}
