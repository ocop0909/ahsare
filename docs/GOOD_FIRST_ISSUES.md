# Ahsare Good First Issues

> **Important:** This document outlines 7 ready-to-copy GitHub Issue templates for contributors looking to jump into the Ahsare workspace.

---

## Issue 1: AVX2 (`vpshufb`) 1.58-Bit Ternary Matmul Kernel in `ahsare-matrix`

- **Labels:** `good first issue`, `performance`, `SIMD`, `ahsare-matrix`
- **Target Crate / Files:** `crates/ahsare-matrix/src/ternary.rs`
- **Background:** Ahsare's `BitMat158` currently uses scalar unpacking for ternary (`-1, 0, 1`) weights packed 4-to-a-byte (2 bits per weight). On x86_64 CPUs supporting AVX2, we can accelerate packed ternary matrix multiplication significantly using the `vpshufb` instruction (table lookup) to unpack and accumulate vector dot products in parallel.
- **Acceptance Criteria:**
  1. Implement an AVX2-accelerated ternary matmul routine in `crates/ahsare-matrix/src/ternary.rs` guarded by `#[target_feature(enable = "avx2")]`.
  2. Provide fallback scalar execution for non-AVX2 x86_64 targets.
  3. Add comprehensive unit tests verifying bit-exact parity between scalar and AVX2 implementations across various matrix dimensions.
  4. Ensure `cargo test -p ahsare-matrix` passes with zero warnings (`RUSTFLAGS="-D warnings"`).

---

## Issue 2: ARM64 NEON (`vtbl`) 1.58-Bit Ternary Matmul Kernel in `ahsare-matrix`

- **Labels:** `good first issue`, `performance`, `ARM64`, `SIMD`, `ahsare-matrix`
- **Target Crate / Files:** `crates/ahsare-matrix/src/ternary.rs`
- **Background:** To ensure cross-platform high performance on Apple Silicon and ARM64 servers, we need a native NEON implementation of packed 1.58-bit ternary matrix multiplication using `vtbl` / table lookup instructions.
- **Acceptance Criteria:**
  1. Implement an ARM64 NEON accelerated ternary matmul routine in `crates/ahsare-matrix/src/ternary.rs` using `core::arch::aarch64::*`.
  2. Provide fallback scalar execution for non-NEON targets.
  3. Add unit tests and benchmark integration.
  4. Pass `cargo test -p ahsare-matrix` with zero warnings.

---

## Issue 3: Optional `tiktoken-rs` BPE Tokenizer Validation Benchmark in `ahsare-ai-dsl` / `ahsare-bench`

- **Labels:** `good first issue`, `benchmarks`, `tokenization`, `ahsare-ai-dsl`
- **Target Crate / Files:** `crates/ahsare-ai-dsl/src/tokens.rs`, `crates/ahsare-bench/src/lib.rs`
- **Background:** Ahsare currently estimates subword token savings using a robust regex/subword heuristic. Adding an optional cargo feature `tiktoken-rs` allows exact byte-accurate validation against OpenAI/LLaMA BPE tokenizers during benchmarking.
- **Acceptance Criteria:**
  1. Add an optional dependency `tiktoken-rs` under a cargo feature flag `bpe-validate` in `crates/ahsare-ai-dsl/Cargo.toml` and `crates/ahsare-bench/Cargo.toml`.
  2. Implement an optional exact BPE tokenizer validation function in `crates/ahsare-ai-dsl/src/tokens.rs`.
  3. Update `cargo run --release -p ahsare-cli -- bench` to report exact BPE token counts when `--features bpe-validate` is enabled.
  4. Pass workspace tests with zero warnings.

---

## Issue 4: WGSL WebGPU Compute Shader Emitter in `ahsare-ai-dsl`

