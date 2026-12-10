# Ahsare `0.2.0-alpha` Honest Community Announcements

> **Not:** Eski `v2.x`/`v3.0` abartılı söylemler yerine artık dürüst **`0.2.0-alpha` (8 kasa, 20.7K satır, genel amaçlı dil + gömülü 1.58-bit/WebGPU motoru)** gerçekleriyle güncellenmiş şeffaf taslaklar:

---

## 1. Hacker News (`Show HN`)

**Title:** `Show HN: Ahsare (0.2.0-alpha) – General-purpose lang with units, C99 AOT & 1.58-bit SIMD/WebGPU`

**Body:**
Hi HN! We took harsh, well-deserved feedback on an earlier bloated prototype seriously: we pruned 21 speculative crates down to **8 auditable Rust crates (`20,727` LOC)**, removed all hand-rolled JSON parsers in favor of `serde_json`, fixed our Apache-2.0 metadata, and reset versioning honestly to **`0.2.0-alpha`**.

**What Ahsare is today:**
- **A general-purpose language (`ahsare-lang`):** Readable indented syntax with functions, `model` records, `List`/`Map`, `serde_json` JSON, compile-time physical & financial units (`Meter`, `Second`, `USD`), `secret(...)` leak prevention, source-mapped diagnostics, an interactive REPL, call-stack/µs execution tracer (`ahsare trace`), and a C99 `-O3 -g` AOT compiler (`ahsare build`).
- **First-class quantized tensor & GPU compute (`ahsare-matrix`, `ahsare-ai-dsl`, `ahsare-gpu`, `ahsare-safetensors`):**
  - `BitMat158` (`AVX2 vpshufb` / `ARM NEON`) hits **`6,049 µs`** (`3.08x` vs dense FP32 `18,620 µs`) at **`16.00x` lower memory** (`65,544 B` vs `1,048,576 B`), and Bare-Metal C99 FFN hits **`5,692 µs`** (`3.27x`).
  - Real `wgpu` WebGPU WGSL execution on an RTX 3050 Ti Laptop GPU (Vulkan): **`212 µs`**, **`cos_sim = 1.000000`** vs CPU.
  - Pure-Rust `.safetensors` (`F32`/`BF16`/`F16`) quantizer (`16.00x` compression) and `ahsare mcp` JSON-RPC 2.0 server.

**What does NOT exist yet (no hype):**
- No package registry, PostgreSQL/DB drivers, or web UI framework.
- AOT C99 currently targets numeric/loop/control-flow/print functions; `Map`/`List`/JSON scripts run on the interpreter.
- CUDA `.cu` kernels are emitted as standalone source for `nvcc`, not run via an embedded driver binding.

84 unit tests pass across all 8 crates with `RUSTFLAGS="-D warnings"`. Feedback and sharp criticism are very welcome: https://github.com/ocop0909/ahsare

---

## 2. Reddit (`r/ProgrammingLanguages` / `r/rust`)

**Title:** `Ahsare 0.2.0-alpha: Rebooted from 29 bloated crates to an 8-crate general-purpose lang with compile-time units, C99 -g AOT & 1.58-bit AVX2/WebGPU`

**Body:**
Earlier this week we posted an overly ambitious multi-crate prototype and got candid feedback that it felt bloated (`v3.0`, 29 crates, custom JSON parsers, sparse real-world examples). We listened, tore out 21 speculative crates, switched completely to `serde_json`, added real general-purpose programs, and re-launched cleanly as **`0.2.0-alpha`** (`8 crates`, `20.7K` LOC, `84` passing tests under `RUSTFLAGS="-D warnings"`).

Highlights in `0.2.0-alpha`:
- **General-Purpose Language & Tooling (`ahsare-lang`, `ahsare-cli`):** `word_freq.ahs`, `finance_units.ahs` (compile-time `Meter`/`Second`/`USD` + `secret` flow isolation), `fib_native.ahs` compiling via `clang -std=c99 -O3 -g` with `#line` directives, `ahsare trace`, `ahsare fmt`, `ahsare repl`, and rustc-style error diagnostics.
- **First-Class Tensor Acceleration:** `AVX2 vpshufb` `BitMat158` (`3.08x` faster than dense FP32 at `16.00x` less RAM), real `wgpu` Vulkan WGSL execution (`212 µs`, `cos=1.000`), `.safetensors` quantization, and MCP `stdio` server.

Repo: https://github.com/ocop0909/ahsare

---

## 3. Reddit (`r/LocalLLaMA`) & X / LinkedIn

- **Dev.to / X / LinkedIn Summary:**
  Ahsare `0.2.0-alpha` combines a unit-safe, capability-safe general-purpose programming language (with native `-O3 -g` C99 AOT, `trace`, `fmt`, and REPL) with first-class 1.58-bit `AVX2 vpshufb` SIMD (`3.08x–3.27x` faster than FP32 at `16.00x` less RAM), real Vulkan `wgpu` WGSL execution (`212 µs`), pure-Rust `.safetensors` quantization, and an MCP server — pruned to 8 clean Rust crates under Apache-2.0: https://github.com/ocop0909/ahsare
