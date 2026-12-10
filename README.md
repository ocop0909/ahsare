# Ahsare v2.1.0

[![CI](https://github.com/ocop0909/ahsare/actions/workflows/ci.yml/badge.svg)](https://github.com/ocop0909/ahsare/actions/workflows/ci.yml)
[![License: Apache-2.0](https://img.shields.io/badge/License-Apache--2.0-blue.svg)](LICENSE)
[![Rust: Zero Warnings](https://img.shields.io/badge/Rust-0%20warnings%20(%2DD)-orange.svg)](CONTRIBUTING.md)

**Ahsare** is an open-source, **26-crate Rust compiler, matrix runtime, and GPU desktop IDE workspace** featuring a token-minimal AI-DSL designed to cut LLM prompt token overhead by **92.91%**, prove tensor shapes statically before codegen, and compile quantized/tiled inference kernels down to zero-heap-allocation native binaries (`clang -O3 -march=native`).

> **Türkçe Özet:** **Ahsare v2.1.0**, yapay zekâların çok daha az token harcayarak (**%92.91 tasarruf**) hatasız donanım kodu üretmesi için Rust ile sıfırdan inşa edilmiş 26 modüler kasalık dil, derleyici ve `eframe`+`wgpu` tabanlı stüdyo (`Ahsare Studio`) ekosistemidir. Detaylı dil spesifikasyonu için [docs/SPECIFICATION.md](docs/SPECIFICATION.md) ve yol haritası için [ROADMAP.md](ROADMAP.md) belgelerine bakabilirsiniz.

---

## 3-Line Fused FFN vs. PyTorch + Triton

Writing custom zero-allocation RMSNorm + 1.58-bit ternary FFN kernels in PyTorch & Triton requires verbose stride arithmetic, packing helpers, and shape assertions (`945` subword tokens in `crates/ahsare-ai-dsl`). In Ahsare, the complete kernel is **3 lines (`67` tokens — 92.91% reduction)**:

```ahsare
@bare @noalloc @tile(64)
fn ffn[B,D,H](x:f16[B,D], w1:t158[D,H], w2:t158[H,D]) -> f16[B,D]:
    rms(x) |> (w1 ⊕ silu) |> w2
```

- **Compile-Time Symbolic Shape Proof (`ahsare-ai-dsl::proof`):** Statically verifies `[B,D] -> rms -> [B,D] -> w1[D,H] -> [B,H] -> silu -> [B,H] -> w2[H,D] -> [B,D]` before emitting code.
- **Zero-Heap Bare-Metal Emission (`ahsare-ai-dsl::codegen`):** Generates `restrict`-qualified C99 with static L1-resident scratch buffers and compiles via `clang -O3 -march=native` to a `32,960`-byte native executable.

---

## Verified Apples-to-Apples Benchmarks

Measured directly via `./target/release/ahsare bench` on `x86_64` Linux (`batch = 8, dim = 256, hidden = 512, rank = 32`, **2 untimed warmup + 100 timed iterations**, identical deterministic PRNG weights & inputs across every engine):

### [1] Subword Token Overhead (`PYTORCH_FFN_REF` vs `AHSARE_FFN_V2`)
| Representation | Token Count | Reduction |
| :--- | ---: | ---: |
| PyTorch + Triton Reference (`55+` lines) | `945` | baseline |
| **Ahsare AI-DSL (`3` lines)** | **`67`** | **`92.91%` fewer tokens** |

### [2] Weight Memory Footprint (`W1[256, 512] + W2[512, 256]`)
| Matrix Representation | Memory Footprint | RAM Reduction (vs FP32) | Notes |
| :--- | ---: | ---: | :--- |
| `DenseMatF32` (baseline `f32`) | `1,048,576` B | `1.00x` | Row-major dense FP32 |
| **`BitMat158` (`t158`, 2-bit packed)** | **`65,544` B** | **`16.00x`** | 4 weights/byte `{-1, 0, +1}` + `f32` scale |
| **`LowRankMat` (`lr`, `rank = 32`)** | **`196,608` B** | **`5.33x`** | Factorized `U[D,r] · V[r,H]` |
| `SparseZeroSkipMat` (`sp24`, 2:4 CSR) | `792,592` B | `1.32x` | `50.00%` structured sparsity + CSR indices |

### [3A] 2-Layer Projection Pair (`W1[D,H] + W2[H,D]`, 100 iters, CPU)
| Engine | Elapsed (100 iters) | Speedup vs Dense |
| :--- | ---: | ---: |
| `DenseMatF32` (auto-vectorized FP32) | `17,316 µs` | `1.00x` |
| **`LowRankMat` (`rank = 32`, `U·V`)** | **`3,692 µs`** | **`4.69x faster`** |
| `BitMat158` (row-major branchless LUT add-only) | `36,613 µs` | `0.47x` (`16x` less RAM) |
| `SparseZeroSkipMat` (`2:4 CSR` zero-skip) | `59,509 µs` | `0.29x` |

### [3B] Full End-to-End FFN (`RMSNorm -> W1 -> SiLU -> W2`, 100 iters, CPU)
| Engine | Elapsed (100 iters) | Binary Size |
| :--- | ---: | ---: |
| `DenseMatF32` Unfused FFN (baseline) | `18,845 µs` | — |
| Rust `FusedFfnKernel` (`t158` L1-tiled) | `37,766 µs` | — |
| Bare-Metal C99 (`clang -O3 -march=native`, `t158`) | `59,720 µs` | `32,960` B |

---

## Quickstart

Requires **Rust** (`rustc`/`cargo`), **`clang`**, and Linux windowing/Vulkan libs if building the GUI (`libxkbcommon-dev libwayland-dev libx11-dev libvulkan-dev` on Debian/Ubuntu).

```bash
# 1. Run all 212 tests across 26 crates with zero warnings allowed
RUSTFLAGS="-D warnings" cargo test --workspace -- --quiet

# 2. Run the full apples-to-apples token / RAM / CPU benchmark suite
cargo run --release -p ahsare-cli -- bench

# 3. Launch Ahsare Studio (GPU desktop IDE) or run headless smoke verification
cargo run --release -p ahsare-studio
cargo run --release -p ahsare-studio -- --headless-check
```

---

## What Works Today vs. Honest Limitations

**Verified & Shipping in `v2.1.0` (`212` tests passing, `--headless-check` green):**
- Token-minimal AI-DSL parser, compile-time symbolic shape prover, subword savings analyzer, and `-O3 -march=native` C99 bare-metal emitter (`ahsare-ai-dsl`).
- `DenseMatF32`, row-major branchless LUT `BitMat158`, `2:4` `SparseZeroSkipMat`, `LowRankMat`, and zero-alloc L1-tiled `FusedFfnKernel` (`ahsare-matrix`).
- Canonical BLAKE3 Merkle-DAG binary ASTs (`.ahsr`), Clean Code / Mermaid / Math / Diff projections (`ahsare-ast`, `ahsare-store`, `ahsare-projection`).
- Cranelift `0.116` JIT hot-patching measured at **`0.046 ms`**, pure-Rust SMT solver & CEGIS synthesis, Wasm 1.0 `.wasm` + LLVM IR + C89 + OpenQASM 3.0 emitters, and bilingual TR/EN `ahsare-lang` interpreter & HTTP server.
- `eframe` + `wgpu` desktop IDE (`ahsare-studio`) with 4 workspaces (`AI Bare-Metal`, `Living World`, `Code Editor`, `Advanced Lab`).

**Current Limitations (No Hype — Tracked in [ROADMAP.md](ROADMAP.md)):**
- CPU kernels rely on portable auto-vectorized Rust/C99 loops without hand-written AVX2 (`vpshufb`) or ARM NEON (`vtbl`) intrinsics yet; as shown above, AVX-vectorized `DenseMatF32` (`17.3 ms`) is still faster on raw throughput than portable packed `BitMat158` (`36.6 ms`).
- No GPU execution backend yet (CUDA / Metal / WGSL compute kernels are planned for `v2.2+`).
- Token comparison uses a deterministic regex/subword heuristic rather than linking Python `tiktoken`.
- Bare-metal C codegen accumulates internally in `f32` even when `f16` appears in the AI-DSL signature.
- P2P gossip, CRDTs, hardware enclave R1CS/MPC-in-the-head, and Quantum state-vector primitives are local CPU reference engines.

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
- **Contributing:** See [CONTRIBUTING.md](CONTRIBUTING.md) and starter tasks in [docs/GOOD_FIRST_ISSUES.md](docs/GOOD_FIRST_ISSUES.md)
- **Roadmap:** See [ROADMAP.md](ROADMAP.md) and launch drafts in [docs/LAUNCH_POSTS.md](docs/LAUNCH_POSTS.md)
