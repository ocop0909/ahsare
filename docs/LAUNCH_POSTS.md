# Ahsare `0.3.0-alpha` Honest Community Announcements

> **Not:** `0.3.0-alpha` sürümüyle eklenen çok katmanlı Transformer çıkarımı, parçalı SafeTensors yükleyici, donanım profiler ve diferansiyel fuzz doğrulama verilerini içeren paylaşım taslaklarıdır.

---

## 1. Hacker News (`Show HN`)

**Title:** `Show HN: Ahsare (0.3.0-alpha) – General-purpose lang + 2-bit KV-cache Transformer`

**Body:**
Hi HN! Following a candid 20-point compiler & security audit that we fixed in `0.2.1-alpha`, **`0.3.0-alpha`** brings end-to-end multi-layer Transformer inference and sharded SafeTensors streaming to **Ahsare** (**8 auditable Rust crates, `Apache-2.0`, `120` tests passing with `-D warnings`**):

- **General-Purpose Core (`ahsare-lang`):** Bilingual EN/TR indented syntax with `model` records, `serde_json`-backed JSON, compile-time physical/financial units (`Meter`, `Second`, `USD`), `secret(...)` taint isolation, `clang -std=c99 -O3 -g` AOT with `#line` directives, `trace`, `fmt`, and REPL.
- **End-to-End Multi-Layer Transformer Inference (`ahsare infer`):** Real Llama-style decoder (**RoPE + Causal MHA + zero-realloc KV-Cache + SwiGLU MLP**) running on both **FP32 SafeTensors** and **mixed-precision `.ahsq` quantized checkpoints** (preserving `embed_tokens`, `lm_head`, and `norm` layers while quantizing attention/MLP projections to 2-bit `t158` AVX2/NEON T-MAC). On the 2-layer micro-Llama demo (`dim=64, hidden=128`): `462 KB -> 156 KB` (`2.96x`), `FP32 ppl=282.38` vs `.ahsq ppl=287.60`, `KL=0.002429`, `Top-5=100%`, `CosSim=0.9709`, `ttft=70 µs`, **`65,934 tok/s`**.
- **Sharded SafeTensors + Hardware Profiler:** Streaming shard-by-shard `model.safetensors.index.json` quantizer with path-traversal protection (`ahsare quantize`), plus `ahsare sysinfo` runtime SIMD/GPU profiler and two-pass `wgpu` WGSL execution (`p50=112 µs`, `MAE=1.6e-5` vs CPU on RTX 3050 Ti Vulkan).
- **Differential & Fuzz Verification:** 40 randomized `TensorIr` pipelines cross-checked against `eval_ir_reference` and `clang -O3` (`cosine_sim >= 0.999852`), plus 520+ mutated inputs across all parsers/decoders with zero panics.

**Transparent Scope (What does NOT exist yet):**
- No package registry, database drivers, or web UI framework.
- No `tokenizer.json` BPE or GGUF importer yet (`ahsare infer` currently operates over token IDs on micro/custom checkpoints).
- CUDA `.cu` codegen emits source for external `nvcc` rather than embedding `nvrtc`.

Repo: https://github.com/ocop0909/ahsare

---

## 2. Reddit (`r/ProgrammingLanguages` / `r/rust`)

**Title:** `Ahsare 0.3.0-alpha: End-to-end 2-bit KV-cache Transformer inference, sharded SafeTensors, sysinfo & differential fuzzing (8 Rust crates, 120 tests)`

**Body:**
Continuing from our clean 8-crate reboot and 20-point audit fixes, **Ahsare `0.3.0-alpha`** (`Apache-2.0`, `120` tests passing under `-D warnings`) adds:
- **Multi-Layer Llama Inference (`ahsare-safetensors`):** RMSNorm + RoPE + Causal MHA + pre-allocated `KvCache` + SwiGLU MLP running over FP32 `.safetensors` and mixed-precision `.ahsq` (`embed_tokens`/`lm_head`/`norm` preserved, projections 2-bit quantized via AVX2/NEON `BitMat158`). Reports Perplexity, KL-divergence, Top-1/Top-5 agreement, TTFT, and decode tok/s (`ahsare infer --demo`).
- **Sharded SafeTensors Streaming:** Parses `model.safetensors.index.json`, rejects path escapes, streams one shard at a time into `.ahsq`.
- **Hardware Profiler (`ahsare sysinfo`) & Differential Fuzzing:** Runtime SIMD/GPU/`clang` probe plus randomized 40-kernel `TensorIr` <-> C99 differential tests and 520+ crash-fuzz cases across `ahsare-lang`, `ahsare-ai-dsl`, and `ahsare-safetensors` with zero panics.

Repo: https://github.com/ocop0909/ahsare
