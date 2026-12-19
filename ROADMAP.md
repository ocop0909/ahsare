# Ahsare Roadmap (`0.4.0-alpha.9` → `1.0`)

> **Türkçe Özet:** `0.4.0-alpha.9` bir alfa sürümdür. Bu belge yalnızca kodda gerçekten var olanları "tamamlanan" olarak listeler; JIT yalnız tamsayı/mantıksal programları kapsar; stüdyo, P2P, kuantum, TEE, veritabanı ve CRDT yoktur ([docs/VISION.md](docs/VISION.md) uzun vadeli bir vizyondur; bugünkü dil [docs/SPECIFICATION.md](docs/SPECIFICATION.md) içindedir). Test sayısı yazılmaz: durum için `cargo test --workspace` ve CI rozetine bakın. Açık işler: nvcc/gerçek GPU'da CUDA doğrulaması, NEON için CI kapsamı, miri ve kapsama güdümlü fuzzing, kalibrasyonlu nicemleme ve gerçek model doğruluk değerlendirmesi, daha fazla sürüm hedefi.

---

## 1. Implemented (8 crates; test status: see the CI badge or run `cargo test --workspace`)
- **Language core (`ahsare-lang`, `ahsare-ast`):** bilingual indented syntax, `model` records, `List`/`Map`, JSON, REPL, formatter, tracer, compile-time unit / `secret` / `uses` checks, tree-walking interpreter, and C99 AOT through `clang` for numeric / control-flow programs.
- **Contract lines (`ahsare-lang`, first released in 0.4.0-alpha.9):** `requires` / `ensures` / `example` lines at the head of a function, checked on every call by the interpreter and the dynamic C runtime with the same messages; a call with literal arguments that breaks a `requires` line is a check error; `ahsare test` evaluates the examples and searches for a counterexample with seeded made-up input ([docs/DESIGN_V10.md](docs/DESIGN_V10.md)). Not a proof system; records are not made up as test input.
- **Proofs (`ahsare-lang`, first released in 0.4.0-alpha.9):** `ahsare prove` settles `requires` / `ensures` lines and loop lines (`invariant`, `decreases`) for every input with a decision procedure of its own (no solver to install), or prints the call that breaks a line; `ahsare run` and `ahsare build` leave out the checks of proved lines, and the JIT and the typed C path take programs whose lines are all proved ([docs/DESIGN_V15.md](docs/DESIGN_V15.md)). `ahsare prove --faults` plants small faults in proved functions and prints, for each one no line notices, a call that tells the changed body from the original; more loop facts are found without a line; `--fix` writes the `example` lines that notice such faults into the file; `ahsare skill` prints or installs a skill folder for models ([docs/DESIGN_V20.md](docs/DESIGN_V20.md)). Lines about every element of a list (`all([.. for x in xs])`, `any([..])`, `xs == xs.sorted`) are proved as such: a binary search that misses nothing, loops that build or keep a sorted list ([docs/DESIGN_V23.md](docs/DESIGN_V23.md)).
- **Repair lines on errors (`ahsare-lang`, first released in 0.4.0-alpha.9):** an uncaught error prints `= here:` (the values of the failing line), `= called from line N:` (the calls and their values) and `= fix:` (computed from both); four new `check` warnings (`missing_return`, `value_not_returned`, `local_hides_script_name`, `call_result_printed`); `ahsare run --caught` reports runtime errors a `try` took. Interpreter only; messages and program output unchanged ([docs/DESIGN_V11.md](docs/DESIGN_V11.md)).
- **`ahsare run` answers from the built program (`ahsare-cli`, first released in 0.4.0-alpha.9):** a program that runs for a while is built in the background and kept, the next run of the same text is the built program, the output is the same and an error is always the interpreter's report; `--interp`, `--native`, `ahsare cache` ([docs/DESIGN_V14.md](docs/DESIGN_V14.md)).
- **Specialising native build (`ahsare-lang`, first released in 0.4.0-alpha.9):** `ahsare build` keeps values that are always `Int`, `Float` or `Bool` as plain C numbers (worked out for the whole program), reads list elements and record fields in place, finds map keys by hash, and compiles `file_read` / `file_write`; built programs are 3.6 to 83 times ahead of CPython on the eleven loop programs and print what the interpreter prints ([docs/DESIGN_V12.md](docs/DESIGN_V12.md)). Needs `clang`; not in the browser; `secret`, `view`/`route`, `table_*` and `tensor_t158_bench` are not compiled.
- **AI-DSL (`ahsare-ai-dsl`):** 3-line kernel DSL; `verify_shapes` checks symbolic shapes and signature validity (not numerics); semantic rules are enforced when lowering to the IR; reference evaluator; C99 generator. `ahsare kernel-check` prints a per-backend support list.
- **Backends (`ahsare-ai-dsl`, `ahsare-gpu`):** C99, WGSL and CUDA generators support only packed ternary `t158` weights and 1-2 projections; other weight kinds are reported as unsupported. `ahsare gpu-bench` runs the emitted WGSL on a real `wgpu` device, checks it against the CPU reference and reports dispatch latency percentiles, GPU timestamp-query time (when available) and one-off upload / compile / readback costs.
- **CPU kernels (`ahsare-matrix`):** dense FP32, packed ternary `BitMat158` (AVX2 path; a NEON path exists but is not exercised by local x86 development), 2:4 sparse, low-rank, fused FFN. `ahsare bench` is a single synthetic single-threaded workload whose numbers do not transfer to other shapes or hosts.
- **SafeTensors / `.ahsq` (`ahsare-safetensors`):** layout-validating SafeTensors parser (all 13 dtypes parsed, NaN/Inf weights rejected), sharded `index.json` streaming, post-training absmean ternarisation of 2-D float tensors into a verified, atomically written `.ahsq` file (other tensors preserved verbatim), and a tiny randomly initialised Transformer for `ahsare infer --demo`.
- **MCP server (`ahsare-mcp`):** 6 tools over stdio, including `ahsare_capabilities` and `ahsare_check_program` (the CLI's check report and ids), with request, source, tensor and file size limits, a 10 s benchmark budget and a path sandbox (`AHSARE_MCP_ROOT`). A sandboxed program runner is not built yet.
- **Supply chain:** SHA-256 verified installer for linux-x86_64 and macos-arm64 with atomic install and rollback copy, GitHub build-provenance attestations on releases, `cargo audit` in CI. The Linux binary is linked against glibc 2.17 and started inside five distributions (CentOS 7 to Ubuntu 24.04) before a release is published.
- **Testing:** CI runs tests on Linux/macOS/Windows with warnings as errors, clippy with warnings as errors and CLI smoke runs; deterministic fuzz-style tests cover the parsers and decoders.

---

## 2. Current Limitations (Transparent Scope)
- **No package registry, DB drivers or web framework:** packages are local path dependencies (`ahsare.toml`, `ahsare.lock`).
- **Partial AOT coverage:** `ahsare build` compiles everything except `secret` values, `view`/`route` declarations and the `table_*` / `tensor_t158_bench` built-ins; those programs run on the interpreter. It needs `clang` on the machine.
- **CUDA is unvalidated:** the emitter produces source that is only syntax-checked with clang's CUDA front end; it has never been compiled with `nvcc` or run on a GPU here.
- **Backend coverage:** C99/WGSL/CUDA implement only `t158` weights with 1-2 projections.
- **Naive quantization:** no calibration or fine-tuning; accuracy loss on real models is large and has not been evaluated on real checkpoints.
- **1.58-bit post-training quantization fails on real models:**
  - On TinyLlama-1.1B, 16-bit import matches an independent reference exactly (perplexity 3.43).
  - Ternary post-training quantization raises perplexity above 50,000, so usable 1.58-bit needs quantization-aware-trained weights.
  - Done: `quantize --bits 8|4` (group-wise integers, AVX2 kernels). On TinyLlama, 8-bit keeps perplexity at 3.43; 4-bit gives 3.52 with a third of the memory (668 MiB peak with int8 embeddings, vs 2.07 GiB).
  - Generation does not stop at EOS.
  - There are no chat templates, no RoPE scaling and no GGUF import.
- **JIT covers integers and booleans only:** `ahsare run --jit` (Cranelift) runs integer/bool programs and falls back to the interpreter for everything else; it is tested on Linux x86_64 only.
- **Not implemented, vision only:** studio/IDE, P2P/mesh, quantum, TEE, autodiff, database, CRDT (see [docs/VISION.md](docs/VISION.md)).

---

## 3. Open Items
- **CUDA validation:** compile the generated `.cu` with `nvcc` and run it on a real GPU, comparing against the reference evaluator.
- **NEON coverage:** run the NEON `BitMat158` path in CI on an ARM runner.
- **Stronger fuzzing:** `miri` runs and coverage-guided fuzzing (`cargo-fuzz`) beyond the current deterministic fuzz-style tests.
- **Calibration-based quantization** with **accuracy evaluation on real models** against reference runs.
- **More release targets:** prebuilt binaries beyond linux-x86_64 and macos-arm64 (for example linux-arm64 and a Windows installer path).
- **Backend breadth:** `f32`, `sp24` and low-rank weights, and more than 2 projections, in the C99/WGSL/CUDA generators.
- **Token target:** reached. The syntax in [docs/DESIGN_V2.md](docs/DESIGN_V2.md) measures 0.69x Python's tokens on the 28 tasks, and Ahsare is shorter in all of them. On eight further tasks that need the additions in [docs/DESIGN_V4.md](docs/DESIGN_V4.md) (early loop exit, list editing, powers, rounding), Ahsare went from 1.29x to 0.89x Python's tokens. Next, measure on larger programs written by LLMs, not only on small tasks.

## 4. Next Milestones (`0.4.0-alpha.9` → `1.0`, tentative)
- **`0.4.0` (in progress; current alpha `0.4.0-alpha.9`):**
  - Load BitNet-trained ternary checkpoints, where 1.58-bit keeps quality. 4/8-bit group weights are already done; see the README.
  - Multi-threaded inference.
  - Measure peak RSS at 7B.
  - EOS stopping, chat templates, RoPE scaling and `GGUF` import.
  - Already done: Llama/Mistral import and `tokenizer.json` (BPE) are verified on TinyLlama-1.1B.
- **`0.5.0-alpha`:** JIT coverage for floats, strings and lists. Continuous fuzz targets in CI. Grouped-query attention (GQA) is already done: the `.ahsq` runner caches only the key/value heads.
- **`0.6.0-beta`:** standard library (`File`, `Path`, `Net`) and DWARF / LSP tooling.
