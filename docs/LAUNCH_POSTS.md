# Ahsare v3.0.0 Launch Drafts

> **Hazır Duyuru Metinleri:** Aşağıdaki taslakların tamamı `v3.0.0` (`--release`, AVX2 `vpshufb` T-MAC + gerçek Vulkan RTX 3050 Ti GPU + SafeTensors 1.58-bit + MCP sunucusu) gerçek ölçümleriyle güncellenmiştir. Repoyu **Public** yaptıktan sonra doğrudan kopyalayıp paylaşabilirsiniz.

---

## 1. Hacker News (`Show HN`)

**Title:** `Show HN: Ahsare v3.0 – 3-line AI-DSL compiling to AVX2 T-MAC, WebGPU WGSL, CUDA, SafeTensors & MCP (Rust)`

**Body:**
Hi HN! We built **Ahsare v3.0.0**, an open-source **29-crate Rust** compiler, matrix engine, and GPU Studio designed to shrink AI kernel code by **92.91% tokens** (`67` vs `945` for PyTorch+Triton), verify symbolic shapes at compile time, and emit zero-heap native binaries across CPU (`AVX2 vpshufb` / `ARM NEON`) and GPU (`wgpu` WGSL / CUDA `.cu`).

Here is a full fused RMSNorm + 1.58-bit ternary + SiLU FFN kernel in Ahsare:

```ahsare
@bare @noalloc @tile(64)
fn ffn[B,D,H](x:f16[B,D], w1:t158[D,H], w2:t158[H,D]) -> f16[B,D]:
    rms(x) |> (w1 ⊕ silu) |> w2
```

### Measured Hardware Results (`v3.0.0 --release`, `batch=8, dim=256, hidden=512, rank=32, 100 iters`)
- **CPU (`x86_64 AVX2 vpshufb`):**
  - **Memory:** `BitMat158` uses **`65,544` B** vs `1,048,576` B dense FP32 (**`16.00x` less RAM**).
  - **2-Layer Projection Pair:** `BitMat158 T-MAC` **`6,185 µs`** vs `DenseMatF32` `18,765 µs` (**`3.03x faster`**, `cos_sim = 0.999872`); `LowRankMat (r=32)`: **`3,862 µs`** (**`4.86x faster`**, `5.33x` less RAM).
  - **Full End-to-End FFN:** Bare-Metal C99 (`clang -O3 -march=native` T-MAC) **`5,445 µs`** vs Unfused Dense FP32 `19,693 µs` (**`3.62x faster`**, `28,744 B` binary).
- **Real GPU Execution (`wgpu` Vulkan on NVIDIA RTX 3050 Ti Laptop GPU):**
  - Full two-pass WGSL compute dispatch (`RMSNorm -> t158 W1 -> SiLU -> t158 W2`): **`128 µs`**, **`cosine_sim_vs_cpu = 1.000000`**.
- **Hugging Face `.safetensors` (`ahsare quantize`):** Pure-Rust `F32`/`BF16`/`F16` parser + `BitMat158` quantizer delivering **`16.00x` RAM reduction**.
- **AI-Agent MCP Server (`ahsare mcp`):** JSON-RPC 2.0 `stdio` server giving coding agents (`Claude`, `Cursor`, etc.) `ahsare_verify_kernel`, `ahsare_compile_kernel` (`c99`/`wgsl`/`cuda`), `ahsare_benchmark_matrix`, and `ahsare_quantize_safetensors`.

### Honest Scope & Caveats:
- Live GPU execution runs via portable `wgpu` WGSL; CUDA `.cu` emission targets external `nvcc` rather than embedding `nvrtc`.
- Built-in CLI token savings use a deterministic regex heuristic (`scripts/bench_pytorch.py` computes optional external `torch` & `tiktoken` numbers).
- GGUF support and full multi-layer Transformer KV-cache execution are planned next in `v3.1`.

Prebuilt binaries (Linux/macOS/Windows) + source: https://github.com/ocop0909/ahsare — we'd love benchmarks across Apple Silicon NEON / Metal and feedback!

---

## 2. Reddit `r/LocalLLaMA`

