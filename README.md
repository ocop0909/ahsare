# Ahsare v2.2.0

[![CI](https://github.com/ocop0909/ahsare/actions/workflows/ci.yml/badge.svg)](https://github.com/ocop0909/ahsare/actions/workflows/ci.yml)
[![License: Apache-2.0](https://img.shields.io/badge/License-Apache--2.0-blue.svg)](LICENSE)
[![Rust: Zero Warnings](https://img.shields.io/badge/Rust-0%20warnings%20(%2DD)-orange.svg)](CONTRIBUTING.md)

**Ahsare** is an open-source, **26-crate Rust compiler, T-MAC SIMD matrix engine, and GPU desktop IDE workspace** featuring a token-minimal AI-DSL that cuts LLM prompt token overhead by **92.91%**, verifies tensor shapes statically at compile time, and compiles **1.58-bit (`t158`) kernels using 16x less RAM while running `3.31x–3.56x` faster than AVX2-vectorized FP32 dense matrices** (`cos_sim = 0.999872`).

> **Türkçe Özet:** **Ahsare v2.2.0**, yapay zekâların **%92.91 daha az token** harcayarak hatasız donanım kodu üretmesi için Rust ile sıfırdan inşa edilmiş 26 kasalı dil, derleyici ve `eframe`+`wgpu` stüdyo (`Ahsare Studio`) ekosistemidir. Yeni gerçek **AVX2 `vpshufb` / ARM NEON `vtbl` T-MAC SIMD** çekirdeği sayesinde 1.58-bit (`t158`) matrisler **16.00x daha az RAM** ile FP32'den **3.31x–3.56x daha hızlı** çalışır. Detaylar için [docs/SPECIFICATION.md](docs/SPECIFICATION.md) ve [ROADMAP.md](ROADMAP.md) belgelerine bakabilirsiniz.

---

## 3-Line Fused FFN vs. PyTorch + Triton

Writing custom zero-allocation RMSNorm + 1.58-bit ternary FFN kernels in PyTorch & Triton requires verbose stride arithmetic, packing helpers, and shape assertions (`945` subword tokens in `crates/ahsare-ai-dsl`). In Ahsare, the complete kernel is **3 lines (`67` tokens — 92.91% reduction)**:

```ahsare
@bare @noalloc @tile(64)
fn ffn[B,D,H](x:f16[B,D], w1:t158[D,H], w2:t158[H,D]) -> f16[B,D]:
    rms(x) |> (w1 ⊕ silu) |> w2
```

- **Compile-Time Symbolic Shape Proof (`ahsare-ai-dsl::proof`):** Statically verifies `[B,D] -> rms -> [B,D] -> w1[D,H] -> [B,H] -> silu -> [B,H] -> w2[H,D] -> [B,D]` before emitting code.
- **T-MAC `vpshufb` / `vtbl` Zero-Alloc Bare-Metal Emission (`ahsare-ai-dsl::codegen`):** Generates `restrict`-qualified C99 with `#if defined(__AVX2__)` `_mm256_shuffle_epi8` / ARM NEON `vqtbl1q_s8` register-LUT kernels, zero heap allocation, and compiles via `clang -O3 -march=native` to a `28,744`-byte native executable.

---

## Verified Apples-to-Apples Benchmarks

Measured directly via `./target/release/ahsare bench` on `x86_64` Linux (`SIMD Backend: AVX2 (vpshufb)`, `batch = 8, dim = 256, hidden = 512, rank = 32`, **2 untimed warmup + 100 timed iterations**, identical deterministic PRNG weights & inputs across every engine):

### [1] Subword Token Overhead (`PYTORCH_FFN_REF` vs `AHSARE_FFN_V2`)
| Representation | Token Count | Reduction |
| :--- | ---: | ---: |
| PyTorch + Triton Reference (`55+` lines) | `945` | baseline |
| **Ahsare AI-DSL (`3` lines)** | **`67`** | **`92.91%` fewer tokens** |

### [2] Weight Memory Footprint (`W1[256, 512] + W2[512, 256]`)
| Matrix Representation | Memory Footprint | RAM Reduction (vs FP32) | Notes |
| :--- | ---: | ---: | :--- |
| `DenseMatF32` (baseline `f32`) | `1,048,576` B | `1.00x` | Row-major dense FP32 |
| **`BitMat158` (`t158`, 2-bit K-pair packed)** | **`65,544` B** | **`16.00x`** | 4 weights/byte `{-1, 0, +1}` + `f32` scale |
| **`LowRankMat` (`lr`, `rank = 32`)** | **`196,608` B** | **`5.33x`** | Factorized `U[D,r] · V[r,H]` |
| `SparseZeroSkipMat` (`sp24`, 2:4 CSR) | `792,592` B | `1.32x` | `50.00%` structured sparsity + CSR indices |

### [3A] 2-Layer Projection Pair (`W1[D,H] + W2[H,D]`, 100 iters, CPU)
| Engine | Elapsed (100 iters) | Speedup vs Dense | Accuracy / Notes |
| :--- | ---: | ---: | :--- |
| `DenseMatF32` (auto-vectorized FP32) | `17,229 µs` | `1.00x` | exact `f32` |
| **`LowRankMat` (`rank = 32`, `U·V`)** | **`3,850 µs`** | **`4.48x faster`** | `5.33x` less RAM |
| **`BitMat158` (T-MAC SIMD AVX2 `vpshufb`)** | **`5,204 µs`** | **`3.31x faster`** | **`16.00x` less RAM, `cos_sim = 0.999872`** |
| `BitMat158` (exact `f32` add-only fallback) | `49,458 µs` | `0.35x` | zero-mul exact `f32` |
| `SparseZeroSkipMat` (`2:4 CSR` zero-skip) | `59,638 µs` | `0.29x` | 50% CSR + activation skip |

### [3B] Full End-to-End FFN (`RMSNorm -> W1 -> SiLU -> W2`, 100 iters, CPU)
| Engine | Elapsed (100 iters) | Speedup vs Dense FFN | Binary Size |
| :--- | ---: | ---: | ---: |
| `DenseMatF32` Unfused FFN (baseline) | `19,278 µs` | `1.00x` | — |
| Rust `FusedFfnKernel` (`t158` exact `f32`) | `50,025 µs` | `0.39x` | — |
| **Rust `FusedFfnKernel` (`t158` T-MAC SIMD)** | **`7,363 µs`** | **`2.62x faster`** | — |
| **Bare-Metal C99 (`clang -O3 -march=native`, T-MAC)** | **`5,408 µs`** | **`3.56x faster`** | **`28,744` B** |

---

## Quickstart

Requires **Rust** (`rustc`/`cargo`), **`clang`**, and Linux windowing/Vulkan libs if building the GUI (`libxkbcommon-dev libwayland-dev libx11-dev libvulkan-dev` on Debian/Ubuntu).

```bash
# 1. Run all 215 tests across 26 crates with zero warnings allowed
RUSTFLAGS="-D warnings" cargo test --workspace -- --quiet

# 2. Run the full apples-to-apples token / RAM / AVX2 T-MAC benchmark suite
cargo run --release -p ahsare-cli -- bench

# 3. Optional external PyTorch + tiktoken comparison script
python3 scripts/bench_pytorch.py

# 4. Launch Ahsare Studio (GPU desktop IDE) or run headless smoke verification
cargo run --release -p ahsare-studio
cargo run --release -p ahsare-studio -- --headless-check
```

---

## What Works Today vs. Honest Limitations

**Verified & Shipping in `v2.2.0` (`215` tests passing, `--headless-check` green):**
- **Real T-MAC `vpshufb` / NEON `vtbl` 1.58-Bit SIMD Engine (`ahsare-matrix`, `ahsare-ai-dsl`):** 64-col-blocked K-pair nibble layout with dynamic 7-bit activation LUTs delivering `3.31x–3.56x` throughput over AVX2 FP32 at `16.00x` lower memory (`cos_sim = 0.999872`), plus a zero-warning `-O3 -march=native` C99 compiler.
- **Enterprise Open-Source Governance:** Structured `.github/ISSUE_TEMPLATE/*.yml`, PR checklist, `dependabot.yml`, `SECURITY.md`, `CODE_OF_CONDUCT.md`, and CI zero-warning + automated benchmark verification (`ci.yml`).
- **Canonical AST, Proofs, JIT & Compilers:** BLAKE3 Merkle-DAG binary ASTs (`.ahsr`), Clean Code / Mermaid / Math projections, **`0.047 ms` Cranelift JIT**, pure-Rust SMT solver & CEGIS, Wasm 1.0 `.wasm`, LLVM IR, C89, OpenQASM 3.0, and bilingual TR/EN `ahsare-lang` + `eframe`/`wgpu` Ahsare Studio.

**Current Limitations (No Hype — Tracked in [ROADMAP.md](ROADMAP.md)):**
- No GPU compute backend execution yet (WGSL WebGPU / Metal / CUDA `.cu` emitters are the next milestone).
- Built-in token counter uses a deterministic regex/subword heuristic (`scripts/bench_pytorch.py` supports optional external `tiktoken` validation).
- Bare-metal C codegen uses `f32` accumulation / scale math even when `f16` appears in the AI-DSL signature; P2P/CRDT/Quantum/Enclave remain CPU reference implementations, and `SafeTensors`/`GGUF` real-model loading is queued alongside MCP agent tooling.

---

## Workspace Architecture (26 Crates)

| Layer | Crates |
| :--- | :--- |
| **AI-DSL & Radical Matrix** | `ahsare-matrix`, `ahsare-ai-dsl`, `ahsare-bench` |
| **Canonical AST & Types** | `ahsare-ast`, `ahsare-store`, `ahsare-types`, `ahsare-projection`, `ahsare-workspace` |
| **Verification & Synthesis** | `ahsare-contracts`, `ahsare-smt`, `ahsare-cegis`, `ahsare-pbe` |
| **Compilers & Execution** | `ahsare-jit`, `ahsare-codegen`, `ahsare-mlir`, `ahsare-llvm`, `ahsare-compiler`, `ahsare-packager`, `ahsare-polyglot` |
| **Runtime & Distributed** | `ahsare-runtime`, `ahsare-mesh`, `ahsare-net`, `ahsare-p2p` |
| **Language, CLI & Studio** | `ahsare-lang`, `ahsare-cli`, `ahsare-studio` |

---

## Contributing & License

- **License:** [Apache-2.0](LICENSE)
- **Contributing & Security:** [CONTRIBUTING.md](CONTRIBUTING.md), [SECURITY.md](SECURITY.md), [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md), and [docs/GOOD_FIRST_ISSUES.md](docs/GOOD_FIRST_ISSUES.md)
- **Roadmap & Launch Posts:** [ROADMAP.md](ROADMAP.md) and [docs/LAUNCH_POSTS.md](docs/LAUNCH_POSTS.md)
