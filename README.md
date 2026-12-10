<p align="center">
  <img src="docs/assets/banner.svg" alt="Ahsare 0.2.1-alpha — General-Purpose Programming Language Core" width="100%">
</p>

<p align="center">
  <a href="https://github.com/ocop0909/ahsare/actions/workflows/ci.yml"><img src="https://github.com/ocop0909/ahsare/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-Apache--2.0-blue.svg" alt="License: Apache-2.0"></a>
  <a href="CONTRIBUTING.md"><img src="https://img.shields.io/badge/Core-8%20Crates%20%7C%20105%20Tests%20%7C%200%20Warnings-orange.svg" alt="Rust"></a>
  <a href="https://github.com/ocop0909/ahsare/releases/latest"><img src="https://img.shields.io/github/v/release/ocop0909/ahsare?color=38bdf8" alt="Latest Release"></a>
</p>

**Ahsare (`0.2.1-alpha`)** is an open-source, experimental **general-purpose programming language** written in Rust (`Apache-2.0`) featuring:
1. **Clean Bilingual (EN/TR) Indented Syntax** with functions, `model` records, `List`/`Map`, `serde_json`-backed JSON, an interactive **REPL**, canonical **formatter (`ahsare fmt`)**, source-mapped **diagnostics**, and a call-stack/latency **tracer (`ahsare trace`)**.
2. **Compile-Time Safety Beyond Standard Types:** Physical & financial units (`Meter`, `Second`, `USD`), `secret(...)` information-flow isolation, and explicit function capabilities (`uses FileSystem`).
3. **Native C99 AOT Compilation (`ahsare build`):** Compiles numeric/control-flow Ahsare programs via `clang -std=c99 -O3 -g` with `#line` directives into native executables debuggable with `gdb`/`lldb`.
4. **First-Class 2-Bit Ternary SIMD, Verified WebGPU Compute & Persistent `.ahsq` Quantization:** Structured `TensorIr` compiler (supporting `Identity`, `Relu`, `Silu`, `Gelu`, `Tanh`, `Sigmoid`, and row-wise `Softmax` with differential reference verification), `AVX2 vpshufb` / `ARM NEON` CPU kernels, two-pass `wgpu` WGSL GPU execution, `.ahsq` quantized model storage (with preserved non-2D layers), and a resource-bounded MCP server (`ahsare mcp`).

> **Türkçe Özet:** **Ahsare (`0.2.1-alpha`)**, kapsamlı teknik denetim raporundaki 20 bulgunun tamamı düzeltilmiş; 8 temiz Rust kasası ve 105 birim testinden oluşan dürüst bir **genel amaçlı dil + donanım tensör çekirdeğidir**. `Softmax` / `Identity` / çoklu aktivasyonlar tipli `TensorIr` ve referans yorumlayıcıyla diferansiyel olarak doğrulanır; `.ahsq` kalıcı model formatı 2D dışı katmanları da korur; MCP sunucusu OOM ve dizin sınırlandırmalıdır; kurulum betiği SHA-256 doğrulaması yapar. Hızlı başlangıç: [docs/GETTING_STARTED.md](docs/GETTING_STARTED.md).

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

## Measured Hardware Microbenchmarks (`0.2.1-alpha`, Transparent Scope)

> **Storage Note:** Ternary weights `{-1, 0, +1}` have theoretical information entropy `log2(3) ≈ 1.585` bits/weight. Ahsare's current physical `BitMat158` format packs 4 weights per byte (**`2` bits/weight physical storage**), giving up to **`~16x` weight-storage reduction vs FP32** (and **`~8x` vs FP16/BF16**) before scales, unquantized 1D norms/embeddings, and peak conversion RSS.

### 1. CPU Microbenchmark (`./target/release/ahsare bench`)
*Workload: `RMSNorm(x) -> W1[256,512] -> SiLU -> W2[512,256]`, `batch=8, rank=32, 100 iters`, `x86_64 AVX2 (vpshufb)`:*
- **Token Comparison (Dual Baseline):**
  - vs low-level PyTorch + Triton + bit-packing reference (`945` heuristic tokens): `67` vs `945` (**`92.91%` fewer tokens** for packed/tiled DSL expression).
  - vs concise high-level PyTorch FFN (`55` heuristic tokens): `67` vs `55` (`-21.82%` — unquantized high-level PyTorch is slightly shorter because it omits dtype/tile annotations and packing).
