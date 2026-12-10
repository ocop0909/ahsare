# Getting Started with Ahsare (`0.2.0-alpha`) in 60 Seconds

> **Türkçe Özet:** Ahsare (`0.2.0-alpha`) hem hazır ikili dosyayı (Rust kurmadan) indirerek hem de kaynak koddan kolayca denenebilir. Aşağıda genel amaçlı programları çalıştırma, yerel makine koduna (`-O3 -g`) derleme, `trace` ile izleme ve GPU/SafeTensors test adımları yer alır.

---

## Option 1: Prebuilt CLI Binary (No Rust Required)

Download the latest release binary from [**GitHub Releases**](https://github.com/ocop0909/ahsare/releases/latest):

### Linux (`x86_64`)
```bash
curl -fsSL https://raw.githubusercontent.com/ocop0909/ahsare/main/scripts/install.sh | bash
ahsare version
```

### Windows (`x86_64`) — PowerShell
```powershell
# After downloading ahsare-windows-x86_64.exe from Releases:
.\ahsare-windows-x86_64.exe version
.\ahsare-windows-x86_64.exe bench
```

### macOS (`arm64` Apple Silicon)
```bash
chmod +x ./ahsare-macos-arm64
xattr -dr com.apple.quarantine ./ahsare-macos-arm64
./ahsare-macos-arm64 version
./ahsare-macos-arm64 bench
```

*(Note: `ahsare build` and `ahsare bench`'s bare-metal C99 step use `clang` if present on your `PATH`.)*

---

## Option 2: Run from Source (`cargo`)

```bash
git clone https://github.com/ocop0909/ahsare.git
cd ahsare

# 1. Run general-purpose examples
cargo run --release -p ahsare-cli -- run examples/word_freq.ahs
cargo run --release -p ahsare-cli -- run examples/finance_units.ahs

# 2. Compile to a native -O3 -g executable and execute it
cargo run --release -p ahsare-cli -- build examples/fib_native.ahs -o ./fib_native
./fib_native

# 3. Inspect call stack & per-call timings, format code, or start interactive REPL
cargo run --release -p ahsare-cli -- trace examples/fib_native.ahs
cargo run --release -p ahsare-cli -- fmt examples/word_freq.ahs
cargo run --release -p ahsare-cli -- repl

# 4. Verify 3-line tensor kernels, run real WebGPU benchmark, quantize SafeTensors
cargo run --release -p ahsare-cli -- kernel-check examples/ffn_t158.ahs
cargo run --release -p ahsare-cli -- gpu-emit examples/ffn_t158.ahs --target wgsl
cargo run --release -p ahsare-cli -- gpu-emit examples/ffn_t158.ahs --target cuda
cargo run --release -p ahsare-cli -- gpu-bench
cargo run --release -p ahsare-cli -- quantize --demo
cargo run --release -p ahsare-cli -- bench
```
