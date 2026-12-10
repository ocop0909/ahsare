<p align="center">
  <img src="docs/assets/banner.svg" alt="Ahsare 0.3.0-alpha — General-Purpose Programming Language Core" width="100%">
</p>

<p align="center">
  <a href="https://github.com/ocop0909/ahsare/actions/workflows/ci.yml"><img src="https://github.com/ocop0909/ahsare/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-Apache--2.0-blue.svg" alt="License: Apache-2.0"></a>
  <a href="CONTRIBUTING.md"><img src="https://img.shields.io/badge/Core-8%20Crates%20%7C%20120%20Tests%20%7C%200%20Warnings-orange.svg" alt="Rust"></a>
  <a href="https://github.com/ocop0909/ahsare/releases/latest"><img src="https://img.shields.io/github/v/release/ocop0909/ahsare?color=38bdf8" alt="Latest Release"></a>
</p>

**Ahsare (`0.3.0-alpha`)** is an open-source, experimental **general-purpose programming language** written in Rust (`Apache-2.0`) featuring:
1. **Clean Bilingual (EN/TR) Indented Syntax** with functions, `model` records, `List`/`Map`, `serde_json`-backed JSON, an interactive **REPL**, canonical **formatter (`ahsare fmt`)**, source-mapped **diagnostics**, and a call-stack/latency **tracer (`ahsare trace`)**.
2. **Compile-Time Safety Beyond Standard Types:** Physical & financial units (`Meter`, `Second`, `USD`), `secret(...)` information-flow isolation, and explicit function capabilities (`uses FileSystem`).
3. **Native C99 AOT Compilation (`ahsare build`):** Compiles numeric/control-flow Ahsare programs via `clang -std=c99 -O3 -g` with `#line` directives into native executables debuggable with `gdb`/`lldb`.
4. **End-to-End Multi-Layer Transformer Inference, Sharded SafeTensors & Verified SIMD/WebGPU Compute:**
   - **Real Llama-Architecture Inference (`ahsare infer`):** Multi-layer **RoPE + Causal Multi-Head Attention + pre-allocated KV-Cache + SwiGLU MLP** executing on both **FP32 SafeTensors** and **mixed-precision `.ahsq` quantized checkpoints** (preserving `embed_tokens`, `lm_head`, and `norm` layers while quantizing attention/MLP projections to 2-bit `t158`), with Perplexity, KL-Divergence, Top-K agreement, TTFT, and tok/s evaluation.
   - **Sharded SafeTensors & Persistent `.ahsq` (`ahsare-safetensors`):** Streams Hugging Face `model.safetensors.index.json` shard-by-shard with path-traversal protection and FNV-1a payload verification.
   - **Verified Kernel Compiler & Hardware Profiler (`ahsare-ai-dsl`, `ahsare-gpu`, `ahsare sysinfo`):** Structured `TensorIr` differential-tested across randomized pipelines (`eval_ir_reference` vs C99 & two-pass `wgpu` WGSL), runtime SIMD/GPU profiler (`sysinfo`), and resource-bounded MCP server (`ahsare mcp`).

> **Türkçe Özet:** **Ahsare (`0.3.0-alpha`)**, 8 temiz Rust kasası ve 120 birim testinden (`0` uyarı) oluşan genel amaçlı dil + donanım yapay zekâ çekirdeğidir. `0.3.0-alpha` sürümüyle birlikte uçtan uca çok katmanlı **Transformer çıkarımı (`RoPE` + `KV-Cache` + `SwiGLU`, FP32 vs `.ahsq` Perplexity / KL-Divergence / Top-K / TTFT / tok/s)**, parçalı Hugging Face `model.safetensors.index.json` akışlı yükleyicisi, donanım algılayıcı `ahsare sysinfo` ve rastgele çekirdek/ayrıştırıcı fuzz doğrulama testleri eklendi. Hızlı başlangıç: [docs/GETTING_STARTED.md](docs/GETTING_STARTED.md).

---

## General-Purpose Language Examples

* **`examples/fib_native.ahs`** — Recursive Fibonacci + prime counter compiling to native `-O3 -g` C99 (`./fib_native` → `fib(10) = 55, primes(<50) = 15`), plus `ahsare trace`.
* **`examples/finance_units.ahs`** — Compile-time dimensional analysis (`Meter / Second`, `USD`) and `secret(...)` token isolation.
* **`examples/word_freq.ahs`** — Word-frequency analyzer using `Map`/`List`, `serde_json` encoding, and built-in `tensor_t158_bench(4, 64, 128)`.
* **`examples/ffn_t158.ahs`** — Standalone 3-line kernel DSL:
```ahsare
@bare @noalloc @tile(64)
fn ffn[B,D,H](x:f16[B,D], w1:t158[D,H], w2:t158[H,D]) -> f16[B,D]:
    rms(x) |> (w1 ⊕ silu) |> w2
```

