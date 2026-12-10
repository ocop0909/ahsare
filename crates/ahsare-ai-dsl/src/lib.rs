//! Ahsare v2.0 Token-Saving AI-DSL parser, compile-time symbolic shape proof
//! engine, subword token savings analyzer, and bare-metal `-O3 -march=native`
//! C99/SIMD compiler.

pub mod codegen;
pub mod parser;
pub mod proof;
pub mod tokens;

pub use codegen::{
    compile_and_run_bare_metal, compile_and_run_bare_metal_iters, emit_bare_metal_c,
    BareMetalRunReport,
};
pub use parser::{
    parse_ai_kernel, AiKernel, KernelParam, MatrixDType, PipeOp, SymbolicShape,
};
pub use proof::{verify_shapes, ShapeProof};
pub use tokens::{compare_tokens, count_llm_tokens, TokenSavingsReport};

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

/// Ultra-minimal 3-line Ahsare v2.0 zero-alloc tiled ternary FFN kernel.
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
    /// Native `clang` compilation or compiled-binary execution failure.
    #[error("clang failed: {0}")]
    ClangFailed(String),
    /// Underlying filesystem or process I/O error.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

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
                    activation: Some("silu".into()),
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
        let c_code = emit_bare_metal_c(&kernel);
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
                PipeOp::Activation("silu".into()),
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
        let c_code = emit_bare_metal_c(&kernel);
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
        let c_code = emit_bare_metal_c(&kernel);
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
}
