# Ahsare v2.1.0 Launch Drafts

> **Hazır Duyuru Metinleri:** Aşağıdaki taslakların tamamı `v2.1.0` (`--release`) ile ölçülmüş gerçek donanım benchmark sonuçlarıyla doldurulmuştur. GitHub deposunu **Public** yaptıktan ve `v2.1.0` Release derlemeleri yeşile döndükten sonra doğrudan kopyalayıp paylaşabilirsiniz.

---

## 1. Hacker News (`Show HN`)

**Title:** `Show HN: Ahsare – Token-minimal DSL & Rust compiler for 1.58-bit & tiled FFN kernels`

**Body:**
Hi HN! We built **Ahsare**, a modular 26-crate Rust workspace and domain-specific language designed to cut LLM prompt token overhead and enforce static tensor invariants across quantized matrix pipelines.

Writing custom PyTorch + Triton kernels for 1.58-bit ternary (`{-1, 0, +1}`) quantization, 2:4 sparsity, and L1-tiled RMSNorm typically takes dozens of lines of indexing boilerplate. In Ahsare's AI-DSL, an entire zero-allocation fused FFN kernel fits in 3 lines:

```ahsare
@bare @noalloc @tile(64)
fn ffn[B,D,H](x:f16[B,D], w1:t158[D,H], w2:t158[H,D]) -> f16[B,D]:
    rms(x) |> (w1 ⊕ silu) |> w2
```

### Measured Benchmarks (`batch=8, dim=256, hidden=512, rank=32, 100 iters, CPU`)

```text
========================================================================================
                   AHSARE v2.1 BARE-METAL & TOKEN-SAVINGS BENCHMARK SUITE                
========================================================================================
Configuration: batch = 8, dim = 256, hidden = 512, rank = 32, iters = 100
----------------------------------------------------------------------------------------
 [1] SUBWORD TOKEN SAVINGS (vs PyTorch/Standard LLM Tokenizer)
     PyTorch Tokens:         945
     Ahsare Tokens:           67
     Token Savings:       92.91%
----------------------------------------------------------------------------------------
 [2] MEMORY FOOTPRINT & RAM REDUCTION FACTORS
     Dense Baseline:     1048576 bytes
     BitMat 1.58-bit:      65544 bytes (RAM Reduction: 16.00x)
     Sparse Zero-Skip:    792592 bytes (Sparsity: 50.00%, RAM Reduction: 1.32x)
     Low-Rank Factor:     196608 bytes (RAM Reduction: 5.33x)
----------------------------------------------------------------------------------------
 [3A] 2-LAYER PROJECTION PAIR (W1[D,H] + W2[H,D], 100 iters, no activation)
     DenseMatF32:                      17316 µs
     BitMat158 (add-only):             36613 µs
     SparseZeroSkip (2:4 CSR):         59509 µs
     LowRankMat (rank=32):              3692 µs
----------------------------------------------------------------------------------------
 [3B] FULL END-TO-END FFN (RMSNorm -> W1 -> SiLU -> W2, 100 iters)
     DenseMatF32 Unfused FFN:                          18845 µs
     Rust FusedFfnKernel (t158 L1-tiled):              37766 µs
     Bare-Metal C99 (clang -O3 -march=native, t158 L1-tiled):    59720 µs (Binary: 32960 bytes)
========================================================================================
```

### Key Engineering Pieces:
- **Compile-Time Symbolic Shape Prover (`ahsare-ai-dsl`):** Verifies symbolic dimension propagation (`[B,D] -> [B,H] -> [B,D]`) and return shapes before codegen.
- **Branchless Add-Only `BitMat158`, 2:4 CSR, Low-Rank (`U·V`), and L1-Tiled `FusedFfnKernel` (`ahsare-matrix`):** Packs 4 ternary weights per byte (`16.00x` RAM reduction vs FP32) and cuts matmul latency `4.69x` (`3,692 µs` vs `17,316 µs`) via low-rank factorization.
- **Cranelift JIT & Bare-Metal C99 (`ahsare-jit`, `ahsare-ai-dsl`):** `0.046 ms` Cranelift function hot-patching, plus standalone `clang -O3 -march=native` zero-heap-allocation binary emission (`32,960` bytes).
- **Ahsare Studio (`ahsare-studio`):** GPU-accelerated IDE (`eframe` + `wgpu`) backed by canonical BLAKE3 Merkle-DAG binary ASTs (`.ahsr`) and live Clean Code projection.

