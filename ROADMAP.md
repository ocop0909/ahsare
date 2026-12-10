# Ahsare Roadmap (`0.2.0-alpha` → `1.0`)

> **Türkçe Özet:** Ahsare artık şişirilmiş `v3` etiketlerinden arındırılarak gerçek geliştirme olgunluğunu yansıtan dürüst bir **`0.2.0-alpha`** çekirdek sürümündedir. Bu yol haritası yalnızca mevcut somut yetenekleri ve sıradaki gerçekçi mühendislik hedeflerini listeler.

---

## 1. Shipped & Verified in `0.2.0-alpha` (`8 Crates`, `20.7K LOC`, `84 Tests`)
- **General-Purpose Language (`ahsare-lang`):** Functions, `model` records, `List`/`Map`, loops, `serde_json`-backed JSON, compile-time physical/financial units (`Meter`, `Second`, `USD`), `secret(...)` isolation, `uses` capabilities, source-mapped diagnostics, canonical `ahsare fmt`, execution `ahsare trace`, interactive `ahsare repl`, and C99 `-O3 -g` AOT compilation (`#line` source mappings).
- **First-Class Quantized Matrix & GPU Engines (`ahsare-matrix`, `ahsare-ai-dsl`, `ahsare-gpu`):** `BitMat158` with `AVX2 vpshufb` / `ARM NEON` LUTs (`3.08x–3.27x` faster than dense FP32 at `16.00x` lower memory), real `wgpu` Vulkan WebGPU compute execution (`212 µs`, `cos_sim = 1.000000`), and SRAM-tiled CUDA `.cu` code generation.
- **Hugging Face `.safetensors` & AI-Agent MCP (`ahsare-safetensors`, `ahsare-mcp`):** Pure-Rust `F32`/`BF16`/`F16` parsing via `serde_json` + `16.00x` 1.58-bit quantization, plus JSON-RPC 2.0 `stdio` MCP tools.
- **Enterprise Hygiene:** Zero warnings (`RUSTFLAGS="-D warnings"`), Linux/macOS/Windows CI + Release builds, Apache-2.0 license in both `LICENSE` and `Cargo.toml`.

---

## 2. What Does NOT Exist Yet (Current Limitations)
- **No Standard Library Ecosystem / Package Registry:** No built-in HTTP client/server framework, ORM, or PostgreSQL/SQLite drivers yet.
- **Partial AOT Coverage:** `compile_general_native` compiles imperative numeric/logic/loop/print/recursion functions cleanly to C99 `-O3 -g`, while dynamic heterogeneous `Map`/`List`/JSON scripts run via the interpreter.
- **External `nvcc` for CUDA:** `.cu` kernels are emitted as standalone source rather than compiled/launched via an embedded CUDA driver binding.
- **Single-Layer Benchmarks:** Multi-layer Transformer KV-cache inference and GGUF import are not yet implemented.

---

## 3. Near-Term Milestones (`0.3.0-alpha` → `0.5.0`)
- **`0.3.0-alpha` — Expanded Standard Library & Full AOT Types:** Clean `File`, `Path`, `Net` capability-checked standard library modules and full `List`/`Map`/string ownership lowering in AOT C99/LLVM.
- **`0.4.0-alpha` — Real Model Runner (`SafeTensors` + `GGUF`):** Run a complete multi-layer Llama/BitNet inference loop end-to-end with KV-cache and external PyTorch logit verification.
- **`0.5.0-beta` — Package Manifest & Native Debug Symbols:** `ahsare.toml` dependency resolution, LSP editor protocol for VS Code/Neovim/Helix/Zed, and rich DWARF debug info.
