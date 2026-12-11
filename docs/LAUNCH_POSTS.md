# Ahsare `0.3.0-alpha` Honest Community Announcements

> **Not:** Bu dosya `0.3.0-alpha` için paylaşım taslaklarıdır. Taslaklarda test sayısı veya genelleştirilmiş hız/doğruluk sayısı yoktur; ölçülmemiş iddia eklemeyin. Her sayı ölçüldüğü makineyi ve şekli belirtmeli ve aktarılamayacağını söylemelidir.

---

## 1. Hacker News (`Show HN`)

**Title:** `Show HN: Ahsare (0.3.0-alpha) – experimental language core + 1.58-bit kernel toolkit in Rust`

**Body:**
Hi HN! **Ahsare** is an experimental, alpha-quality language core and 1.58-bit AI toolkit written in Rust (8 crates, `Apache-2.0`; CI runs tests and clippy with warnings as errors on Linux/macOS/Windows). What exists today:

- **Language core (`ahsare-lang`):** bilingual EN/TR indented syntax with `model` records, JSON, compile-time unit checks (`Meter`, `Second`, `USD`), `secret(...)` and `uses` capability checks (compile-time only, no cryptographic memory protection), a tree-walking interpreter, `fmt`, `trace`, a REPL, and C99 AOT through `clang` for numeric/control-flow programs.
- **3-line tensor kernel DSL (`ahsare-ai-dsl`):** `verify_shapes` proves symbolic shapes only, not numerical correctness; semantic rules are enforced when lowering to the IR, and kernels run on a reference evaluator. C99, WGSL and CUDA generators cover only packed ternary `t158` weights with 1-2 projections; `ahsare kernel-check` prints a per-backend support list.
- **`ahsare gpu-bench`:** runs the shader that `gpu-emit` produces on a real `wgpu` device, checks it against the CPU reference and reports dispatch latency percentiles and GPU timestamp time when the adapter supports it. The CUDA output is source only and has never been compiled with `nvcc` here.
- **`ahsare quantize` / `.ahsq`:** persistent, verified, atomically written files from SafeTensors (2-D float tensors only; everything else preserved). It is naive post-training absmean ternarisation without calibration, so expect large accuracy loss on real models; the demo metrics come from random weights. `ahsare infer --demo` is a tiny randomly initialised Transformer that demonstrates the pipeline, not model quality.
- **`ahsare bench`:** one synthetic single-threaded FFN workload that prints the host CPU; its numbers do not transfer to other shapes or machines. Token comparison: the DSL is shorter than a low-level Triton/packing reference but longer than a concise PyTorch FFN.
- **MCP server:** stdio JSON-RPC, 4 tools, size limits and a directory sandbox.

**Transparent Scope (What does NOT exist):**
- No package registry, database drivers, web UI framework, JIT, IDE, P2P, quantum or TEE support (the long-term design in `docs/VISION.md` is a vision, not a feature list; `docs/SPECIFICATION.md` describes the language as implemented).
- No `tokenizer.json` BPE or GGUF importer (`ahsare infer` works on token IDs).
- No coverage-guided fuzzing or miri; the NEON path is not exercised by local x86 development.

Repo: https://github.com/ocop0909/ahsare

---

## 2. Reddit (`r/ProgrammingLanguages` / `r/rust`)

**Title:** `Ahsare 0.3.0-alpha: experimental language core with compile-time units/capabilities, C99 AOT and a small 1.58-bit kernel toolkit (8 Rust crates)`

**Body:**
**Ahsare `0.3.0-alpha`** (`Apache-2.0`, alpha, 8 crates) is an experiment in combining a small general-purpose language with ternary-weight kernel tooling:
- **Language:** units, `secret` and `uses` as compile-time checks, interpreter plus `clang`-based C99 AOT for numeric programs, formatter, tracer, REPL.
- **Kernels:** a 3-line DSL whose shapes are checked symbolically (not numerics), a reference evaluator, and C99/WGSL/CUDA generators for packed ternary weights only (CUDA is never compiled with `nvcc` in the repo; the WGSL path runs on real `wgpu` devices via `ahsare gpu-bench`).
- **Models:** SafeTensors parsing, sharded `index.json` streaming, a persistent `.ahsq` format and naive post-training ternarisation. Large accuracy loss on real models is expected; no real-checkpoint evaluation exists yet.
- **Testing:** CI runs tests with warnings as errors on three OSes, clippy, and `cargo audit`; there are deterministic fuzz-style tests, no coverage-guided fuzzing.

Feedback on the limits listed in the README is especially welcome.

Repo: https://github.com/ocop0909/ahsare
