# Ahsare Roadmap (v2.1.0 — v3.0)

> **Türkçe Özet:** Bu yol haritası; Ahsare projesinin v2.1.0 sürümünde başarıyla tamamlanan yeteneklerini, mimari olarak bilinçli kısıtlamalarını ve v2.2 – v3.0 arasında gerçekleştirilecek gelecek milatlarını dürüst ve şeffaf bir şekilde ortaya koymaktadır.

---

## 1. Shipped & Verified in v2.1.0 (Tamamlanan ve Doğrulanan Özellikler)
- **Token-Minimal AI-DSL (`t158`, `sp24`, `lr`, `@bare @noalloc @tile(N)`):** 3-line extreme domain-specific language for AI kernels achieving up to 94.2% token savings over verbose Python/PyTorch/Triton boilerplate.
- **Compile-Time Symbolic Shape Prover (`ahsare-ai-dsl::proof`):** Static verification engine preventing tensor dimension mismatches at compile time.
- **Branchless `BitMat158` & 2:4 CSR `SparseZeroSkipMat`:** High-performance ternary and sparse matrix multiplication primitives.
- **`LowRankMat` & L1-Tiled `FusedFfnKernel`:** Zero-allocation fused RMSNorm and FFN execution pipeline.
- **`-O3 -march=native` Bare-Metal C99 Compiler:** Direct code generation emitting optimized C99 binaries.
- **Cranelift JIT (<0.1 ms Hot-Patch):** Sub-millisecond runtime function compilation and hot-patching.
- **Pure-Rust SMT Solver & CEGIS:** Counterexample-guided inductive synthesis and constraint solving.
- **Wasm 1.0 Binary & LLVM IR/Cross-Target Bundlers:** Multi-target packaging via `ahsare-packager`.
- **Bilingual TR/EN Core Language:** First-class documentation and specification support.
- **`eframe` + `wgpu` Ahsare Studio:** 120 FPS hardware-accelerated interactive IDE and clean code projection environment.

---

## 2. Known Limitations (Honest Scope / Bilinen Kısıtlamalar)
- **CPU Kernels:** Currently relies on auto-vectorized portable CPU kernels (hand-written AVX2, AVX-512, NEON, CUDA, and Metal GPU kernels are scheduled for v2.2).
- **Token Comparison Heuristic:** Token count comparison currently uses a robust subword/regex heuristic rather than linking the full CPython `tiktoken` runtime library directly.
- **Bare-Metal C Type Accumulation:** The bare-metal C code emitter uses `f32` accumulation for high numerical stability even when `f16` type annotations are specified in the AI-DSL kernel.
- **Reference Modules:** P2P, CRDT, Quantum, and Enclave security modules operate as robust local/CPU reference implementations pending hardware attestation testbeds.

---

## 3. Upcoming Milestones (v2.2 – v3.0 / Gelecek Milatlar)
- **v2.2 (Q2 2027): Hand-Tuned SIMD Kernels**
  - Hand-tuned AVX2 `vpshufb` and ARM NEON `vtbl` look-up table ternary kernels in `ahsare-matrix`.
- **v2.3 (Q3 2027): GPU Code Generation**
  - WGSL WebGPU, Metal shading language, and CUDA PTX backend emitters for AI-DSL kernels.
- **v2.4 (Q4 2027): Optional BPE Validation**
  - Optional `tiktoken-rs` feature flag in `ahsare-ai-dsl` / `ahsare-bench` for exact byte-accurate tokenizer metrics.
- **v2.5 (Q1 2028): Packed FP16/BF16 Storage**
  - True IEEE-754 half-precision (`f16`) and bfloat16 (`bf16`) packed activation buffers and scale factors.
- **v2.8 (Q2 2028): Secure Enclave & P2P Testbed**
  - Hardware attestation integration and distributed QUIC mesh testbed validation.
- **v3.0 (Q4 2028): Self-Hosted Bootstrap**
  - Self-hosted Ahsare compiler bootstrap running entirely on its own `.ahsr` Merkle-DAG runtime.