**Title:** `Ahsare v3.0: 3-line AI-DSL + AVX2 T-MAC + WebGPU WGSL + SafeTensors 1.58-bit quantizer + MCP server (3.6x faster CPU, 128µs Vulkan GPU, 16x less RAM)`

**Body:**
Hey r/LocalLLaMA! We just shipped **Ahsare v3.0.0** (Apache-2.0, 29 Rust crates, prebuilt Windows/macOS/Linux binaries + 1-line Linux install).

What's new in **v3.0.0**:
1. **CPU T-MAC (`AVX2 vpshufb` / `ARM NEON`):** 1.58-bit `BitMat158` weights use **`16.00x` less RAM** vs FP32 (`65,544` B vs `1,048,576` B) and run **`3.03x–3.62x` faster** (`5,445 µs` bare-metal C99 FFN vs `19,693 µs` unfused FP32, `cos_sim = 0.999872`).
2. **Real WebGPU (`wgpu`) & CUDA `.cu` Codegen (`gpu-bench` / `gpu-emit`):** Runs two-pass WGSL 1.58-bit FFN on a laptop RTX 3050 Ti (Vulkan) in **`128 µs`** with **`cosine_sim = 1.000000`** vs CPU, plus SRAM-tiled CUDA `.cu` emission.
3. **Pure-Rust `.safetensors` 1.58-Bit Quantizer (`ahsare quantize`):** Loads `F32`/`BF16`/`F16` weights and packs directly to `BitMat158` (**`16.00x` RAM reduction**).
4. **AI-Agent MCP Server (`ahsare mcp`):** Agents send **3 lines (`67` tokens vs `945` in PyTorch/Triton = `92.91%` reduction)** and get static shape verification + C99/WGSL/CUDA kernels.

Try it right away: `cargo run --release -p ahsare-cli -- bench` & `gpu-bench` & `quantize --demo`.
Repo: https://github.com/ocop0909/ahsare

---

## 3. Reddit `r/rust` & `r/ProgrammingLanguages`

**Title:** `Ahsare v3.0.0: 29-crate Rust compiler & Studio (AVX2 vpshufb T-MAC, wgpu WGSL compute, CUDA codegen, pure-Rust SafeTensors & MCP server)`

**Body:**
Hello fellow Rustaceans and PL builders! We just released **Ahsare v3.0.0** (Apache-2.0, 29 crates, **240 passing tests**, strictly enforced `RUSTFLAGS="-D warnings"`).

Highlights in v3.0.0:
- **`ahsare-matrix` & `ahsare-ai-dsl`:** 64-col-blocked K-pair `BitMat158` with `_mm256_shuffle_epi8` / `vqtbl1q_s8` T-MAC SIMD (`3.03x` faster than dense FP32 at `16x` less RAM), compile-time symbolic shape prover (`92.91%` token reduction), and `-O3 -march=native` C99 compiler (`3.62x` faster FFN).
- **`ahsare-gpu`:** Real `wgpu 22.1` WGSL compute execution (**`128 µs`** on RTX 3050 Ti Vulkan, `cosine_sim = 1.000000`) + CUDA `.cu` emitter.
- **`ahsare-safetensors` & `ahsare-mcp`:** Zero-extra-dependency Hugging Face `.safetensors` (`F32`/`BF16`/`F16`) parser/quantizer and JSON-RPC 2.0 `stdio` MCP server for AI agents.
- **Prebuilt Releases:** Windows, macOS Apple Silicon, and Linux binaries with `scripts/install.sh` and `docs/GETTING_STARTED.md`.

Repo: https://github.com/ocop0909/ahsare

---

## 4. X (Twitter)

### English Thread:
1/5 **Ahsare v3.0.0** is live! An Apache-2.0, 29-crate Rust compiler & Studio that compiles 3-line AI kernels into **AVX2 T-MAC CPU**, **real WebGPU (`wgpu` WGSL)**, **CUDA `.cu`**, **1.58-bit SafeTensors**, and an **MCP server for AI agents**. 🧵👇

2/5 Express an entire RMSNorm + 1.58-bit + SiLU FFN in 3 lines instead of 55+ lines of PyTorch/Triton (**92.91% fewer LLM tokens**: `67` vs `945`):
```ahsare
@bare @noalloc @tile(64)
fn ffn[B,D,H](x:f16[B,D], w1:t158[D,H], w2:t158[H,D]) -> f16[B,D]:
    rms(x) |> (w1 ⊕ silu) |> w2
```

