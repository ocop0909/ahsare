<p align="center">
  <img src="docs/assets/banner.svg" alt="Ahsare 0.2.0-alpha — General-Purpose Programming Language Core" width="100%">
</p>

<p align="center">
  <a href="https://github.com/ocop0909/ahsare/actions/workflows/ci.yml"><img src="https://github.com/ocop0909/ahsare/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-Apache--2.0-blue.svg" alt="License: Apache-2.0"></a>
  <a href="CONTRIBUTING.md"><img src="https://img.shields.io/badge/Core-8%20Crates%20%7C%2020.7K%20LOC%20%7C%2084%20Tests-orange.svg" alt="Rust"></a>
  <a href="https://github.com/ocop0909/ahsare/releases/latest"><img src="https://img.shields.io/github/v/release/ocop0909/ahsare?color=38bdf8" alt="Latest Release"></a>
</p>

**Ahsare (`0.2.0-alpha`)** is an experimental **general-purpose programming language** written in Rust (Apache-2.0) featuring:
1. **Readable Bilingual (EN/TR) Indented Syntax** with functions, records (`model`), lists, maps (`serde_json`-backed JSON), loops, an interactive **REPL**, canonical **formatter (`ahsare fmt`)**, source-mapped **diagnostics**, and a call-stack/latency **execution tracer (`ahsare trace`)**.
2. **Compile-Time Safety Beyond Standard Types:** Dimensional physical & financial units (`Meter`, `Second`, `USD`), `secret(...)` information-flow isolation, and explicit function capabilities (`uses FileSystem`).
3. **Native C99 AOT Compilation (`ahsare build`):** Compiles general-purpose Ahsare programs via `clang -std=c99 -O3 -g` with `#line` source mappings into standalone native executables debuggable with `gdb`/`lldb`.
4. **First-Class Tensor & Hardware Compute:** Built-in `tensor_t158_bench(...)` plus a 3-line tensor kernel DSL compiling to **AVX2 `vpshufb` / ARM NEON `vtbl` 1.58-bit T-MAC CPU**, **real `wgpu` WebGPU WGSL compute shaders**, **NVIDIA CUDA `.cu` kernels**, **Hugging Face `.safetensors` quantization**, and an **MCP server** (`ahsare mcp`).

> **Türkçe Özet:** **Ahsare (`0.2.0-alpha`)**, yapay zekâ odaklı şişkin prototiplerden arındırılarak **29 kasadan 8 denetlenebilir çekirdek kasaya (~49K → 20.7K satır)** indirilmiş; derleme anı birim/gizlilik güvenliğine, yerel `-O3 -g` C99 AOT derlemesine, kaynak-satırlı hata mesajlarına, `trace` hata ayıklayıcısına, etkileşimli REPL'e ve dilin içine gömülü **1.58-bit AVX2 T-MAC & WebGPU** hesaplama motoruna sahip dürüst bir **genel amaçlı programlama dili çekirdeğidir**. Hızlı başlangıç için [docs/GETTING_STARTED.md](docs/GETTING_STARTED.md).

---

## General-Purpose Language in Action

### 1. Native AOT Algorithms (`examples/fib_native.ahs`)
```ahsare
fn fib(n: Int) -> Int:
    if n <= 1:
        return n
    return fib(n - 1) + fib(n - 2)

fn main() -> Int:
    let f10 = fib(10)
    let primes_under_50 = count_primes(50)
    println("fib(10) = {f10}, primes(<50) = {primes_under_50}")
    return f10 + primes_under_50
```
```bash
$ ahsare build examples/fib_native.ahs -o ./fib_native && ./fib_native
Built native binary './fib_native' (2229 bytes C99 -> 19944 bytes binary)
fib(10) = 55, primes(<50) = 15

$ ahsare trace examples/fib_native.ahs   # call-stack & per-call µs execution trace
```

### 2. Compile-Time Units & Secret Isolation (`examples/finance_units.ahs`)
```ahsare
model Shipment:
    route_name: String
    distance: Meter
    duration: Second
    rate_per_meter: USD

fn compute_velocity(dist: Meter, dt: Second):
    return dist / dt   # statically inferred as Meter/Second

fn authorize_dispatch(api_token: secret(String), expected: String) -> Bool:
    return api_token == secret(expected)   # secret values cannot leak to println/json_encode
```

