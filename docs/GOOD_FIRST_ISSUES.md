# Ahsare Good First Issues

> **Important:** This document outlines 7 ready-to-copy GitHub Issue templates for contributors. Every crate and file named below exists in the current workspace (`0.4.0-alpha.10`, 9 crates). Run `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings` before opening a PR (see [CONTRIBUTING.md](../CONTRIBUTING.md)).

---

## Issue 1: Scalar-vs-NEON parity tests for the `BitMat158` T-MAC path

- **Labels:** `good first issue`, `testing`, `ARM64`, `SIMD`, `ahsare-matrix`
- **Target Crate / Files:** `crates/ahsare-matrix/src/bitmat.rs` (`tmac_block64_neon`), `crates/ahsare-matrix/src/audit_tests.rs`
- **Background:** `BitMat158` already has an AVX2 (`vpshufb`) path and a NEON (`vqtbl1q_s8`) path next to a portable lookup-table path. Local development happens on x86, so the NEON code is not exercised there. We want tests that compare the NEON result bit-exactly against the portable/scalar result, so a run on an ARM64 machine (or the macOS CI runner if it is arm64) actually covers it.
- **Acceptance Criteria:**
  1. Add `#[cfg(target_arch = "aarch64")]` tests that compare the NEON path with the portable path for many shapes (odd `K`, `N` not a multiple of 64, all-zero and all-one weights).
  2. Make sure the tests are skipped (not failing) on other architectures.
  3. `RUSTFLAGS="-D warnings" cargo test -p ahsare-matrix` passes.
  4. If you have no ARM64 hardware, say so in the PR; do not claim the NEON path was tested.

---

## Issue 2: Document and test the AVX2 fallback selection in `ahsare-matrix`

- **Labels:** `good first issue`, `documentation`, `testing`, `SIMD`, `ahsare-matrix`
- **Target Crate / Files:** `crates/ahsare-matrix/src/bitmat.rs`, `crates/ahsare-matrix/src/lib.rs`
- **Background:** The active SIMD backend is chosen at runtime (`ahsare sysinfo` and `ahsare bench` print it). The selection logic is easy to break silently.
- **Acceptance Criteria:**
  1. Add a unit test that forces the portable path and checks it matches the dispatching path on random packed weights.
  2. Add a short doc comment describing how the backend is selected.
  3. `RUSTFLAGS="-D warnings" cargo test -p ahsare-matrix` passes.

---

## Issue 3: Optional exact BPE token counts for the token comparison

- **Labels:** `good first issue`, `benchmarks`, `tokenization`, `ahsare-ai-dsl`
- **Target Crate / Files:** `crates/ahsare-ai-dsl/src/tokens.rs`, `crates/ahsare-ai-dsl/Cargo.toml`, `crates/ahsare-cli/src/bench.rs`
- **Background:** `count_llm_tokens` / `compare_tokens` in `tokens.rs` use a heuristic, and `ahsare bench` / `ahsare kernel-check` print two comparisons: the DSL is shorter than a low-level Triton/packing reference but longer than a concise high-level PyTorch FFN. An optional exact tokenizer would make these numbers less hand-wavy. (`scripts/bench_pytorch.py` already computes `tiktoken` counts outside the workspace.)
- **Acceptance Criteria:**
  1. Add an optional cargo feature (for example `bpe-validate`) that pulls a BPE tokenizer crate and exposes an exact count next to the heuristic one.
  2. The default build must not gain new dependencies.
  3. Both comparisons (low-level and high-level reference) must keep being reported; do not report only the favourable one.
  4. Workspace tests and clippy pass with warnings as errors.

---

## Issue 4: Support `f32` weights in the C99 generator (or improve the "unsupported" message)