- **Labels:** `good first issue`, `GPU`, `WebGPU`, `WGSL`, `ahsare-ai-dsl`
- **Target Crate / Files:** `crates/ahsare-ai-dsl/src/codegen.rs`
- **Background:** Ahsare's AI-DSL currently compiles kernels to bare-metal C99 and Cranelift JIT. To support browser execution and GPU acceleration via `wgpu`, we need a WGSL compute shader code generator that lowers parsed AI-DSL kernels into valid WebGPU compute shaders.
- **Acceptance Criteria:**
  1. Implement `emit_wgsl_compute(kernel: &AiKernel) -> String` in `crates/ahsare-ai-dsl/src/codegen.rs`.
  2. Generate correct WGSL workgroup bindings for `@tile(N)` tensor operations (RMSNorm + ternary matmul).
  3. Add unit tests verifying generated WGSL syntax and buffer layouts.
  4. Pass workspace tests with zero warnings.

---

## Issue 5: True IEEE-754 `f16`/`bf16` Activation & Scale Support in `ahsare-matrix` and Bare-Metal C Codegen

- **Labels:** `good first issue`, `datatypes`, `half-precision`, `ahsare-matrix`
- **Target Crate / Files:** `crates/ahsare-matrix/src/lib.rs`, `crates/ahsare-ai-dsl/src/codegen.rs`
- **Background:** AI-DSL kernel signatures support `f16[B,D]` and `bf16[B,D]` type annotations, but the current bare-metal C emitter casts calculations to `f32` for accumulation. We want to support true half-precision storage buffers and scale factors using `_Float16` or `uint16_t` bit manipulation where supported by the compiler.
- **Acceptance Criteria:**
  1. Update `crates/ahsare-matrix` buffer representations to support packed `f16` and `bf16` arrays.
  2. Update `crates/ahsare-ai-dsl/src/codegen.rs` to emit `_Float16` types in generated C code when `f16` is annotated.
  3. Add test cases verifying correct half-precision kernel compilation and execution.
  4. Pass workspace tests with zero warnings.

---

## Issue 6: Python PyTorch / NumPy Apples-to-Apples External Comparison Harness (`scripts/bench_pytorch.py`)

- **Labels:** `good first issue`, `benchmarks`, `Python`, `PyTorch`
- **Target Crate / Files:** `scripts/bench_pytorch.py`, `crates/ahsare-bench/src/lib.rs`
- **Background:** To provide airtight verification of Ahsare's performance claims against Python/PyTorch/Triton, we need a standalone Python benchmark script (`scripts/bench_pytorch.py`) that runs the exact same tensor shapes, ternary packing, and FFN RMSNorm sequence using PyTorch and outputs JSON timing statistics.
- **Acceptance Criteria:**
  1. Create `scripts/bench_pytorch.py` implementing `TernaryPackedFFN` benchmark with PyTorch/Triton.
  2. Add a runner integration in `ahsare-bench` or CLI to execute the Python script and compare latencies against Ahsare's bare C kernel.
  3. Document usage instructions in `CONTRIBUTING.md`.
  4. Verify script runs successfully on standard PyTorch installations.

---

## Issue 7: `ahsare-studio` Keyboard Shortcuts, Font/Theme Ergonomics & Sample Kernel Presets

- **Labels:** `good first issue`, `GUI`, `ahsare-studio`, `UX`
- **Target Crate / Files:** `crates/ahsare-studio/src/main.rs`, `crates/ahsare-studio/src/app.rs`
- **Background:** `ahsare-studio` provides a 120 FPS `eframe` + `wgpu` IDE for Ahsare. To improve developer ergonomics, we want to add standard keyboard shortcuts (e.g. `Ctrl+Enter` to compile/run current kernel, `Ctrl+S` to save AST), theme toggles (dark/light clean code projection), and a dropdown menu of sample AI-DSL kernel presets.
- **Acceptance Criteria:**
  1. Implement keyboard shortcut handling in `ahsare-studio` for quick compilation and saving.
  2. Add sample kernel preset selection dropdown in the studio UI sidebar.
  3. Ensure headless check mode (`--headless-check`) passes cleanly without opening a window display server.
  4. Pass workspace tests with zero warnings.