### 3. Text Processing, `serde_json` & Built-in 1.58-Bit Tensors (`examples/word_freq.ahs`)
Runs word frequency analysis with `Map`/`List`, calls `tensor_t158_bench(4, 64, 128)` directly from Ahsare code, and serializes output via `serde_json`.

### 4. Standalone 3-Line Tensor Kernel DSL (`examples/ffn_t158.ahs`)
```ahsare
@bare @noalloc @tile(64)
fn ffn[B,D,H](x:f16[B,D], w1:t158[D,H], w2:t158[H,D]) -> f16[B,D]:
    rms(x) |> (w1 ⊕ silu) |> w2
```

---

## Architectural Reboot (`0.2.0-alpha`): Radical Honesty

Early iterations of this repository (`v2.x`–`v3.0.3` in git history) contained 29 crates (~49K lines) with experimental stubs, a desktop GUI wrapper, and hand-rolled JSON/HTTP/crypto helpers alongside premature `v3` version numbers. We rebooted the codebase around honest engineering principles:
* **29 crates → 8 auditable crates (`20,727` total Rust LOC)**, licensed explicitly under **`Apache-2.0`** in both `LICENSE` and `Cargo.toml`.
* **Honest versioning (`0.2.0-alpha`):** Reflects actual alpha maturity rather than inflated major version numbers.
* **Zero hand-rolled JSON:** Replaced all custom JSON parsers/encoders in `ahsare-lang`, `ahsare-safetensors`, and `ahsare-mcp` with **`serde_json`**.
* **No fake web/crypto bloat:** Removed un-audited custom HTTP/P2P/crypto crates; kept only tested, verifiable compilers, language semantics, and hardware compute kernels.

### What Does NOT Exist Yet (Transparent Scope)
- **No package manager / registry** or **database drivers** (no PostgreSQL/SQLite driver yet).
- **No web UI framework** (`HTML`/DOM frameworks are out of scope for `0.2.0-alpha`).
- **No source-level DWARF bytecode VM debugger** yet (`ahsare build` compiles with `clang -O3 -g` and `#line` source directives for `gdb`/`lldb`, and `ahsare trace` traces interpreted call stacks).
- **CUDA `.cu` emission targets external `nvcc`** rather than embedding `libcuda`/`nvrtc` (cross-platform live GPU execution uses `wgpu` WGSL).
- **Why GitHub shows `Rust 100%`:** GitHub Linguist counts compiler implementation files; `.ahs` is a new extension not yet listed in GitHub's upstream Linguist YAML registry.

---

## Verified Hardware Measurements (`ahsare bench` & `gpu-bench`)

Measured directly with `--release` on `x86_64` Linux (**AVX2 `vpshufb`** + **NVIDIA GeForce RTX 3050 Ti Laptop GPU via Vulkan**), `batch = 8, dim = 256, hidden = 512, rank = 32`, `100` timed iterations (`RMSNorm(x) -> W1[256,512] -> SiLU -> W2[512,256]`):

| Engine | Weights | RAM vs FP32 | Total (`100` iters) | Speedup | CosSim vs FP32 |
| :--- | ---: | ---: | ---: | ---: | ---: |
| `DenseMatF32` (baseline) | `1,048,576` B | `1.00x` | `18,620 µs` | `1.00x` | `1.000000` |
| **`BitMat158` T-MAC SIMD (`AVX2`)** | **`65,544` B** | **`16.00x`** | **`6,049 µs`** | **`3.08x`** | `0.876195`* |
| **`FusedFfnKernel` (`L1-tiled`)** | **`65,544` B** | **`16.00x`** | **`7,262 µs`** | **`2.56x`** | `0.876317` |
| **Bare-Metal C99 (`clang -O3`)** | **`65,544` B** | **`16.00x`** | **`5,692 µs`** | **`3.27x`** | `0.876317` |
| `SparseZeroSkipMat` (`2:4` CSR) | `792,592` B | `1.32x` | `60,642 µs` | `0.31x` | `0.796892` |
| `LowRankMat` (`rank = 32`, independent `U·V`) | `196,608` B | `5.33x` | `4,956 µs` | `3.76x` | `-0.013033` |

