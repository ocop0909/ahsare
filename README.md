<p align="center">
  <img src="docs/assets/banner.svg" alt="Ahsare v3.0.0 — AI-First, Token-Minimal, Bare-Metal Matrix Language & Studio" width="100%">
</p>

<p align="center">
  <a href="https://github.com/ocop0909/ahsare/actions/workflows/ci.yml"><img src="https://github.com/ocop0909/ahsare/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-Apache--2.0-blue.svg" alt="License: Apache-2.0"></a>
  <a href="CONTRIBUTING.md"><img src="https://img.shields.io/badge/Rust-29%20Crates%20%7C%20240%20Tests%20%7C%200%20Warnings-orange.svg" alt="Rust"></a>
  <a href="https://github.com/ocop0909/ahsare/releases/latest"><img src="https://img.shields.io/github/v/release/ocop0909/ahsare?color=38bdf8" alt="Latest Release"></a>
</p>

**Ahsare** is an open-source, **29-crate Rust compiler, T-MAC SIMD / WebGPU matrix engine, SafeTensors 1.58-bit quantizer, MCP server for AI agents, and GPU Studio IDE** designed to cut LLM kernel prompt tokens by **92.91%**, prove tensor shapes statically at compile time, and compile **1.58-bit (`t158`) kernels using `16.00x` less RAM while running `3.03x–3.62x` faster than AVX2-vectorized FP32 on CPU and `128 µs` on real Vulkan WebGPU (`cosine_sim = 1.000000`)**.

> **Türkçe Özet:** **Ahsare v3.0.0**, yapay zekâların **%92.91 daha az token** harcayarak hatasız donanım kodu üretmesi için Rust ile sıfırdan inşa edilmiş 29 kasalı programlama dili, derleyici ve `Ahsare Studio` ekosistemidir. Artık yalnızca CPU (`AVX2 vpshufb` / `ARM NEON`) üzerinde değil, **gerçek GPU (`wgpu` Vulkan/Metal/DX12 WGSL compute + CUDA `.cu`)** üzerinde de çalışır, Hugging Face **`.safetensors`** modellerini tek komutla **16 kat küçültür** (`ahsare quantize`) ve **MCP sunucusu** (`ahsare mcp`) ile yapay zekâ ajanlarına doğrudan bağlanır. Hemen başlamak için [docs/GETTING_STARTED.md](docs/GETTING_STARTED.md), teknik şartname için [docs/SPECIFICATION.md](docs/SPECIFICATION.md).

---

## Try in 60 Seconds (No Rust Required!)

