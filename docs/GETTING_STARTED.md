# Getting Started with Ahsare v3.0

> **AI-First · Token-Minimal · Bare-Metal Matrix Language & Studio**  
> *Türkçe İpucu: Rust kurulumuna gerek kalmadan prebuilt ikilileri indirebilir ya da saniyeler içinde kaynak koddan derleyebilirsiniz.*

---

## Option A: Download Prebuilt Binary (No Rust Needed) / Önceden Derlenmiş İkili Dosya

### 🐧 Linux (Bash)
```bash
curl -fsSL https://raw.githubusercontent.com/ocop0909/ahsare/main/scripts/install.sh | bash
export PATH="$HOME/.local/bin:$PATH"
```

### 🍏 macOS (Apple Silicon / Intel)
```bash
curl -fsSL https://raw.githubusercontent.com/ocop0909/ahsare/main/scripts/install.sh | bash
chmod +x ~/.local/bin/ahsare ~/.local/bin/ahsare-studio
xattr -dr com.apple.quarantine ~/.local/bin/ahsare ~/.local/bin/ahsare-studio 2>/dev/null || true
export PATH="$HOME/.local/bin:$PATH"
```

### 🪟 Windows (PowerShell)
```powershell
New-Item -ItemType Directory -Force -Path "$HOME\.local\bin"
Invoke-WebRequest -Uri "https://github.com/ocop0909/ahsare/releases/latest/download/ahsare-cli-windows-x86_64.exe" -OutFile "$HOME\.local\bin\ahsare.exe"
Invoke-WebRequest -Uri "https://github.com/ocop0909/ahsare/releases/latest/download/ahsare-studio-windows-x86_64.exe" -OutFile "$HOME\.local\bin\ahsare-studio.exe"
[Environment]::SetEnvironmentVariable("Path", "$env:Path;$HOME\.local\bin", "User")
```

---

## Option B: Build from Source (`cargo`) / Kaynaktan Derleme

```bash
git clone https://github.com/ocop0909/ahsare.git
cd ahsare
export PATH="$HOME/.cargo/bin:$PATH"
cargo build --release -p ahsare-cli -p ahsare-studio
```

---

## 60-Second Verification & Core Commands / Temel Komutlar

Run the following commands to verify your installation and test AI matrix acceleration:

1. **Benchmark T-MAC & Hardware Matrix Operators**:
   ```bash
   ahsare bench
   ```
   *Expected Output:* AVX2/CUDA/WebGPU throughput metrics and 1.58-bit T-MAC speedups.

2. **AI-First DSL Check (`ffn_t158.ahs`)**:
   ```bash
   ahsare ai-check examples/ffn_t158.ahs
   ```
   *Expected Output:* Validates 1.58-bit ternary weights (`t158`), silu activation, and zero-allocation tile bounds.

3. **GPU WGSL Code Generation**:
   ```bash
   ahsare gpu-emit examples/ffn_t158.ahs --target wgsl
   ```
   *Expected Output:* Generated WebGPU compute shaders for browser & Vulkan/Metal runtimes.

4. **GPU Benchmark**:
   ```bash
   ahsare gpu-bench
   ```

5. **1.58-bit Matrix Quantization Demo**:
   ```bash
   ahsare quantize --demo
   ```

6. **Model Context Protocol (MCP) Server**:
   ```bash
   ahsare mcp
   ```

7. **Run English Ahsare Script (`hello_en.ahs`)**:
   ```bash
   ahsare run examples/hello_en.ahs
   ```
   *Expected Output:*
   ```text
   Hello, Ahsare v3.0 AI-First Studio!
   Computed 40 + 2 = 42
   ```

8. **Launch Ahsare Studio (GUI)**:
   ```bash
   ahsare-studio
   ```
   *Expected Output:* Launches the eframe/egui Living World AI Studio dashboard.
