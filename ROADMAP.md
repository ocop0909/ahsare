# Ahsare Roadmap (`0.2.1-alpha` → `1.0`)

> **Türkçe Özet:** `0.2.1-alpha` sürümü kapsamlı teknik denetim raporundaki tüm kritik doğruluk, güvenlik ve tutarlılık eksiklerini kapatır. Bu belge yalnızca doğrulanmış mevcut durumu ve sıradaki hedefleri listeler.

---

## 1. Completed & Verified in `0.2.1-alpha` (`8 Crates`, `105 Tests`, `0 Warnings`)
- **Compiler Semantic Correctness (`ahsare-ai-dsl`, `ahsare-gpu`):** Replaced string-based silent activation fallbacks with typed `Activation` enum + sequential `TensorIr` + `eval_ir_reference` differential verifier; implemented true row-wise `Softmax`, `Identity`, multi-activation ordering, full `[B, H]` single-projection outputs, and active `@tile` blocking.
- **Unified Two-Pass `O(2*B*D*H)` WGSL & Statistical GPU Runner (`ahsare-gpu`):** Emitted WGSL matches `run_wgsl_gpu_benchmark` 1-to-1; benchmarks report `20` warmup + `50` timed `P50/P90/P99/min/max/mean/std_dev` plus `MAE`/`RMSE`/`MaxAbsErr`.
- **Persistent `.ahsq` Quantized Model Format (`ahsare-safetensors`, `ahsare-cli`):** Saves and reloads 2-bit packed `t158` layers + verbatim non-2D preserved tensors (norms/biases), rejects overlapping SafeTensors offsets, reports `Option<f64>` (`N/A` on empty layers) and `estimated_peak_ram_bytes`, and adds `ahsare inspect <model.ahsq>`.
- **MCP Resource Limits & Sandboxing (`ahsare-mcp`):** Enforces `McpLimits` (`checked_mul` before allocation, `MAX_TENSOR_ELEMENTS = 16_777_216`), canonical `AHSARE_MCP_ROOT` sandboxing, and strict error propagation across benchmarks.
- **Supply-Chain Integrity & Single Version Source (`release.yml`, `install.sh`, `Cargo.toml`):** `.sha256` checksums generated for all release targets and verified before install; version injected via `env!("CARGO_PKG_VERSION")`.

---

## 2. Current Limitations (Transparent Scope)
- **No Package Registry, DB Drivers, or Web Framework.**
- **Partial AOT Coverage:** General-purpose C99 `-O3 -g` AOT targets numeric/loop/control-flow/print functions; `Map`/`List`/`serde_json` scripts execute via interpreter.
- **External `nvcc` for CUDA:** `.cu` kernels target external CUDA toolchains; embedded driver execution is not implemented.
- **No Multi-Layer Transformer Inference Yet:** Single-layer parity and synthetic/demo `.safetensors` quantization pass; full Llama/BitNet KV-cache inference and perplexity benchmarking remain ahead.

---

## 3. Next Milestones (`0.3.0-alpha` → `0.5.0`)
- **`0.3.0-alpha` — Real Model Inference (`SafeTensors` + `.ahsq` + `GGUF`):** Run a complete multi-layer Transformer forward pass with KV-cache and external PyTorch logit & perplexity parity.
- **`0.4.0-alpha` — `cargo-fuzz` + Property Testing & External `tiktoken` Harness:** Continuous fuzzing on `ahsare-lang`, `ahsare-ai-dsl`, and `ahsare-safetensors`, plus `proptest` backend equivalence across `eval_ir_reference`, C99, and WGSL.
- **`0.5.0-beta` — Standard Library (`File`, `Path`, `Net`) & Native DWARF / LSP Tooling.**