### Honest Current Limitations:
- CPU kernels currently rely on portable auto-vectorized Rust/C99 loops without hand-written AVX2 (`vpshufb`) or ARM NEON (`vtbl`) intrinsics yet — which is why unpacked `DenseMatF32` (auto-vectorized AVX FMA) is still faster than packed `BitMat158` (`17.3 ms` vs `36.6 ms` across 100 iterations) even though `BitMat158` uses 16x less RAM. Hand-tuned SIMD and WGSL/CUDA GPU backends are on our `v2.2` roadmap.
- Subword token counts use a deterministic regex-based BPE-style estimator rather than linking CPython `tiktoken`.
- Bare-metal C codegen accumulates in `f32` for numerical stability when `f16` is declared in the kernel signature.

Repo: https://github.com/ocop0909/ahsare — feedback, benchmarks, and PRs are very welcome!

---

## 2. Reddit `r/LocalLLaMA`

**Title:** `Ahsare v2.1: Token-minimal AI-DSL & Rust workspace for 1.58-bit ternary FFNs (16x RAM vs FP32, 92.91% LLM token reduction)`

**Body:**
Hey r/LocalLLaMA! If you've been exploring 1.58-bit ternary (`BitNet` style), 2:4 sparsity, and low-rank decomposition (`U · V`), you know how verbose Triton/PyTorch kernel code gets when expressing simple fused FFN blocks.

We just released **Ahsare v2.1.0**, an open-source 26-crate Rust compiler & matrix workspace with a token-minimal DSL designed for LLM-authored and human-audited AI kernels:

```ahsare
@bare @noalloc @tile(64)
fn ffn[B,D,H](x:f16[B,D], w1:t158[D,H], w2:t158[H,D]) -> f16[B,D]:
    rms(x) |> (w1 ⊕ silu) |> w2
```

### Measured Highlights (`batch=8, dim=256, hidden=512, rank=32, 100 iters, CPU`):
- **Token Savings:** `67` tokens vs `945` tokens for an equivalent PyTorch + Triton reference (**92.91% token reduction**).
- **1.58-bit `BitMat158` (`t158`):** `65,544` bytes vs `1,048,576` bytes Dense FP32 (**16.00x RAM reduction** vs FP32, `8.00x` vs FP16) with branchless LUT add-only math.
- **Low-Rank (`lr`, `rank=32`):** `196,608` bytes (**5.33x RAM reduction**) and **`3,692 µs`** vs `17,316 µs` Dense FP32 (**4.69x faster**).
- **2:4 Structured Sparse (`sp24`):** `792,592` bytes (`50.00%` sparsity, `1.32x` RAM reduction) with weight + activation zero-skipping.
- **Full 2-Layer FFN (100 iters):** Unfused Dense FFN: `18,845 µs` | Rust L1-Tiled Fused `t158` FFN: `37,766 µs` | Bare-Metal C99 (`-O3 -march=native`, 32,960 B binary): `59,720 µs`.

**Caveat:** `BitMat158` saves 16x RAM today, but our portable bit-unpacking CPU loop is still ~2x slower than AVX-vectorized FP32 dense matmul until hand-written AVX2 `vpshufb` / NEON `vtbl` LUT kernels land in `v2.2` (tracked as Good First Issues!).

Try it locally in one command:
`cargo run --release -p ahsare-cli -- bench`

Repo: https://github.com/ocop0909/ahsare

---

## 3. Reddit `r/ProgrammingLanguages` & `r/rust`

**Title:** `Ahsare v2.1.0: A 26-crate Rust compiler & GPU Studio workspace with symbolic shape proofs, Cranelift JIT, and bare-metal C99 codegen`

**Body:**
Hello fellow Rustaceans and PL enthusiasts! Today we're sharing **Ahsare v2.1.0**, an experimental programming language, compiler, and desktop IDE built across 26 modular crates in pure Rust (strictly enforced `RUSTFLAGS="-D warnings"`, **212 passing unit tests**).

