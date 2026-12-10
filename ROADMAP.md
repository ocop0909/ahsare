# Ahsare Roadmap (v3.0.0 — Future)

> **Türkçe Özet:** Bu yol haritası; `v3.0.0` sürümüne kadar tamamlanan ve gerçek donanımda doğrulanan tüm yetenekleri, mevcut açık sınırları ve sıradaki hedefleri şeffaf biçimde sunar.

---

## 1. Shipped & Verified in v3.0.0 (Tamamlanan ve Doğrulananlar)
- **Real `wgpu` WebGPU WGSL Compute + NVIDIA CUDA `.cu` (`ahsare-gpu`):** Verified two-pass WGSL 1.58-bit FFN execution on **NVIDIA GeForce RTX 3050 Ti (Vulkan)** in **`128 µs`** (`cosine_sim_vs_cpu = 1.000000`), plus SRAM `__shared__` CUDA `.cu` emitter.
- **Hugging Face `.safetensors` Reader & 1.58-Bit Quantizer (`ahsare-safetensors`):** Pure-Rust `F32`/`BF16`/`F16` parser, writer, and `BitMat158` quantizer achieving **`16.00x` RAM reduction vs FP32**.
- **AI-Agent MCP `stdio` JSON-RPC 2.0 Server (`ahsare-mcp`):** Exposes `ahsare_verify_kernel`, `ahsare_compile_kernel` (`c99`/`wgsl`/`cuda`), `ahsare_benchmark_matrix`, and `ahsare_quantize_safetensors`.
- **AVX2 (`vpshufb`) & ARM64 NEON (`vqtbl1q_s8`) T-MAC SIMD (`ahsare-matrix`, `ahsare-ai-dsl`):** `BitMat158` runs **`3.03x` faster** (`6,185 µs` vs `18,765 µs`, `cos_sim = 0.999872`) and Bare-Metal `-O3 -march=native` C99 runs **`3.62x` faster** (`5,445 µs` vs `19,693 µs`) at `16.00x` lower memory.
- **Token-Minimal AI-DSL (`92.91%` savings, `67` vs `945` tokens), Symbolic Shape Prover, `0.082 ms` Cranelift JIT, SMT/CEGIS, Wasm 1.0, LLVM IR, Bilingual TR/EN Core Language, & `Ahsare Studio`.**
- **29 Crates, 240 Passing Unit Tests (`RUSTFLAGS="-D warnings"`), Cross-OS CI Fixes, Prebuilt Release Packaging & Enterprise `.github/` Governance.**

---

## 2. Known Limitations (Honest Scope / Bilinen Kısıtlamalar)
- **CUDA Runtime Binding:** CUDA `.cu` output targets external `nvcc` builds cleanly rather than linking `libcuda`/`nvrtc` dynamically inside the Rust binary; live portable GPU dispatch uses `wgpu` WGSL.
- **Model Formats:** `.safetensors` (`F32`/`BF16`/`F16`) is supported directly; **GGUF** (`Q4_K`/`IQ2`) weight import and multi-layer Transformer KV-cache decoding are queued next.
- **Token Telemetry:** Built-in CLI counts use a deterministic regex/subword heuristic (`scripts/bench_pytorch.py` supports optional external `torch` & `tiktoken` checks).
- **Reference Crates:** P2P gossip, CRDTs, R1CS enclave proofs, and Quantum state-vector simulation operate as local CPU reference implementations.

---

## 3. Next Milestones (v3.1+)
- **v3.1 — GGUF Loader & End-to-End Multi-Layer Transformer Inference:** Run a full tiny Llama/BitNet model forward pass with KV-cache and external PyTorch logit parity check.
- **v3.2 — AVX-512 VNNI & Apple Silicon M-Series T-MAC Tuning:** Expand hardware CI benchmarks across Intel AVX-512 and Apple Metal/NEON.
- **v3.3 — Optional `tiktoken-rs` Feature Flag & Studio Live WGSL Preview:** Real BPE telemetry inside CLI and live WGSL compute shader pane inside `ahsare-studio`.
- **v4.0 — Self-Hosted Ahsare Compiler Bootstrap.**