3/5 Verified hardware numbers (`batch=8, dim=256, hidden=512`):
• CPU `BitMat158` T-MAC AVX2: **`6,185 µs`** (`3.03x` faster than FP32, **`16x` less RAM**, `cos=0.999872`)
• Bare-Metal C99 (`-O3`): **`5,445 µs`** (**`3.62x` faster** than dense FFN)
• Real Vulkan GPU (`wgpu` RTX 3050 Ti): **`128 µs`** (**`cos=1.000000`** vs CPU!)

4/5 Plus: pure-Rust `.safetensors` (`F32`/`BF16`/`F16`) -> 1.58-bit quantizer (`16x` RAM savings), and `ahsare mcp` so Claude/Cursor/Codex can compile & verify kernels over `stdio`. Zero warnings across 240 tests (`-D warnings`).

5/5 No Rust installed? Grab prebuilt Windows/macOS/Linux binaries from Releases or check `docs/GETTING_STARTED.md`:
https://github.com/ocop0909/ahsare 🚀

### Turkish Thread:
1/5 Açık kaynaklı **Ahsare v3.0.0** yayında! 29 Rust kasasıyla 3 satırlık AI kodunu **AVX2 T-MAC CPU**, **gerçek WebGPU (`wgpu` Vulkan) GPU**, **CUDA `.cu`**, **1.58-bit SafeTensors** ve **AI Ajan MCP sunucusuna** derleyen ekosistem. 🧵👇

2/5 55+ satır PyTorch/Triton yerine 3 satırda sıfır-heap FFN (**%92.91 daha az AI token'ı**: `945` → `67`):
```ahsare
@bare @noalloc @tile(64)
fn ffn[B,D,H](x:f16[B,D], w1:t158[D,H], w2:t158[H,D]) -> f16[B,D]:
    rms(x) |> (w1 ⊕ silu) |> w2
```

3/5 Gerçek donanım ölçümleri (`batch=8, dim=256, hidden=512`):
• CPU `BitMat158` AVX2 T-MAC: **`6,185 µs`** (`3.03x` hızlı, **`16x` az RAM**, `cos=0.999872`)
• Yalın `-O3` C99 FFN: **`5,445 µs`** (**`3.62x` hızlı**)
• Gerçek Vulkan GPU (RTX 3050 Ti): **`128 µs`** (**`cos=1.000000`**!)

4/5 Ayrıca saf Rust Hugging Face `.safetensors` (`F32`/`BF16`/`F16`) 1.58-bit sıkıştırıcı (`16x` bellek düşüşü) ve Claude/Cursor/Antigravity uyumlu `ahsare mcp` sunucusu! 29 kasada 240 test, 0 uyarı.

5/5 Rust kurmadan Windows/macOS/Linux hazır ikilileri indirip 60 saniyede dene:
https://github.com/ocop0909/ahsare 🚀

---

## 5. LinkedIn

### English & Turkish Summary:
**Open-Sourcing Ahsare v3.0.0: 3-Line Token-Minimal AI-DSL Compiling to AVX2 T-MAC, Real WebGPU/Vulkan (`128 µs`), CUDA `.cu`, 1.58-Bit `SafeTensors`, & AI-Agent MCP**

**Ahsare v3.0.0** (Apache-2.0, 29 Rust crates, 240 verified tests with zero compiler warnings) is now ready with prebuilt Windows, macOS Apple Silicon, and Linux binaries:
- **92.91% LLM Token Reduction** (`67` vs `945` tokens vs PyTorch+Triton) with static compile-time symbolic shape verification.
- **`16.00x` RAM Reduction + `3.03x–3.62x` CPU Speedup** via AVX2 `vpshufb` / ARM NEON T-MAC `BitMat158`.
- **Real Cross-Vendor GPU Compute (`128 µs` Vulkan `wgpu` dispatch, `cos_sim = 1.000000`)** + SRAM-tiled NVIDIA CUDA `.cu` emission.
- **Hugging Face `.safetensors` Quantizer + `ahsare mcp` Server** for autonomous coding agents.

https://github.com/ocop0909/ahsare