### Architecture Highlights:
1. **Canonical Merkle-DAG AST (`ahsare-ast`, `ahsare-store`):** De Bruijn canonicalized BLAKE3 Merkle-DAG binary ASTs (`.ahsr`) with rename-invariant semantic hashing and Clean Code Projection (`ahsare-projection`).
2. **Compile-Time Symbolic Shape Prover (`ahsare-ai-dsl::proof`):** Rejects mismatched tensor dimensions (`[B,D] -> w1[D,H] -> w2[H,D] -> [B,D]`) before codegen, condensing PyTorch+Triton boilerplate by **92.91%** (`67` vs `945` tokens).
3. **Sub-Millisecond Cranelift JIT (`ahsare-jit`) + Bare-Metal C99 (`ahsare-ai-dsl`):** Hot-patches functions in `0.046 ms` via Cranelift `0.116`, or compiles zero-heap-allocation `-O3 -march=native` standalone binaries (`32,960` bytes; `59,720 µs` for 100 FFN iters vs `37,766 µs` in Rust `FusedFfnKernel` and `3,692 µs` for `LowRankMat`).
4. **Pure-Rust SMT, Time-Travel Runtime & Desktop Studio (`ahsare-smt`, `ahsare-runtime`, `ahsare-studio`):** Includes copy-on-write state snapshots, `eframe` + `wgpu` GUI IDE, WebAssembly 1.0 `.wasm` emitter, and LLVM IR/cross-target bundlers.

Check out `CONTRIBUTING.md`, `ROADMAP.md`, and `docs/GOOD_FIRST_ISSUES.md` if you'd like to contribute (e.g., AVX2/NEON `BitMat158` intrinsics, WGSL compute shaders, or IEEE-754 `f16` support).

Repo: https://github.com/ocop0909/ahsare

---

## 4. X (Twitter)

### English Thread:
1/5 Introducing **Ahsare v2.1.0** — an open-source, 26-crate Rust compiler & Studio workspace with a token-minimal AI-DSL for 1.58-bit ternary matrices, low-rank factorization, and zero-alloc compilation. 🧵👇

2/5 Express an entire RMSNorm + 1.58-bit ternary + SiLU FFN in 3 lines instead of 55+ lines of PyTorch/Triton (**92.91% fewer LLM tokens**: `67` vs `945`):
```ahsare
@bare @noalloc @tile(64)
fn ffn[B,D,H](x:f16[B,D], w1:t158[D,H], w2:t158[H,D]) -> f16[B,D]:
    rms(x) |> (w1 ⊕ silu) |> w2
```

3/5 Verified CPU numbers (`batch=8, dim=256, hidden=512, rank=32, 100 iters`):
• `BitMat158`: **16.00x less RAM** (`65,544` vs `1,048,576` B)
• `LowRank (r=32)`: **5.33x less RAM** & **4.69x faster** (`3,692 µs` vs `17,316 µs`)
• Bare-metal `-O3` binary: `32,960` bytes

4/5 Plus **Ahsare Studio**: GPU-accelerated (`eframe` + `wgpu`) IDE over BLAKE3 Merkle-DAG binary ASTs, `0.046 ms` Cranelift JIT hot-patching, Wasm 1.0 + LLVM IR emission, and 212 passing tests (`RUSTFLAGS="-D warnings"`).

5/5 Next up on `ROADMAP.md`: hand-tuned AVX2 `vpshufb` & NEON `vtbl` intrinsics (so `BitMat158` beats AVX2 dense on compute too!) and WGSL/CUDA backends. Explore & contribute: https://github.com/ocop0909/ahsare 🚀

### Turkish Thread:
1/5 Açık kaynaklı **Ahsare v2.1.0** yayında! 26 modüler Rust kasasından oluşan; 1.58-bit üçlü (ternary) matrisler, düşük dereceli (`lr`) çarpım ve token tasarruflu AI-DSL sunan yeni nesil derleyici & stüdyo ekosistemi. 🧵👇