---

## Measured Hardware Benchmarks & End-to-End Inference (`0.3.0-alpha`, Transparent Scope)

> **Storage Note:** Ternary weights `{-1, 0, +1}` have theoretical information entropy `log2(3) ≈ 1.585` bits/weight. Ahsare's current physical `BitMat158` format packs 4 weights per byte (**`2` bits/weight physical storage**), giving up to **`~16x` weight-storage reduction vs FP32** (and **`~8x` vs FP16/BF16**) before scales, preserved high-precision layers (`embed_tokens`, `lm_head`, `norm`), and conversion RSS.

### 1. End-to-End Multi-Layer Transformer Inference (`./target/release/ahsare infer --demo`)
*2-layer Llama-style micro-Transformer (`dim=64, hidden=128, heads=4, vocab=256`, RoPE + Causal MHA + KV-Cache + SwiGLU), mixed-precision `.ahsq` (`14` quantized `t158` attention/MLP projections + `7` preserved FP32 `embed_tokens`/`norm`/`lm_head` tensors):*
- **Model Footprint:** `462,144 B` (FP32) → **`156,047 B` (`.ahsq`, `2.96x` overall model compression including FP32 embeddings & LM head)**.
- **Perplexity & Logit Parity:** `FP32 Perplexity = 282.3790` vs **`.ahsq Perplexity = 287.6045`**, **`KL-Divergence = 0.002429`**, `Top-1 = 66.67%` (per-tensor), **`Top-5 = 100.00%`**, **`CosSim = 0.970938`**, `MAE = 0.053804`, `RMSE = 0.069770`.
- **TTFT & Decode Throughput:** FP32 `ttft = 74 µs` · `55,299.54 tok/s` vs **`.ahsq` `ttft = 70 µs` · `65,934.07 tok/s`** (`+19.2%` faster decode via `BitMat158` AVX2 T-MAC).

### 2. CPU Microbenchmark (`./target/release/ahsare bench`)
*Workload: `RMSNorm(x) -> W1[256,512] -> SiLU -> W2[512,256]`, `batch=8, rank=32, 100 iters`, `x86_64 AVX2 (vpshufb)`:*
- **Token Comparison (Dual Baseline):**
  - vs low-level PyTorch + Triton + bit-packing reference (`945` heuristic tokens): `67` vs `945` (**`92.91%` fewer tokens** for packed/tiled DSL expression).
  - vs concise high-level PyTorch FFN (`55` heuristic tokens): `67` vs `55` (`-21.82%` — unquantized high-level PyTorch is slightly shorter because it omits dtype/tile annotations and packing).
- **Ternary Fidelity (`BitMat158 T-MAC` vs `BitMat158 f32` reference):** `CosSim = 0.999841`, `MAE = 0.671650`, `RMSE = 0.846022`, `MaxAbsErr = 2.919890`.
- **Speed & Weight Footprint (`100 iters`):**
  - `DenseMatF32` (baseline): `1,048,576 B` · `17,952 µs` (`1.00x`)
  - **`BitMat158 T-MAC (AVX2 vpshufb)`:** `65,544 B` (`16.00x` vs FP32) · **`6,509 µs` (`2.76x`)** · vs FP32 `CosSim = 0.876195` (random uniform FP32 weights quantized without QAT)
  - **`FusedFfnKernel (L1-tiled)`:** `65,544 B` · **`7,111 µs` (`2.52x`)**
  - **Bare-Metal C99 (`clang -O3 -march=native`):** `65,544 B` · **`5,863 µs` (`3.06x`, `28,792 B` binary)**
  - `LowRankMat (rank=32, independent U·V)`: `196,608 B` (`5.33x`) · `4,963 µs` (`3.62x`)

### 3. Real Two-Pass WebGPU Compute (`./target/release/ahsare gpu-bench`)
Runs the **exact WGSL emitted by `emit_wgsl_shader`** (`O(2*B*D*H)` two-pass compute via `hidden_buf`) on `NVIDIA GeForce RTX 3050 Ti Laptop GPU` (`Vulkan`, `20` warmup + `50` timed dispatches, `batch=8, dim=256, hidden=512`):
- **Latency Distribution:** `min = 110 µs` · **`p50 = 112 µs`** · `p90 = 121 µs` · `p99 = 130 µs` · `mean = 115.28 µs` · `std_dev = 5.13 µs` *(host dispatch + queue wait; staging buffer readback excluded and timed transparently)*
- **Differential Parity vs CPU `eval_ir_reference`:** `CosSim = 1.000000` · `MAE = 0.000016` · `RMSE = 0.000021` · `MaxAbsErr = 0.000130` · `NaN = 0` · `Inf = 0`.
- Dedicated differential GPU parity & randomized property tests also pass across all 7 `Activation` variants, odd dimensions, and multi-pass pipelines (`cosine_sim >= 0.999852` across 40 randomized AI-DSL kernels).

