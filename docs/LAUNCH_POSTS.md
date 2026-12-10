# Ahsare `0.2.1-alpha` Honest Community Announcements

> **Not:** Tüm teknik denetim düzeltmeleri (`0.2.1-alpha`) sonrası tamamen dürüst, ölçülmüş sınırları ve kanıtlanmış verileri içeren paylaşım taslaklarıdır.

---

## 1. Hacker News (`Show HN`)

**Title:** `Show HN: Ahsare (0.2.1-alpha) – General-purpose lang with units, C99 -g AOT & 2-bit SIMD/WebGPU`

**Body:**
Hi HN! Earlier we received candid technical audit criticism on a bloated prototype (silent activation fallbacks, recomputing WGSL loops, quantize returning stats without writing a model file, unbounded MCP allocations, and hand-rolled JSON). We fixed all 20 findings in `0.2.1-alpha` across **8 auditable Rust crates (`Apache-2.0`, `105` passing tests under `-D warnings`)**:

- **General-Purpose Core (`ahsare-lang`):** Bilingual EN/TR indented syntax with `model` records, `serde_json`-backed JSON, compile-time physical/financial units (`Meter`, `Second`, `USD`), `secret(...)` leak prevention, rustc-style diagnostics, call-stack/µs `trace`, `fmt`, REPL, and native `clang -std=c99 -O3 -g` AOT compilation (`#line` source directives).
- **Semantically Checked Tensor Compiler (`ahsare-ai-dsl`, `ahsare-gpu`):** Replaced silent string fallbacks with a typed `Activation` enum (`Identity`, `Relu`, `Silu`, `Gelu`, `Tanh`, `Sigmoid`, row-wise `Softmax`) and sequential `TensorIr` checked against a reference interpreter (`eval_ir_reference`). Fixed WGSL emission to real two-pass `O(2*B*D*H)` compute executed directly in `gpu-bench` (`20` warmup + `50` timed dispatches: `p50=120 µs`, `MAE=1.6e-5`, `MaxAbsErr=1.3e-4`, `CosSim=1.000000` on RTX 3050 Ti Vulkan).
- **2-Bit Ternary SIMD & Persistent `.ahsq` Quantizer (`ahsare-matrix`, `ahsare-safetensors`):** `BitMat158` (`AVX2 vpshufb` / `ARM NEON`) hits `6,036 µs` (`2.95x` vs dense FP32 `17,827 µs`, `T-MAC vs Ternary CosSim=0.999841`) with `65,544 B` weight memory (`16x` vs FP32, `8x` vs FP16). `ahsare quantize` now writes verified `.ahsq` archives preserving 1D norms/biases verbatim (`ahsare inspect`).
- **Security & Supply Chain:** Bounded `McpLimits` + canonical `AHSARE_MCP_ROOT` sandboxing in `ahsare-mcp`; `.sha256` verification in `scripts/install.sh`.

**Transparent Scope (What does NOT exist yet):**
- No package registry, database drivers, or web UI framework.
- Single-layer benchmarks & synthetic/demo weights (no multi-layer Llama KV-cache perplexity suite yet).
- CUDA `.cu` codegen emits source for external `nvcc` rather than embedding `nvrtc`.

Repo: https://github.com/ocop0909/ahsare

---

## 2. Reddit (`r/ProgrammingLanguages` / `r/rust`)

**Title:** `Ahsare 0.2.1-alpha: Addressing a 20-point compiler/security audit (typed TensorIr, Softmax, two-pass WGSL, .ahsq models & bounded MCP)`

**Body:**
We recently got a thorough 20-point technical critique of **Ahsare** pointing out silent backend divergences, an `O(BD²H)` WGSL recomputation bug, quantize not writing an output file, and unbounded MCP memory allocations. In **`0.2.1-alpha`** (8 Rust crates, `105` unit tests passing with `-D warnings`), we fixed every single finding:

- **Compiler & Backend Equivalence:** Typed `Activation` enum (`Identity` default when omitted, real row-wise `Softmax`, preserved multi-activations), sequential `TensorIr`, fixed single-projection `AHSARE_HIDDEN` output buffers, active `@tile` blocking, and `eval_ir_reference` differential parity tests across C99 and Vulkan WGSL (`MAE=1.6e-5`, `p50=120 µs`).
- **Persistent `.ahsq` Quantization (`ahsare-safetensors`):** Overlapping-offset checks, `Option<f64>` metrics (`None` when 0 layers quantized), sequential `estimated_peak_ram_bytes`, preserved non-2D tensors, group-wise absmean scaling, and `quantize` + `inspect` CLI workflow.
- **Hardened MCP & Supply Chain:** `checked_mul` OOM guards (`MAX_TENSOR_ELEMENTS = 16_777_216`), canonical `AHSARE_MCP_ROOT` sandboxing, strict benchmark error propagation, dual Triton + concise-PyTorch token comparison, and `.sha256` verified installs.

Repo: https://github.com/ocop0909/ahsare