- **Ternary Fidelity (`BitMat158 T-MAC` vs `BitMat158 f32` reference):** `CosSim = 0.999841`, `MAE = 0.671650`, `RMSE = 0.846022`, `MaxAbsErr = 2.919890`.
- **Speed & Weight Footprint (`100 iters`):**
  - `DenseMatF32` (baseline): `1,048,576 B` · `17,827 µs` (`1.00x`)
  - **`BitMat158 T-MAC (AVX2 vpshufb)`:** `65,544 B` (`16.00x` vs FP32) · **`6,036 µs` (`2.95x`)** · vs FP32 `CosSim = 0.876195` (random uniform FP32 weights quantized without QAT)
  - **`FusedFfnKernel (L1-tiled)`:** `65,544 B` · **`7,144 µs` (`2.50x`)**
  - **Bare-Metal C99 (`clang -O3 -march=native`):** `65,544 B` · **`5,331 µs` (`3.34x`, `28,792 B` binary)**
  - `LowRankMat (rank=32, independent U·V)`: `196,608 B` (`5.33x`) · `4,863 µs` (`3.67x`)

### 2. Real Two-Pass WebGPU Compute (`./target/release/ahsare gpu-bench`)
Runs the **exact WGSL emitted by `emit_wgsl_shader`** (`O(2*B*D*H)` two-pass compute via `hidden_buf`) on `NVIDIA GeForce RTX 3050 Ti Laptop GPU` (`Vulkan`, `20` warmup + `50` timed dispatches, `batch=8, dim=256, hidden=512`):
- **Latency Distribution:** `min = 107 µs` · **`p50 = 120 µs`** · `p90 = 135 µs` · `p99 = 152 µs` · `mean = 122.30 µs` · `std_dev = 10.29 µs` *(host dispatch + queue wait; staging buffer readback excluded and timed transparently)*
- **Differential Parity vs CPU `eval_ir_reference`:** `CosSim = 1.000000` · `MAE = 0.000016` · `RMSE = 0.000021` · `MaxAbsErr = 0.000130` · `NaN = 0` · `Inf = 0`.
- Dedicated differential GPU parity tests also pass on `Softmax`, `Identity`, `Relu -> Sigmoid`, `Softmax -> Softmax`, and non-64-aligned `65×130` shapes.

### 3. Persistent `.ahsq` Quantization (`./target/release/ahsare quantize` & `inspect`)
```bash
# Quantize demo SafeTensors (F32 + BF16 + F16 + preserved 1D RMSNorm) -> verified .ahsq archive
cargo run --release -p ahsare-cli -- quantize --demo -o demo.ahsq
cargo run --release -p ahsare-cli -- inspect demo.ahsq
```
- `Total Source: 1,048,576 B` (`FP32 equiv: 1,572,864 B`) → **`98,316 B` `t158` (`16.00x` vs FP32, `99.90%` coverage, `1` preserved 1D tensor, `min_cosine_sim = 0.933925`, `MAE = 1.94`, `RMSE = 2.45`)**.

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
- **Real Model Quality & Scale:** Quantization metrics so far are measured on synthetic/random and ternary-clustered test tensors across single-layer projections — multi-layer Llama/BitNet perplexity and KV-cache inference are queued for upcoming releases ([ROADMAP.md](ROADMAP.md)).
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
| `ahsare-safetensors` | SafeTensors reader (`serde_json`, overlap checks), group-wise/per-tensor quantizer, persistent `.ahsq` writer/loader |
| `ahsare-mcp` | Resource-bounded (`McpLimits`) & path-sandboxed JSON-RPC 2.0 `stdio` MCP server (`serde_json`) |
| `ahsare-cli` | Unified `ahsare` CLI (`run`, `check`, `build`, `trace`, `fmt`, `repl`, `quantize`, `inspect`, `gpu-emit`, `gpu-bench`, `bench`, `mcp`) |

---

## License & Security
- **License:** [Apache-2.0](LICENSE) (declared in [Cargo.toml](Cargo.toml)) · **Security:** [SECURITY.md](SECURITY.md) · **Guide:** [docs/GETTING_STARTED.md](docs/GETTING_STARTED.md) · **Roadmap:** [ROADMAP.md](ROADMAP.md)
