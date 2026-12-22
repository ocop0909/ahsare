# Contributing to Ahsare (`0.4.0-alpha.10`)

> **Türkçe Özet:** Ahsare (`0.4.0-alpha.10`), 9 Rust kasasından oluşan Apache-2.0 lisanslı deneysel bir dil çekirdeğidir. Katkı öncesi CI ile aynı komutlar yerelde de geçmelidir: `RUSTFLAGS="-D warnings" cargo test --workspace --all-targets` ve `cargo clippy --workspace --all-targets -- -D warnings`. Dokümantasyonda ölçülmemiş iddia, genelleştirilmiş benchmark sayısı veya var olmayan özellik yazılmaz.

## Prerequisites
- **Rust** (stable toolchain via `rustup`)
- **`clang`** (needed for native AOT builds `ahsare build`, the bare-metal C99 benchmark row and some tests)
- Optional: **Python 3** with `torch` and `tiktoken` if running `scripts/bench_pytorch.py`

## Clean 9-Crate Workspace
- `crates/ahsare-ast` — Canonical AST/IR, capabilities, dimensional analysis vectors
- `crates/ahsare-lang` — Lexer, parser (with the Python spellings), checker, interpreter with in-process machine code (Cranelift), contract lines and `prove`, C99 `-O3 -g` AOT, tracer, formatter
- `crates/ahsare-matrix` — Dense FP32, `BitMat158` (`AVX2 vpshufb` / `NEON`), 2:4 sparse, low-rank, fused FFN
- `crates/ahsare-ai-dsl` — 3-line tensor kernel DSL, symbolic shape check, lowering to IR, reference evaluator, C99 codegen
- `crates/ahsare-gpu` — `wgpu` WGSL execution and benchmark runner + CUDA `.cu` source emitter
- `crates/ahsare-safetensors` — SafeTensors reader, `.ahsq` format, quantizer, small Transformer inference demo
- `crates/ahsare-mcp` — JSON-RPC 2.0 `stdio` MCP server
- `crates/ahsare-cli` — Unified `ahsare` binary, REPL, tool scripts and the MCP gateway, and benchmark suite
- `crates/ahsare-web` — The interpreter and checker as a WebAssembly module for the browser (`scripts/build_web.sh`, tested with `node web/test.mjs`)

## Verification Commands
These mirror what CI runs (`.github/workflows/ci.yml`):
```bash
# 1. Tests across the workspace, warnings are errors (also run on macOS and Windows in CI)
RUSTFLAGS="-D warnings" cargo test --workspace --all-targets

# 2. Clippy, warnings are errors
cargo clippy --workspace --all-targets -- -D warnings

# 3. Dependency audit (needs `cargo install cargo-audit`)
cargo audit

# 4. CLI smoke runs: general-purpose examples and native AOT compilation
cargo run --release -p ahsare-cli -- run examples/word_freq.ahs
cargo run --release -p ahsare-cli -- run examples/finance_units.ahs
cargo run --release -p ahsare-cli -- build examples/fib_native.ahs -o ./fib_test && ./fib_test

# 5. Kernel, quantization and benchmark commands (small shapes keep them fast)
cargo run --release -p ahsare-cli -- kernel-check examples/mlp_sparse.ahs
cargo run --release -p ahsare-cli -- quantize --demo -o demo.ahsq
cargo run --release -p ahsare-cli -- bench --batch 2 --dim 64 --hidden 96 --rank 8 --iters 5
cargo run --release -p ahsare-cli -- gpu-bench   # needs a wgpu-capable adapter
```
The current test status is shown by the CI badge in the README; do not hard-code test counts in documentation.

### What the tests do not cover
There are deterministic fuzz-style tests but no coverage-guided fuzzing and no `miri` runs. The NEON path is not exercised by local x86 development, and the generated CUDA is never compiled with `nvcc` or executed. If you touch those areas, say honestly in the PR what you could and could not run.

## Engineering Rules
1. **No hand-rolled JSON, crypto, or HTTP parsers:** Use audited ecosystem crates (`serde_json`, etc.).
2. **Zero warnings (`-D warnings`):** Every PR must compile and pass clippy cleanly across Linux, macOS, and Windows.
3. **Apples-to-apples benchmarks only:** Use identical matrix dimensions, warmup counts, and timed iterations. Any number quoted in docs must name the machine and shape it came from and say that it does not transfer, or be removed. Report both token comparisons (low-level and high-level reference), not just the favourable one.
4. **Honest scope:** Document both what works and what is not yet supported. A shape check is not a proof of correctness; a vision is not a feature.