### 4. Sharded SafeTensors & Persistent `.ahsq` Quantization (`./target/release/ahsare quantize` & `inspect`)
```bash
# Quantize single SafeTensors, sharded HF directory (model.safetensors.index.json), or --demo -> .ahsq
cargo run --release -p ahsare-cli -- quantize --demo -o demo.ahsq
cargo run --release -p ahsare-cli -- inspect demo.ahsq
cargo run --release -p ahsare-cli -- sysinfo
```
- `Total Source: 1,049,600 B` (`FP32 equiv: 1,572,864 B`) → **`98,316 B` `t158` (`16.00x` vs FP32 weight storage, `99.90%` coverage, `1` preserved 1D tensor, `min_cosine_sim = 0.933925`, `MAE = 1.94`, `RMSE = 2.45`)**.

---

## Try in 60 Seconds (SHA-256 Verified Install)

Download prebuilt binaries & `.sha256` checksums from [**GitHub Releases**](https://github.com/ocop0909/ahsare/releases/latest):
```bash
# Linux / macOS (verifies SHA-256 checksum inside temp staging dir before installing)
curl -fsSL https://raw.githubusercontent.com/ocop0909/ahsare/main/scripts/install.sh | bash
ahsare version
```
Or build & verify from source:
```bash
RUSTFLAGS="-D warnings" cargo test --workspace -- --quiet
```

---

## Honest Current Scope & What Does NOT Exist Yet

- **No package registry, database drivers (e.g. PostgreSQL), or web UI framework.**
- **Partial AOT C99 coverage:** General-purpose AOT (`ahsare build`) targets numeric, string-print, loop, and recursive functions; scripts using heterogeneous `Map`/`List`/JSON run on the interpreter.
- **External `nvcc` for CUDA:** `ahsare gpu-emit --target cuda` emits SRAM-tiled `.cu` source cleanly; embedded `nvrtc`/`libcuda` execution does not exist yet (portable live GPU execution uses `wgpu` WGSL).
- **Synthetic / Micro-Scale Checkpoints & No BPE Tokenizer Yet:** `ahsare infer` runs real multi-layer Transformer math (RoPE + Causal MHA + KV-Cache + SwiGLU) over integer token IDs on `TransformerConfig::demo_micro()` or user `.ahsq` checkpoints; GGUF import, Hugging Face `tokenizer.json` BPE decoding, and multi-billion-parameter real Llama/BitNet weights are queued for `0.4.0`+ ([ROADMAP.md](ROADMAP.md)).
- **Why GitHub shows `Rust 100%`:** GitHub Linguist counts compiler source files; `.ahs` is a new extension not yet in GitHub's upstream Linguist dictionary.

---

## Workspace Crates (`8` Crates)

| Crate | Purpose |
| :--- | :--- |
| `ahsare-ast` | Canonical IR/AST nodes, De Bruijn indexing, capabilities, dimensional vectors |
| `ahsare-lang` | Lexer, parser, static unit/secret/capability checker, interpreter (`serde_json`), C99 `-O3 -g` AOT, tracer, formatter |
| `ahsare-matrix` | `DenseMatF32`, `BitMat158` (`AVX2 vpshufb` / `NEON vqtbl1q_s8`), 2:4 CSR sparse, low-rank, fused L1 FFN |
| `ahsare-ai-dsl` | Tensor kernel parser (`Activation` enum), sequential `TensorIr`, `eval_ir_reference`, C99 codegen, dual token metrics |
| `ahsare-gpu` | Real two-pass `wgpu` WGSL compute execution + statistical runner + CUDA `.cu` emitter |
| `ahsare-safetensors` | SafeTensors reader (`serde_json`), sharded `index.json` streaming quantizer, persistent `.ahsq`, multi-layer Transformer KV-cache inference |
| `ahsare-mcp` | Resource-bounded (`McpLimits`) & path-sandboxed JSON-RPC 2.0 `stdio` MCP server (`serde_json`) |
| `ahsare-cli` | Unified `ahsare` CLI (`run`, `check`, `build`, `trace`, `fmt`, `repl`, `infer`, `sysinfo`, `quantize`, `inspect`, `gpu-emit`, `gpu-bench`, `bench`, `mcp`) |

---

## License & Security
- **License:** [Apache-2.0](LICENSE) (declared in [Cargo.toml](Cargo.toml)) · **Security:** [SECURITY.md](SECURITY.md) · **Guide:** [docs/GETTING_STARTED.md](docs/GETTING_STARTED.md) · **Roadmap:** [ROADMAP.md](ROADMAP.md)
