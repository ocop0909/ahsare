# Ahsare Roadmap (v2.2.0 — v3.0)

> **Türkçe Özet:** Bu yol haritası; Ahsare projesinin `v2.2.0` sürümünde doğrulanan yeteneklerini, açık kısıtlamalarını ve sonraki endüstriyel kilometre taşlarını (`v2.3–v3.0`) şeffaf biçimde özetler.

---

## 1. Shipped & Verified in v2.2.0 (Tamamlanan ve Doğrulananlar)
- **Real AVX2 (`vpshufb`) & ARM64 NEON (`vqtbl1q_s8`) T-MAC 1.58-Bit SIMD Engine (`ahsare-matrix`):** 64-column blocked K-pair nibble layout (`16.00x` RAM reduction vs FP32) with dynamic 7-bit activation LUTs delivering **`3.31x` speedup over AVX2-vectorized `DenseMatF32`** (`5,204 µs` vs `17,229 µs`, `cos_sim = 0.999872`).
- **T-MAC L1-Tiled `FusedFfnKernel` & Bare-Metal C99 (`ahsare-ai-dsl`):** Zero-heap-allocation `RMSNorm -> t158 -> SiLU -> t158` running **`2.62x` faster in Rust** (`7,363 µs`) and **`3.56x` faster in standalone `clang -O3 -march=native` C99** (`5,408 µs`, `28,744` B executable) vs unfused dense FP32 (`19,278 µs`).
- **Token-Minimal AI-DSL (`t158`, `sp24`, `lr`, `@bare @noalloc @tile(N)`):** 3-line neural operator pipelines reducing token overhead by **92.91%** (`67` vs `945` tokens) with compile-time symbolic shape verification (`ahsare-ai-dsl::proof`).
- **Enterprise GitHub Governance & CI (`.github/`, `SECURITY.md`, `CODE_OF_CONDUCT.md`):** YAML Issue/PR templates, Dependabot, zero-warning multi-OS CI (`RUSTFLAGS="-D warnings"`), automated benchmark CI verification, and external `scripts/bench_pytorch.py` helper.
- **Cranelift JIT (`0.047 ms` hot-patch), Pure-Rust SMT/CEGIS, Wasm 1.0, LLVM IR/Cross-Target Bundlers, Bilingual TR/EN Core Language, & `eframe` + `wgpu` Ahsare Studio.**

---

## 2. Known Limitations (Honest Scope / Bilinen Kısıtlamalar)
- **GPU Execution:** GPU compute codegen (WGSL WebGPU, Apple Metal, NVIDIA CUDA `.cu`) is not yet wired to execution — current benchmarks run on CPU (`AVX2` / `NEON` / Portable).
- **Token Comparison & External Baselines:** Built-in CLI benchmarks use a deterministic regex/subword heuristic (`scripts/bench_pytorch.py` provides optional external `torch` and `tiktoken` comparison).
- **Precision Annotations:** Bare-metal C emission accumulates/scales in `f32` (and T-MAC uses `int8` LUT activations) even when `f16` appears in the AI-DSL signature.
- **Model Weights & Reference Crates:** `SafeTensors`/`GGUF` real Hugging Face weight loaders and an MCP tool server for LLM agents are not yet shipped; P2P, CRDT, Quantum, and Enclave crates are local CPU reference engines.

---

## 3. Upcoming Milestones (v2.3 – v3.0)
- **v2.3 — Universal GPU Compute Backends (`WGSL` / `wgpu` + `CUDA .cu`):**
  - Run 3-line Ahsare kernels natively across Vulkan, Metal, DX12, and browsers via `wgpu` WGSL compute shaders, plus drop-in `.cu` source emission.
- **v2.4 — AI-Agent MCP Server (`ahsare-mcp`) & `SafeTensors` Loader:**
  - Expose Ahsare's shape prover, token/SRAM analyzer, and bare-metal compiler as an MCP tool for AI coding agents, plus load real quantized Llama/Qwen/BitNet layers with cosine accuracy checks.
- **v2.5 — Optional `tiktoken-rs` & True IEEE-754 `f16`/`bf16` Storage:**
  - Exact in-binary BPE token telemetry and half-precision packed activation/scale storage.
- **v3.0 — Distributed Enclave Mesh & Self-Hosted Bootstrap:**
  - Hardware-attested P2P compute and self-hosted Ahsare compiler running on `.ahsr` Merkle-DAG binaries.