- **Labels:** `good first issue`, `codegen`, `ahsare-ai-dsl`
- **Target Crate / Files:** `crates/ahsare-ai-dsl/src/codegen.rs`, `crates/ahsare-ai-dsl/src/semantic_tests.rs`, `examples/mlp_sparse.ahs`
- **Background:** The C99, WGSL and CUDA generators implement only packed ternary `t158` weights and 1-2 projections; `ahsare kernel-check examples/mlp_sparse.ahs` lists the other weight kinds as unsupported. Dense `f32` weights are the simplest next step for the C99 generator.
- **Acceptance Criteria:**
  1. Either implement dense `f32` projections in the C99 generator, with a differential test against `eval_ir_reference`, **or** (smaller scope) extend the unsupported-backend message and its tests so they say exactly which weight kind and projection count are unsupported.
  2. A kernel with `sp24` or `lr` weights must still be reported as unsupported, never silently compiled as ternary.
  3. Update the `kernel-check` backend list if the support changes.
  4. Workspace tests and clippy pass with warnings as errors.

---

## Issue 5: Real `nvcc` compile check for generated CUDA (opt-in test)

- **Labels:** `good first issue`, `GPU`, `CUDA`, `testing`, `ahsare-gpu`
- **Target Crate / Files:** `crates/ahsare-gpu/src/cuda.rs` (`emit_cuda_kernel`)
- **Background:** The CUDA emitter produces source only and is currently syntax-checked with clang's CUDA front end. It has never been compiled with `nvcc` or run on a GPU in this repository.
- **Acceptance Criteria:**
  1. Add a test that compiles the emitted `.cu` with `nvcc` **only when `nvcc` is found** on `PATH` (otherwise it prints a skip notice and passes).
  2. If you have a CUDA GPU, add an opt-in run that compares the output with the reference evaluator, and report the exact GPU and driver in the PR. Without hardware, do not claim it ran.
  3. Check that the `launch_ahsare_cuda_<name>` wrapper returns an `int` error code and test the error path.
  4. Workspace tests and clippy pass with warnings as errors.

---

## Issue 6: Make `scripts/bench_pytorch.py` match the `ahsare bench` flags

- **Labels:** `good first issue`, `benchmarks`, `Python`, `PyTorch`
- **Target Crate / Files:** `scripts/bench_pytorch.py`, `crates/ahsare-cli/src/bench.rs`
- **Background:** The script mirrors the default `ahsare bench` workload (`batch=8, dim=256, hidden=512`) with PyTorch on CPU. `ahsare bench` now accepts `--batch`, `--dim`, `--hidden`, `--rank` and `--iters`. For a fair comparison both tools must run the identical shape, thread setting and iteration count, and both must print the host machine.
- **Acceptance Criteria:**
  1. Make the script accept the same shape/iteration flags and print the CPU model and thread count.
  2. State in the output that the numbers are for one synthetic workload on one machine and do not transfer.
  3. Document how to run both side by side in [GETTING_STARTED.md](GETTING_STARTED.md).
  4. The script keeps exiting cleanly when `torch` / `tiktoken` are not installed.

---

## Issue 7: A small real-weights accuracy report for `ahsare quantize`

- **Labels:** `good first issue`, `quantization`, `evaluation`, `ahsare-safetensors`
- **Target Crate / Files:** `crates/ahsare-safetensors/src/ahsq.rs`, `crates/ahsare-cli/src/commands.rs`
- **Background:** `ahsare quantize` is post-training absmean ternarisation without calibration, and the demo metrics come from random weights, so they say nothing about real model quality. A per-tensor error report (cosine similarity, relative Frobenius error) on a user-supplied `.safetensors` file would make the real cost visible.
- **Acceptance Criteria:**
  1. Print per-tensor reconstruction error for the quantized 2-D float tensors, sorted worst-first.
  2. Make clear in the output that these are weight-space errors, not model accuracy.
  3. Add a unit test on a small synthetic file; all non-2-D and non-float tensors must stay preserved verbatim.
  4. Workspace tests and clippy pass with warnings as errors.
