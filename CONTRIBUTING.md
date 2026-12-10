# Contributing to Ahsare (`0.2.0-alpha`)

> **Türkçe Özet:** Ahsare (`0.2.0-alpha`), 8 sade Rust kasasından oluşan Apache-2.0 lisanslı bir programlama dili çekirdeğidir. Katkı öncesi `RUSTFLAGS="-D warnings" cargo test --workspace` komutunun 0 uyarıyla geçmesi ve sahte/şişirilmiş kod eklenmemesi temel kuraldır.

## Prerequisites
- **Rust** (stable toolchain via `rustup`)
- **`clang`** (C99 compiler required for native AOT builds `ahsare build` and bare-metal tensor benchmarks)
- Optional: **Python 3** with `torch` and `tiktoken` if running `scripts/bench_pytorch.py`

## Clean 8-Crate Workspace
- `crates/ahsare-ast` — Canonical AST/IR, capabilities, dimensional analysis vectors
- `crates/ahsare-lang` — Lexer, parser, checker, interpreter (`serde_json`), C99 `-O3 -g` AOT, tracer, formatter
- `crates/ahsare-matrix` — Dense FP32, `BitMat158` (`AVX2 vpshufb` / `NEON`), 2:4 CSR sparse, low-rank, fused FFN
- `crates/ahsare-ai-dsl` — 3-line tensor kernel DSL, symbolic shape prover, C99 codegen
- `crates/ahsare-gpu` — WebGPU `wgpu` compute execution + CUDA `.cu` emitter
- `crates/ahsare-safetensors` — Hugging Face `.safetensors` reader/quantizer (`serde_json`)
- `crates/ahsare-mcp` — JSON-RPC 2.0 `stdio` MCP server (`serde_json`)
- `crates/ahsare-cli` — Unified `ahsare` binary, REPL, and benchmark suite

## Verification Commands
```bash
# 1. All tests across all 8 crates must pass with zero warnings
RUSTFLAGS="-D warnings" cargo test --workspace -- --quiet

# 2. Verify general-purpose examples and native AOT compilation
cargo run --release -p ahsare-cli -- run examples/word_freq.ahs
cargo run --release -p ahsare-cli -- run examples/finance_units.ahs
cargo run --release -p ahsare-cli -- build examples/fib_native.ahs -o ./fib_test && ./fib_test

# 3. Verify CPU T-MAC, GPU WGSL, and SafeTensors benchmarks
cargo run --release -p ahsare-cli -- bench
cargo run --release -p ahsare-cli -- gpu-bench
cargo run --release -p ahsare-cli -- quantize --demo
```

## Engineering Rules
1. **No hand-rolled JSON, crypto, or HTTP parsers:** Use audited ecosystem crates (`serde_json`, etc.).
2. **Zero warnings (`-D warnings`):** Every PR must compile cleanly across Linux, macOS, and Windows.
3. **Apples-to-apples benchmarks only:** Use identical matrix dimensions, warmup counts, and timed iterations.
4. **Honest scope:** Document both what works and what is not yet supported cleanly.
