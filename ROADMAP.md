# Ahsare Roadmap (`0.3.0-alpha` → `1.0`)

> **Türkçe Özet:** `0.3.0-alpha` sürümü uçtan uca çok katmanlı Transformer çıkarımı (`RoPE` + `KV-Cache` + `SwiGLU`, FP32 vs `.ahsq` Perplexity / KL-Divergence), parçalı Hugging Face `index.json` yükleyicisi, donanım profiler (`ahsare sysinfo`) ve deterministik diferansiyel/fuzz doğrulama paketini ekler.

---

## 1. Completed & Verified (`8 Crates`, `120 Tests`, `0 Warnings`)
- **Multi-Layer Transformer Inference Engine (`0.3.0-alpha`, `ahsare-safetensors`, `ahsare-cli`):** Real Llama-style decoder execution with RMSNorm, RoPE, Causal Multi-Head Attention, pre-allocated zero-realloc `KvCache`, and SwiGLU MLP running over both FP32 SafeTensors and persistent mixed-precision `.ahsq` checkpoints (`QuantizeOptions::llm_default()` preserves `embed_tokens`, `lm_head`, and `norm` layers while quantizing attention/MLP projections to `t158`). Evaluated via `ahsare infer --demo` (`2.96x` full-model compression, `FP32 ppl=282.38` vs `.ahsq ppl=287.60`, `KL=0.002429`, `Top-5=100%`, `65,934 tok/s`).
- **Sharded SafeTensors & Streaming Quantizer (`0.3.0-alpha`, `ahsare-safetensors`):** Parses `model.safetensors.index.json`, blocks path traversal (`SafeTensorError::PathTraversal`), streams one shard at a time, and packs into verified `.ahsq`.
- **Hardware-Aware System Profiler (`0.3.0-alpha`, `ahsare-cli`, `ahsare-gpu`):** `ahsare sysinfo` reports host OS/arch, logical cores, runtime SIMD (`AVX2 + FMA` / `AVX-512` / `NEON`), `wgpu` GPU adapter, C99 toolchain, and recommended `@tile`.
- **Differential Property & Crash-Fuzz Verification (`0.3.0-alpha`, `ahsare-ai-dsl`, `ahsare-lang`, `ahsare-safetensors`):** 40 randomized `TensorIr` pipelines checked against `eval_ir_reference` & `clang -O3` C99 (`cosine_sim >= 0.999852`, zero NaNs/Infs), plus 520+ mutated/corrupted inputs across AI-DSL, bilingual Ahsare syntax, SafeTensors, and `.ahsq` decoders with zero panics.
- **Compiler Correctness, Two-Pass WGSL, Bounded MCP & Supply Chain (`0.2.1-alpha`):** Typed `Activation` enum, row-wise `Softmax`, `O(2*B*D*H)` WGSL runner (`20` warmup / `50` timed `P50/P90/P99`), `McpLimits` + `AHSARE_MCP_ROOT` sandboxing, and `.sha256` verified release binaries.

---

## 2. Current Limitations (Transparent Scope)
- **No Package Registry, DB Drivers, or Web Framework.**
- **Partial AOT Coverage:** General-purpose C99 `-O3 -g` AOT targets numeric/loop/control-flow/print functions; `Map`/`List`/`serde_json` scripts execute via interpreter.
- **External `nvcc` for CUDA:** `.cu` kernels target external CUDA toolchains; embedded `nvrtc`/`libcuda` driver execution is not implemented.
- **Token-ID Inference Only (No `tokenizer.json` / GGUF Import Yet):** `ahsare infer` runs over integer token IDs on micro-Llama / `.ahsq` models; real BPE tokenizer loading, GGUF reader, and external PyTorch logit/perplexity tests against public Llama/BitNet weights remain for `0.4.0-alpha`.

---

## 3. Next Milestones (`0.4.0-alpha` → `1.0`)
- **`0.4.0-alpha` — Hugging Face `tokenizer.json` (BPE), `GGUF` Import & External PyTorch Parity:** Run `ahsare infer` directly on real Hugging Face checkpoints with text prompts and automated PyTorch reference checks.
- **`0.5.0-alpha` — Continuous `cargo-fuzz` + `tiktoken` Harness & Grouped-Query Attention (GQA):** Support modern Llama-3/Qwen GQA checkpoints and continuous CI fuzz targets.
- **`0.6.0-beta` — Standard Library (`File`, `Path`, `Net`) & Native DWARF / LSP Tooling.**