2/5 Karmaşık PyTorch/Triton çekirdeği yerine tüm katman **3 satırda** (**%92.91 daha az yapay zeka token'ı**: `945` -> `67` token):
```ahsare
@bare @noalloc @tile(64)
fn ffn[B,D,H](x:f16[B,D], w1:t158[D,H], w2:t158[H,D]) -> f16[B,D]:
    rms(x) |> (w1 ⊕ silu) |> w2
```

3/5 Gerçek `--release` CPU ölçümleri (`batch=8, dim=256, hidden=512, rank=32, 100 iter`):
• `BitMat158`: **16.00x daha az RAM** (`65,544` vs `1,048,576` bayt)
• `LowRank (r=32)`: **5.33x daha az RAM** ve **4.69x daha hızlı** (`3,692 µs` vs `17,316 µs`)
• Yalın `-O3` ELF çıktısı: `32,960` bayt

4/5 Ayrıca **Ahsare Studio**: BLAKE3 Merkle-DAG ikili AST (`.ahsr`), `0.046 ms` Cranelift JIT sıcak yama, Wasm 1.0 / LLVM IR çıkışı ve 212 başarılı birim testi (`RUSTFLAGS="-D warnings"`).

5/5 Sıradaki hedef (`ROADMAP.md`): AVX2 `vpshufb` / NEON `vtbl` SIMD çekirdekleri ve WGSL/CUDA GPU arka uçları! İnceleyin ve katkıda bulunun: https://github.com/ocop0909/ahsare 🚀

---

## 5. LinkedIn

### English Announcement:
**Open-Sourcing Ahsare v2.1.0: A 26-Crate Rust Compiler Workspace & Token-Minimal AI-DSL**

We're excited to share **Ahsare v2.1.0**, an open-source systems & AI language workspace written from the ground up in Rust (strictly zero-warning build across 26 crates, 212 passing tests).

**What Ahsare Solves:**
- **92.91% LLM Token Savings:** Express a zero-allocation tiled FFN (`RMSNorm -> BitMat158 -> SiLU -> BitMat158`) in 3 lines (`67` tokens vs `945` in PyTorch + Triton) with compile-time symbolic shape verification.
- **Radically Smaller Matrix Footprints:** 1.58-bit packed ternary weights (`16.00x` RAM reduction vs FP32), 2:4 structured sparsity (`50%` zero-skip), and `LowRankMat` factorization (`5.33x` RAM reduction & `4.69x` faster CPU matmul at `3,692 µs` vs `17,316 µs` for 100 iterations).
- **Bare-Metal & Live Tooling:** `0.046 ms` Cranelift JIT hot-patching, standalone `clang -O3 -march=native` zero-heap-allocation binary emission (`32,960` bytes), and an `eframe` + `wgpu` desktop Studio over canonical BLAKE3 Merkle-DAG binary ASTs.

Explore the repository, read our candid `ROADMAP.md` & `CONTRIBUTING.md`, or pick up a `good first issue` on AVX2/NEON SIMD or WebGPU compute kernels:
https://github.com/ocop0909/ahsare

### Turkish Announcement:
**Ahsare v2.1.0 Açık Kaynak Olarak Yayında: 26 Kasalı Rust Derleyici Ekosistemi ve Token Tasarruflu AI-DSL**

Sıfırdan Rust ile geliştirdiğimiz, 26 modüler kasadan oluşan ve tamamı `RUSTFLAGS="-D warnings"` altında **212 başarılı testle** doğrulanan **Ahsare v2.1.0** açık kaynak olarak GitHub'da!

**Ölçülmüş Gerçek Sonuçlar (`100 iterasyon, batch=8, dim=256, hidden=512, rank=32`):**
- **%92.91 Token Tasarrufu:** 55+ satırlık PyTorch/Triton kodu yerine 3 satırda sıfır heap tahsisli, derleme zamanı şekil kanıtlı FFN çekirdeği (`945` -> `67` token).
- **16.00x Daha Az Bellek (`BitMat158`):** 1.58-bit üçlü paketleme ile FP32'ye kıyasla 16 kat bellek tasarrufu (`65,544` vs `1,048,576` bayt).
- **4.69x Daha Hızlı Düşük Dereceli Çarpım (`LowRankMat`):** `5.33x` daha az RAM ile `17,316 µs` yerine **`3,692 µs`** işlem süresi.
- **Canlı Stüdyo & Donanım Derleyicisi:** `0.046 ms` Cranelift JIT sıcak yama, `32,960` baytlık `-O3 -march=native` yalın makine kodu ve `eframe` + `wgpu` tabanlı **Ahsare Studio**.

Depoyu incelemek, şeffaf `ROADMAP.md` belgemize göz atmak ve AVX2/NEON SIMD veya WebGPU görevlerine katkıda bulunmak için:
https://github.com/ocop0909/ahsare