*\*Note: `BitMat158 T-MAC` vs exact `BitMat158 f32` cosine similarity is **`0.999872`**; the `0.876` figure above is honestly measured against unquantized uniform random FP32 weights (`0.934+` on demo `.safetensors`, `>= 0.99` on ternary-trained weights).*

* **Real Vulkan GPU (`./target/release/ahsare gpu-bench`):** `NVIDIA GeForce RTX 3050 Ti Laptop GPU` (`Vulkan`), `212 µs` dispatch (`cosine_sim_vs_cpu = 1.000000`).
* **SafeTensors 1.58-Bit Quantizer (`./target/release/ahsare quantize --demo`):** `F32`/`BF16`/`F16` `1,572,864 B` FP32-equiv → `98,316 B` (**`16.00x` RAM reduction**, `min_cosine_sim = 0.933925`).
* **AI-DSL Subword Token Savings:** `67` tokens vs `945` PyTorch/Triton tokens (**`92.91%`** saved).

---

## Try in 60 Seconds

### Option A: Prebuilt CLI Binary (No Rust Required)
Download from [**GitHub Releases**](https://github.com/ocop0909/ahsare/releases/latest) or install on Linux/macOS:
```bash
curl -fsSL https://raw.githubusercontent.com/ocop0909/ahsare/main/scripts/install.sh | bash
ahsare version
```

### Option B: Build from Source (`rustc`/`cargo` + `clang`)
```bash
# Run all 84 tests across 8 crates with zero warnings
RUSTFLAGS="-D warnings" cargo test --workspace -- --quiet

# General-purpose language: run, check, compile native (-O3 -g), trace, format, REPL
cargo run --release -p ahsare-cli -- run examples/word_freq.ahs
cargo run --release -p ahsare-cli -- run examples/finance_units.ahs
cargo run --release -p ahsare-cli -- build examples/fib_native.ahs -o ./fib_native && ./fib_native
cargo run --release -p ahsare-cli -- trace examples/fib_native.ahs
cargo run --release -p ahsare-cli -- repl

# Tensor kernels, WebGPU Vulkan benchmark, SafeTensors & MCP server
cargo run --release -p ahsare-cli -- kernel-check examples/ffn_t158.ahs
cargo run --release -p ahsare-cli -- gpu-bench
cargo run --release -p ahsare-cli -- quantize --demo
cargo run --release -p ahsare-cli -- bench
```

---

## Clean 8-Crate Architecture (`20,727` Total LOC)

| Crate | Purpose |
| :--- | :--- |
| `ahsare-ast` | Canonical IR/AST nodes, De Bruijn indexing, capabilities, dimensional vectors |
| `ahsare-lang` | Lexer, parser, static unit/secret/capability checker, interpreter (`serde_json`), C99 `-O3 -g` AOT compiler, call tracer, formatter |
| `ahsare-matrix` | `DenseMatF32`, `BitMat158` (`AVX2 vpshufb` / `ARM NEON vqtbl1q_s8`), `SparseZeroSkipMat`, `LowRankMat`, `FusedFfnKernel` |
| `ahsare-ai-dsl` | Token-minimal tensor kernel parser, symbolic shape prover, bare-metal C99 codegen |
| `ahsare-gpu` | Real `wgpu` Vulkan/Metal/DX12 WGSL compute runner + SRAM-tiled NVIDIA CUDA `.cu` emitter |
| `ahsare-safetensors` | Hugging Face `.safetensors` (`F32`/`BF16`/`F16`) parser, writer & `BitMat158` quantizer (`serde_json`) |
| `ahsare-mcp` | JSON-RPC 2.0 `stdio` MCP server for AI agents (`serde_json`) |
| `ahsare-cli` | Unified `ahsare` CLI, interactive REPL, and apples-to-apples benchmark suite |

---

## License & Community

- **License:** [Apache-2.0](LICENSE) (also declared in [Cargo.toml](Cargo.toml))
- **Docs:** [docs/GETTING_STARTED.md](docs/GETTING_STARTED.md) · [ROADMAP.md](ROADMAP.md) · [CONTRIBUTING.md](CONTRIBUTING.md) · [SECURITY.md](SECURITY.md)
