# Contributing to Ahsare

> **Türkçe Özet:** Ahsare çalışma alanına katkıda bulunmaktan memnuniyet duyarız! Bu rehber; kararlı Rust araç zinciri ön koşullarını, 26 kasalı çalışma alanı mimarisini, sıfır uyarı (`-D warnings`) politikasını, kıyaslama (benchmark) adalet kurallarını ve Çekme İsteği (PR) iş akışını açıklamaktadır. Katkı yapmadan önce lütfen bu belgelere göz atın.

---

## 1. Prerequisites (Ön Koşullar)
- **Rust Stable Toolchain:** `rustc` and `cargo` (latest stable). Ensure cargo is in your `PATH`.
- **System Dependencies:** `clang` and LLVM development libraries.
- **GUI Libraries (for `ahsare-studio`):** Linux X11/Wayland and Vulkan development packages (`libx11-dev`, `libxcb-shape0-dev`, `libxcb-xfixes0-dev`, `libxkbcommon-dev`, `vulkan-tools`, `libvulkan-dev`).

---

## 2. 26-Crate Workspace Architecture (Çalışma Alanı Mimarisi)
Ahsare is structured as a modular 26-crate workspace under `crates/`:
1. `ahsare-ast` — Canonical De Bruijn BLAKE3 Merkle-DAG binary AST structures.
2. `ahsare-store` — MVCC persistence and local storage engine.
3. `ahsare-types` — Bidirectional Hindley-Milner type system & effect inference.
4. `ahsare-jit` — Cranelift JIT hot-patching runtime engine (`<0.1 ms`).
5. `ahsare-projection` — Clean Code Projection UI and view models.
6. `ahsare-runtime` — Core execution primitives, memory arenas, and schedulers.
7. `ahsare-contracts` — Dependent type refinement contracts and assertions.
8. `ahsare-codegen` — Code generation pipelines (C99, LLVM, WebAssembly).
9. `ahsare-mlir` — MLIR lowering passes and tensor operation lowering.
10. `ahsare-polyglot` — FFI bindings and multi-language interop.
11. `ahsare-cegis` — Counterexample-Guided Inductive Synthesis engine.
12. `ahsare-mesh` — P2P synchronization and secure QUIC/WebRTC mesh.
13. `ahsare-lang` — High-level language syntax and core parser.
14. `ahsare-net` — Secure networking primitives and transport layers.
15. `ahsare-packager` — Binary bundler for Wasm 1.0, LLVM IR, and native targets.
16. `ahsare-compiler` — Main orchestration compiler driver.
17. `ahsare-smt` — Pure-Rust SMT solver for symbolic shape proofs.
18. `ahsare-llvm` — LLVM IR generator and optimization passes.
19. `ahsare-p2p` — Peer discovery and distributed consensus primitives.
20. `ahsare-workspace` — Project workspace manager and configuration loader.
21. `ahsare-pbe` — Password-based encryption and key derivation.
22. `ahsare-matrix` — High-performance matrix kernels (BitMat158, SparseZeroSkipMat, LowRankMat).
23. `ahsare-ai-dsl` — Token-minimal AI-DSL parser, symbolic shape prover, and bare-metal C99 compiler.
24. `ahsare-bench` — Apples-to-apples performance benchmarking suite.
25. `ahsare-cli` — Command-line interface driver (`ahsare`).
26. `ahsare-studio` — `eframe` + `wgpu` interactive studio GUI.

---

## 3. Exact Development Commands (Temel Komutlar)

Run all tests with strict zero-warnings policy:
```bash
export PATH="$HOME/.cargo/bin:$PATH"
RUSTFLAGS="-D warnings" cargo test --workspace -- --quiet
```

Run benchmarks (`ahsare-bench`):
```bash
cargo run --release -p ahsare-cli -- bench
```

Run Studio headless check:
```bash
cargo run --release -p ahsare-studio -- --headless-check
```

---

## 4. Zero-Warnings Policy (Sıfır Uyarı Politikası)
- CI and local verification enforce `RUSTFLAGS="-D warnings"`. Any compiler warning or Clippy lint failure will reject the PR. Ensure your code is clean and idiomatic.

---

## 5. Benchmark Fairness Policy (Adil Kıyaslama Politikası)
- **Apples-to-Apples:** All benchmarks comparing Ahsare against PyTorch/Triton must use identical batch sizes, hidden dimensions, tile sizes, and iteration counts.
- **Deterministic Initialization:** Use realistic deterministic tensor initializers (e.g. seeded pseudo-random ternary values in $\{-1, 0, 1\}$).
- **No Cherry-Picking:** Report median latencies and memory footprints across warm runs without discarding outliers unless hardware anomalies are explicitly documented.

---

## 6. Pull Request Checklist & Bilingual Conventions (PR Kontrol Listesi)
- [ ] Code passes `RUSTFLAGS="-D warnings" cargo test --workspace -- --quiet` 100%.
- [ ] Comprehensive unit tests added for new features or bug fixes.
- [ ] Public types and functions include concise docstrings.
- [ ] Bilingual doc conventions respected (English technical documentation with Turkish summary where applicable).
