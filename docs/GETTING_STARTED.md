# Getting Started with Ahsare (`0.3.0-alpha`) in 60 Seconds

> **Türkçe Özet:** Ahsare (`0.3.0-alpha`), SHA-256 bütünlük doğrulamalı hazır kurulumla (Rust gerekmeden) veya kaynak koddan çalıştırılabilir.

---

## Option 1: Prebuilt CLI Binary with SHA-256 Verification (No Rust Required)

Download the latest release binary + `.sha256` checksum from [**GitHub Releases**](https://github.com/ocop0909/ahsare/releases/latest):

### Linux / macOS (`bash`)
```bash
# Downloads release binary + .sha256 into a temp directory and verifies checksum before installing
curl -fsSL https://raw.githubusercontent.com/ocop0909/ahsare/main/scripts/install.sh | bash
ahsare version
```
*(Optional pinned version: `AHSARE_VERSION=core-v0.3.0-alpha curl -fsSL ... | bash`)*

### Windows (`x86_64`) — PowerShell
```powershell
# Verify SHA-256 after downloading ahsare-windows-x86_64.exe & .sha256 from Releases:
Get-FileHash .\ahsare-windows-x86_64.exe -Algorithm SHA256
.\ahsare-windows-x86_64.exe version
.\ahsare-windows-x86_64.exe bench
```

---

## Option 2: Run from Source (`cargo` + `clang`)

```bash
git clone https://github.com/ocop0909/ahsare.git
cd ahsare

# 1. Run all 120 tests across 8 crates
RUSTFLAGS="-D warnings" cargo test --workspace -- --quiet

# 2. General-purpose language: run, compile native (-O3 -g), trace, format, REPL
cargo run --release -p ahsare-cli -- run examples/word_freq.ahs
cargo run --release -p ahsare-cli -- run examples/finance_units.ahs
cargo run --release -p ahsare-cli -- build examples/fib_native.ahs -o ./fib_native && ./fib_native
cargo run --release -p ahsare-cli -- trace examples/fib_native.ahs
cargo run --release -p ahsare-cli -- repl

# 3. Inspect host hardware + run end-to-end multi-layer Transformer inference (FP32 vs .ahsq)
cargo run --release -p ahsare-cli -- sysinfo
cargo run --release -p ahsare-cli -- infer --demo

# 4. Quantize single or sharded SafeTensors -> persistent .ahsq model & inspect it
cargo run --release -p ahsare-cli -- quantize --demo -o demo.ahsq
cargo run --release -p ahsare-cli -- inspect demo.ahsq

# 5. Tensor kernels, two-pass WebGPU benchmark & CPU T-MAC suite
cargo run --release -p ahsare-cli -- kernel-check examples/ffn_t158.ahs
cargo run --release -p ahsare-cli -- gpu-emit examples/ffn_t158.ahs --target wgsl
cargo run --release -p ahsare-cli -- gpu-bench
cargo run --release -p ahsare-cli -- bench
```