Download prebuilt binaries directly from [**GitHub Releases**](https://github.com/ocop0909/ahsare/releases/latest) (`Windows`, `macOS Apple Silicon`, `Linux`):

| Platform | Binary Downloads | Quick Run Command |
| :--- | :--- | :--- |
| **Linux (`x86_64`)** | `ahsare-cli-linux-x86_64` · `ahsare-studio-linux-x86_64` | `curl -fsSL https://raw.githubusercontent.com/ocop0909/ahsare/main/scripts/install.sh \| bash` |
| **Windows (`x86_64`)** | `ahsare-cli-windows-x86_64.exe` · `ahsare-studio-windows-x86_64.exe` | `.\ahsare-cli-windows-x86_64.exe bench` |
| **macOS (`arm64`)** | `ahsare-cli-macos-arm64` · `ahsare-studio-macos-arm64` | `chmod +x ahsare-cli-macos-arm64 && ./ahsare-cli-macos-arm64 bench` |

Full step-by-step instructions (including macOS Gatekeeper unblocking and ready-to-run examples) live in **[docs/GETTING_STARTED.md](docs/GETTING_STARTED.md)**.

---

## 3-Line Fused FFN vs. PyTorch + Triton

Writing custom zero-allocation RMSNorm + 1.58-bit ternary FFN kernels in PyTorch & Triton requires verbose stride arithmetic, packing helpers, and shape assertions (`945` subword tokens in `crates/ahsare-ai-dsl`). In Ahsare, the complete kernel is **3 lines (`67` tokens — 92.91% reduction)**:

```ahsare
@bare @noalloc @tile(64)
fn ffn[B,D,H](x:f16[B,D], w1:t158[D,H], w2:t158[H,D]) -> f16[B,D]:
    rms(x) |> (w1 ⊕ silu) |> w2
```

```mermaid
flowchart LR
    DSL["3-Line Ahsare Kernel<br/>(examples/ffn_t158.ahs)"] --> PROVE["Symbolic Shape Prover<br/>& Token Savings (92.91%)"]
    PROVE --> CPU["Bare-Metal C99 + AVX2 vpshufb<br/>& ARM NEON (3.62x faster, 16x less RAM)"]
    PROVE --> GPU["WebGPU WGSL (wgpu Vulkan/Metal)<br/>(128 µs GPU dispatch, cos=1.000)"]
    PROVE --> CUDA["NVIDIA CUDA .cu<br/>(SRAM __shared__ tiled)"]
    HF["Hugging Face .safetensors<br/>(F32 / BF16 / F16)"] --> Q["1.58-Bit BitMat158 Quantizer<br/>(16.00x RAM reduction)"]
    MCP["AI Agent (Claude / Cursor / Antigravity)<br/>JSON-RPC stdio MCP"] --> PROVE
```

---

## Verified Hardware & Benchmark Results (`v3.0.0`)

Measured directly with `--release` on `x86_64` Linux (**AVX2 `vpshufb`** + **NVIDIA GeForce RTX 3050 Ti Laptop GPU via Vulkan**), `batch = 8, dim = 256, hidden = 512, rank = 32`, **2 untimed warmup + 100 timed iterations**, identical deterministic PRNG weights & inputs:

### 1. Subword Token Savings & Weight Memory Footprint
| Metric | Baseline | Ahsare `v3.0.0` | Improvement |
| :--- | ---: | ---: | ---: |
| **LLM Subword Tokens (`55+` PyTorch vs `3`-line Ahsare)** | `945` tokens | **`67` tokens** | **`92.91%` fewer tokens** |
| **FP32 Dense Weight RAM (`W1[256,512] + W2[512,256]`)** | `1,048,576` B | **`65,544` B (`BitMat158`)** | **`16.00x` less RAM** |
| **`LowRankMat` (`lr`, `rank = 32`) Weight RAM** | `1,048,576` B | **`196,608` B** | **`5.33x` less RAM** |
| **`SparseZeroSkipMat` (`sp24`, 2:4 CSR) Weight RAM** | `1,048,576` B | `792,592` B (`50%` sparsity) | `1.32x` less RAM |

### 2. CPU T-MAC SIMD (`AVX2 vpshufb`) & Bare-Metal C99 (`./target/release/ahsare bench`)
| Workload (`100 iterations`, CPU) | Engine | Elapsed | Speedup vs Dense |
| :--- | :--- | ---: | ---: |
| **2-Layer Projection (`W1+W2`)** | `DenseMatF32` (auto-vectorized FP32) | `18,765 µs` | `1.00x` |
| **2-Layer Projection (`W1+W2`)** | **`BitMat158` (`T-MAC AVX2 vpshufb`)** | **`6,185 µs`** | **`3.03x faster`** (`cos_sim=0.999872`) |
| **2-Layer Projection (`W1+W2`)** | **`LowRankMat` (`rank = 32`)** | **`3,862 µs`** | **`4.86x faster`** (`5.33x` less RAM) |
| **Full FFN (`RMSNorm -> W1 -> SiLU -> W2`)** | `DenseMatF32` Unfused FFN | `19,693 µs` | `1.00x` |
| **Full FFN (`RMSNorm -> W1 -> SiLU -> W2`)** | **Rust `FusedFfnKernel` (`T-MAC SIMD`)** | **`7,504 µs`** | **`2.62x faster`** |
| **Full FFN (`RMSNorm -> W1 -> SiLU -> W2`)** | **Bare-Metal C99 (`clang -O3 -march=native`)** | **`5,445 µs`** | **`3.62x faster`** (`28,744 B` binary) |

### 3. Real GPU Compute (`./target/release/ahsare gpu-bench`)
* **Adapter / Backend:** `NVIDIA GeForce RTX 3050 Ti Laptop GPU` (`Vulkan` via `wgpu 22.1`)
* **Full Two-Pass WGSL FFN Dispatch (`batch=8, dim=256, hidden=512`):** **`128 µs`** (`0.128 ms`), **`cosine_sim_vs_cpu = 1.000000`**
* **CUDA Export:** `./target/release/ahsare gpu-emit examples/ffn_t158.ahs --target cuda` emits `__shared__` SRAM-tiled `.cu` kernels ready for `nvcc`.

### 4. Hugging Face `.safetensors` 1.58-Bit Quantization (`./target/release/ahsare quantize --demo`)
* Parses `F32`, `BF16`, and `F16` `.safetensors` files directly in pure Rust (`crates/ahsare-safetensors`), quantizes layers to `BitMat158`:
* **`gate_proj` (`F32`) + `up_proj` (`BF16`) + `down_proj` (`F16`):** `1,572,864 B` FP32-equiv → **`98,316 B`** `t158` (**`16.00x` RAM reduction**, `min_cosine_sim = 0.933925` on demo weights; `>= 0.99` on BitNet ternary-clustered weights).

---

## AI-Agent MCP Server (`ahsare mcp`)

Connect Claude Code, Cursor, Antigravity, or Codex to Ahsare's compile-time prover, bare-metal/GPU compiler, and quantizer over JSON-RPC 2.0 `stdio`:

```json
{
  "mcpServers": {
    "ahsare": {
      "command": "/path/to/ahsare",
      "args": ["mcp"]
    }
  }
}
```
Exposed MCP tools: `ahsare_verify_kernel`, `ahsare_compile_kernel` (`c99` / `wgsl` / `cuda`), `ahsare_benchmark_matrix`, `ahsare_quantize_safetensors`.

---

## Quickstart from Source

Requires **Rust** (`rustc`/`cargo`), **`clang`**, and Linux windowing/Vulkan libs if building the GUI (`libxkbcommon-dev libwayland-dev libx11-dev libvulkan-dev`).

```bash
# 1. Run all 240 tests across 29 crates (0 warnings enforced)
RUSTFLAGS="-D warnings" cargo test --workspace -- --quiet

# 2. Verify AI-DSL kernels & emit WebGPU WGSL / CUDA .cu
cargo run --release -p ahsare-cli -- ai-check examples/ffn_t158.ahs
cargo run --release -p ahsare-cli -- gpu-emit examples/ffn_t158.ahs --target wgsl
cargo run --release -p ahsare-cli -- gpu-emit examples/ffn_t158.ahs --target cuda

# 3. Run real CPU T-MAC, GPU Vulkan WGSL, and SafeTensors benchmarks
cargo run --release -p ahsare-cli -- bench
cargo run --release -p ahsare-cli -- gpu-bench
cargo run --release -p ahsare-cli -- quantize --demo

# 4. Run bilingual Ahsare language examples or Studio IDE
cargo run --release -p ahsare-cli -- run examples/hello_en.ahs
cargo run --release -p ahsare-studio
```

---

## Honest Current Scope & Why GitHub Says "Rust 100%"

* **Why does GitHub's sidebar say `Rust 100%`?** GitHub counts the *compiler implementation language* (like `rust-lang/rust` or `ziglang/zig` during bootstrap); `.ahs` is a new programming language extension not yet registered in GitHub's upstream Linguist YAML dictionary (even with `.gitattributes` enabled).
* **Current Limitations (Tracked in [ROADMAP.md](ROADMAP.md)):**
  * CUDA `.cu` codegen is emitted cleanly for `nvcc` compilation rather than executing directly through an embedded `nvrtc` driver runtime inside Rust (live GPU execution uses cross-platform `wgpu` WGSL).
  * Built-in CLI token comparison uses a deterministic regex/subword heuristic (`scripts/bench_pytorch.py` supports optional external `torch` & `tiktoken` validation).
  * P2P gossip, CRDTs, R1CS enclave proofs, and Quantum state-vector simulation remain local CPU reference crates.

---

## Workspace Architecture (29 Crates)

| Layer | Crates |
| :--- | :--- |
| **AI-DSL, GPU, SafeTensors & Matrix** | `ahsare-matrix`, `ahsare-ai-dsl`, `ahsare-gpu`, `ahsare-safetensors`, `ahsare-mcp`, `ahsare-bench` |
| **Canonical AST & Types** | `ahsare-ast`, `ahsare-store`, `ahsare-types`, `ahsare-projection`, `ahsare-workspace` |
| **Verification & Synthesis** | `ahsare-contracts`, `ahsare-smt`, `ahsare-cegis`, `ahsare-pbe` |
| **Compilers & Execution** | `ahsare-jit`, `ahsare-codegen`, `ahsare-mlir`, `ahsare-llvm`, `ahsare-compiler`, `ahsare-packager`, `ahsare-polyglot` |
| **Runtime & Distributed** | `ahsare-runtime`, `ahsare-mesh`, `ahsare-net`, `ahsare-p2p` |
| **Language, CLI & Studio** | `ahsare-lang`, `ahsare-cli`, `ahsare-studio` |

---

## License, Community & Docs

- **License:** [Apache-2.0](LICENSE) · **Getting Started:** [docs/GETTING_STARTED.md](docs/GETTING_STARTED.md)
- **Contributing & Governance:** [CONTRIBUTING.md](CONTRIBUTING.md) · [SECURITY.md](SECURITY.md) · [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md) · [docs/GOOD_FIRST_ISSUES.md](docs/GOOD_FIRST_ISSUES.md)
- **Roadmap & Launch Posts:** [ROADMAP.md](ROADMAP.md) · [docs/LAUNCH_POSTS.md](docs/LAUNCH_POSTS.md)
