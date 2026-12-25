# Getting Started with Ahsare (`0.4.0-alpha.14`) in 60 Seconds

> **Türkçe Özet:** Ahsare (`0.4.0-alpha.14`) alfa bir sürümdür. Hazır ikililer yalnızca Linux x86_64 ve macOS arm64 için yayımlanır (Windows `.exe` elle indirilir); diğer platformlarda kaynaktan derleyin. Kurulum betiği SHA-256'yı doğrular; betiği önce indirip okumak, doğrudan `curl | bash` yapmaktan daha güvenlidir. Aşağıdaki komutlar tek bir makinede, tek bir şekil için ölçüm yapar; sayılar genelleştirilemez.

---

## Option 1: Prebuilt CLI Binary (No Rust Required)

Prebuilt binaries are published for **linux-x86_64 and macos-arm64** (with an installer) and **Windows x86_64** (an `.exe` to download by hand) on [**GitHub Releases**](https://github.com/ocop0909/ahsare/releases/latest). On any other platform use Option 2.

The Linux binary needs glibc 2.17 or newer. Before a release is published, the release workflow starts the file inside CentOS 7, AlmaLinux 8, Debian 11, Ubuntu 22.04 and Ubuntu 24.04. Distributions without glibc, such as Alpine, build from source. The Linux files of earlier releases needed glibc 2.43 and do not start on most systems.

### Linux / macOS (`bash`) - download, inspect, run
```bash
curl -fsSLo install.sh https://raw.githubusercontent.com/ocop0909/ahsare/main/scripts/install.sh
less install.sh
bash install.sh
ahsare version
```
The installer verifies the SHA-256 checksum, smoke-tests the new binary, installs atomically into `~/.local/bin` (override with `AHSARE_INSTALL_DIR`) and keeps the previous binary as `ahsare.previous`. Pin a release with `AHSARE_VERSION=core-v0.4.0-alpha.14 bash install.sh`.

If you trust the source you can skip the inspection step (this runs a remote script unread):
```bash
curl -fsSL https://raw.githubusercontent.com/ocop0909/ahsare/main/scripts/install.sh | bash
```

Releases carry GitHub build-provenance attestations; after downloading an artifact you can check it with `gh attestation verify <file> --repo ocop0909/ahsare`.

### Windows (`x86_64`) - manual download, PowerShell
```powershell
# Download ahsare-windows-x86_64.exe and its .sha256 from Releases, then compare:
Get-FileHash .\ahsare-windows-x86_64.exe -Algorithm SHA256
.\ahsare-windows-x86_64.exe version
```

---

## Option 2: Build from Source (`cargo` + `clang`)

```bash
git clone https://github.com/ocop0909/ahsare.git
cd ahsare

# Or install just the CLI:
#   cargo install --git https://github.com/ocop0909/ahsare ahsare-cli

# 1. Run the workspace tests the way CI does (status: see the CI badge)
RUSTFLAGS="-D warnings" cargo test --workspace --all-targets

# 2. General-purpose language: run, JIT, compile native (-O3 -g), trace, format, REPL
#    Packages: ahsare pkg init / add <name> --path <dir> / lock; import "@name"
cargo run --release -p ahsare-cli -- run examples/word_freq.ahs
cargo run --release -p ahsare-cli -- run examples/finance_units.ahs
cargo run --release -p ahsare-cli -- build examples/fib_native.ahs -o ./fib_native && ./fib_native
cargo run --release -p ahsare-cli -- run --jit examples/fib_native.ahs   # Cranelift JIT, no clang
cargo run --release -p ahsare-cli -- trace examples/fib_native.ahs
cargo run --release -p ahsare-cli -- repl
cargo run --release -p ahsare-cli -- guide                               # the whole language on one page
cargo run --release -p ahsare-cli -- prove examples/contracts.ahs        # contract lines proved for every input

# 3. Inspect the host and run the tiny randomly initialised Transformer demo
#    (demonstrates the pipeline, not model quality)
cargo run --release -p ahsare-cli -- sysinfo
cargo run --release -p ahsare-cli -- infer --demo
#    For a real .ahsq transformer: infer model.ahsq --kv int8 prints file/weight/KV bytes and peak RSS
#    (the file is memory-mapped; add --no-mmap to read it into memory instead)
#    Smaller files: quantize <model.safetensors> -o model.ahsq --preserve-sensitive --int8-embeddings
#    Hugging Face Llama/Mistral dir: quantize <hf_dir> -o model.ahsq --bits 4 (or 8; the
#    1.58-bit default only suits BitNet-trained weights), then
#    infer model.ahsq --tokenizer <hf_dir>/tokenizer.json --prompt "Merhaba"

# 4. Quantize SafeTensors -> persistent .ahsq and inspect it.
#    Accepts a file, a directory, a model.safetensors.index.json or --demo.
#    Naive post-training absmean ternarisation: accuracy loss on real models is large;
#    the demo metrics come from random weights.
cargo run --release -p ahsare-cli -- quantize --demo -o demo.ahsq
cargo run --release -p ahsare-cli -- inspect demo.ahsq
#    Optional: --group-size N, --preserve-sensitive

# 5. Tensor kernels. kernel-check prints which backends support the kernel.
cargo run --release -p ahsare-cli -- kernel-check examples/ffn_t158.ahs
cargo run --release -p ahsare-cli -- kernel-check examples/mlp_sparse.ahs   # sp24: C99/WGSL/CUDA unsupported
cargo run --release -p ahsare-cli -- gpu-emit examples/ffn_t158.ahs --target wgsl
cargo run --release -p ahsare-cli -- gpu-emit examples/ffn_t158.ahs --target cuda -o ffn.cu   # source only, not nvcc-validated

# 6. Benchmarks (use --release; debug builds print a warning)
cargo run --release -p ahsare-cli -- gpu-bench --batch 8 --dim 256 --hidden 512
cargo run --release -p ahsare-cli -- bench --batch 8 --dim 256 --hidden 512 --rank 32 --iters 100
```

### Reading the benchmark output
- `bench` is **one synthetic, single-threaded FFN workload**. It prints your host CPU; timings and ratios do not transfer to other shapes, models or machines. Error columns compare against FP32 on **random** weights and say nothing about real model quality. The bare-metal C99 row runs the harness's own synthetic weights in a separate process (timing only, accuracy `n/a`; its real output is verified against the IR reference evaluator).
- `gpu-bench` runs the exact shader that `gpu-emit` produces on a real `wgpu` device and checks it against the CPU reference. It reports host dispatch latency percentiles (20 warmup + 50 timed), on-device time from GPU timestamp queries when your adapter supports them, and upload / shader-compile / readback costs separately. It needs a working GPU adapter.
- Storage: ternary weights are stored at 2 bits per weight; "1.58-bit" is the information content. The `16x` reduction is versus FP32 weights only, not whole-model or peak-process memory.
- Token counts: the DSL is shorter than a low-level Triton/packing reference but longer than concise high-level PyTorch; the tool prints both.

### MCP server
`ahsare mcp` starts a stdio JSON-RPC MCP server with 7 tools including `ahsare_context` (function summaries, impact and previews), `ahsare_capabilities`, `ahsare_check_program` (the same static report as `check --json`; no tool runs a program) and four AI-DSL/quantization tools. It only reads `.ahs` and `.safetensors` files below `AHSARE_MCP_ROOT` (default: the current directory); see [SECURITY.md](../SECURITY.md) for its limits. For agents, start with [AGENT_GUIDE.md](AGENT_GUIDE.md).
