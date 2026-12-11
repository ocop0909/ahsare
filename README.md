<p align="center">
  <img src="docs/assets/banner.svg" alt="Ahsare 0.4.0-alpha.1 — experimental language core and 1.58-bit AI toolkit" width="100%">
</p>

<p align="center">
  <a href="https://github.com/ocop0909/ahsare/actions/workflows/ci.yml"><img src="https://github.com/ocop0909/ahsare/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-Apache--2.0-blue.svg" alt="License: Apache-2.0"></a>
  <a href="CONTRIBUTING.md"><img src="https://img.shields.io/badge/Core-8%20Crates%20%7C%20alpha-orange.svg" alt="Rust workspace: 8 crates, alpha"></a>
  <a href="https://github.com/ocop0909/ahsare/releases/latest"><img src="https://img.shields.io/github/v/release/ocop0909/ahsare?color=38bdf8" alt="Latest Release"></a>
</p>

**Ahsare (`0.4.0-alpha.1`)** is an open-source, experimental programming language core and AI-kernel toolkit written in Rust (`Apache-2.0`). It is alpha software: interfaces and file formats may change, and several parts are deliberately small. What it contains today:
1. **Indented bilingual (EN/TR) syntax** with functions, `model` records, `List`/`Map`, `serde_json`-backed JSON, an interactive **REPL** (`ahsare repl`), a canonical **formatter** (`ahsare fmt`), source-mapped diagnostics and a call-tree/latency **tracer** (`ahsare trace`). Programs run on a **tree-walking interpreter**.
2. **Compile-time checks beyond standard types:** physical/financial units (`Meter`, `Second`, `USD`), `secret(...)` information-flow checks and explicit function capabilities (`uses FileSystem`). These are static-checker features of the interpreter; there is no cryptographic memory pinning or wiping.
3. **Native C99 AOT (`ahsare build`):** programs are compiled through `clang -std=c99 -O3 -g` (with `#line` directives) into native executables. Integer-only programs use plain C `int64_t`/`bool` with checked arithmetic; every other program (lists, strings, maps, models, JSON, units of measure, the standard library) uses an embedded reference-counted C runtime that reproduces the interpreter's values and output. All 28 benchmark tasks compile natively and print exactly the interpreter's output; differential tests run the native binaries under AddressSanitizer/UBSan.
4. **A small 1.58-bit AI toolkit:**
   - **AI-DSL kernels (`ahsare-ai-dsl`, `ahsare kernel-check`):** a 3-line tensor kernel DSL. `verify_shapes` proves *symbolic shapes* only (and signature validity); it says nothing about numerical correctness. Semantic rules (dtype of `rms`, one projection per weight, role/size consistency, literal dimensions) are enforced when the kernel is lowered to the IR. Numerics are checked by running a backend against the reference evaluator.
   - **Backends:** the reference evaluator runs any lowered kernel. The C99, WGSL and CUDA generators implement **only packed ternary `t158` weights and 1-2 projections**; kernels with `f32` / `sp24` / `lr` weights are reported as unsupported by those backends (never silently compiled as ternary).
   - **SafeTensors, `.ahsq` and `ahsare quantize` (`ahsare-safetensors`):** post-training absmean ternarisation into a persistent `.ahsq` file, plus `ahsare infer --demo`, a tiny randomly initialised Transformer that demonstrates the pipeline.
   - **MCP server (`ahsare mcp`):** a sandboxed stdio JSON-RPC server with 4 tools.

> **Türkçe Özet:** **Ahsare (`0.4.0-alpha.1`)**, 8 Rust kasasından oluşan, deneysel (alfa) bir dil çekirdeği ve 1.58-bit yapay zekâ araç takımıdır. Programlar ağaç gezen bir yorumlayıcıda çalışır; `ahsare build` ile programlar `clang` üzerinden yerel ikili dosyaya derlenir: yalnız tamsayı kullananlar doğrudan C tamsayılarıyla, listeler, metinler, sözlükler, modeller, JSON ve birimler kullananlar ise gömülü bir C çalışma kütüphanesiyle. 28 kıyaslama görevinin hepsi yerel derleniyor ve yorumlayıcıyla birebir aynı çıktıyı veriyor. Birim, `secret` ve `uses` denetimleri yalnızca derleme zamanı denetimleridir (kriptografik bellek silme/sabitleme yoktur). AI-DSL'de `verify_shapes` yalnızca sembolik ŞEKİLLERİ doğrular, sayısal doğruluk iddia etmez. C99/WGSL/CUDA üreteçleri yalnızca paketli üçlü (`t158`) ağırlık ve 1-2 projeksiyonu destekler; CUDA kaynağı bu depoda nvcc ile derlenmemiş ve GPU'da çalıştırılmamıştır. Nicemleme (`ahsare quantize`) varsayılan olarak kalibrasyonsuz, eğitim sonrası absmean üçlüleştirmedir; gerçek modellerde doğruluk kaybı büyüktür (aşağıda; `--bits 4|8` gerçek modellerde kaliteyi korur) ve demo sayıları rastgele ağırlıklardandır. `ahsare infer --demo` rastgele başlatılmış küçük bir modeldir, model kalitesini göstermez. Hız/oran/benzerlik sayıları yalnızca ölçüldükleri makine ve şekil için geçerlidir, genelleştirilemez. Gerçek tokenizer'larla yapılan token ölçümünde ([bench/tokens/RESULTS.md](bench/tokens/RESULTS.md)) Ahsare 28 görevin hepsini çözüyor ve aynı programlar için Python'dan yaklaşık %26, JavaScript'ten %43, Rust'tan %49, C'den %69 **daha az** token harcıyor (`o200k_base`, toplam; 28 görevin 26'sında Python'dan kısa). Bunu sağlayan v2 sözdizimi ([docs/DESIGN_V2.md](docs/DESIGN_V2.md)): tek başına duran değer satırı değerini yazar (`"Merhaba"`, `xs.sorted`), `fn kare(n) = n * n` ve koşul listeli fonksiyonlar, isimsiz döngüler (`for 1 to 15: ...` içinde `it`), `tekrarla n:`, `1 to 10 where it.even` süzgeci, parantezsiz çağrılar (`xs.len`, `metin.upper`), sözlük anahtarı ve liste sütunu okuma (`rows.qty.sum`), `csv`, `a @ b` matris çarpımı, tek tırnaklı ham metin, ilk atamada otomatik tanımlama ve `model Hesap(sahip, bakiye):` altında kaydı güncelleyen metotlar. Standart kütüphane ve sözdizimi: `len`, `sum`, `sorted`, `reversed`, `int`, `float`, `str`, `gcd`, `lcm`, `counts`, `zip`, `enumerate`, `any`, `all`, tek argümanlı `min`/`max`; `a if c else b`, liste kavrama ve `sum(x for x in xs)`, `a, b = b, a + b`, `for k, v in m.items()`, `x in xs`, dilimleme, negatif indeks, `Item("kalem", 3)` gibi konumsal model kurma. Bu işlemler `secret` değerleri hem derleme hem çalışma zamanında reddeder. Hata yönetimi: `dene:` / `yakala hata:` / `fırlat` (`try` / `except` / `raise`), yorumlayıcıda ve yerel derlemede aynı. Modüller: `al "kitaplik/geo"` (`import`) yalnızca `işlev` ve `yapı` bildirimleri içeren dosyaları yükler; `al "kitaplik/geo" olarak geo` ile adlar kendi ad alanında kalır (`geo.alan(...)`), `al "kitaplik/geo" (alan)` yalnızca seçilen adları getirir; hatalar ilgili dosya ve satırla bildirilir. Paketler: `ahsare.toml` yerel yol bağımlılıklarını tanımlar, `al "@geo"` paketten yükler, `ahsare pkg lock` içerik özetlerini `ahsare.lock`'a yazar ve değişen bağımlılık reddedilir. Hugging Face Llama/Mistral klasörleri `ahsare quantize <klasör>` ile içe aktarılır, `ahsare infer --tokenizer tokenizer.json --prompt "metin"` metin alıp metin üretir. Gerçek TinyLlama-1.1B ile ölçüldü: 16 bitte içe aktarma bağımsız referansla birebir aynıdır (en büyük logit farkı 1e-4, perplexity 3.43, "The capital of France is" → " Paris."); eğitim sonrası 1.58-bit nicemleme ise gerçek modeli kullanılamaz kılar (perplexity 50 binin üstünde), yani 1.58-bit ancak buna göre eğitilmiş (BitNet tarzı) ağırlıklarla anlamlıdır.

Hazır modeller için `ahsare quantize --bits 8` veya `--bits 4` var. Ağırlıklar 32 sütunluk gruplar halinde, grup başına bir F16 ölçekle 8 veya 4 bitlik tamsayı olarak saklanır; çekirdek AVX2 ile çalışır. TinyLlama-1.1B ölçümleri:

| Sürüm | Dosya | Tepe bellek | Perplexity | Hız |
|---|---|---|---|---|
| 16-bit | 2.2 GB | 2.07 GiB | 3.43 | 7.8 token/sn |
| 8-bit | 1.31 GB | 1.24 GiB | 3.43 | 12.6 token/sn |
| 4-bit | 808 MB | 792 MiB | 3.52 | 10.2 token/sn |
| 4-bit + int8 gömme | 677 MB | 668 MiB | 3.51 | — |

8-bit 16-bit'ten ayırt edilemiyor; 4-bit belleği üçte bire indiriyor ve perplexity'yi yalnızca %2.6 artırıyor. `ahsare check --json` programı çalıştırmadan YZ araçları için makinece okunur rapor verir. `ahsare run --jit` tamsayı/mantıksal programları Cranelift ile bellekte makine koduna çevirir (C derleyicisi gerekmez; `fib(27)` yorumlayıcıda 0.6 sn, JIT ile derleme dahil ~2 ms); kapsam dışı programlar tek satır uyarıyla yorumlayıcıda çalışır, sonuçlar ve hata mesajları yorumlayıcıyla aynıdır. Çıkarım belleği: `--int8-embeddings` ile gömme tablosu ve LM head token başına ölçekli int8 saklanır (sentetik 32 bin kelimelik modelde dosya 128 MiB'tan 34 MiB'a, tepe bellek 132 MiB'tan 39 MiB'a indi; demo modelde en kötü logit benzerliği 0.998). Gruplu sorgu dikkati (GQA) desteklenir, KV önbelleğinde yalnızca anahtar/değer başları tutulur ve önbellek `num_heads / num_kv_heads` kat küçülür (Llama-3-8B düzeninde 8192 konum için f32'de 8 GiB yerine 2 GiB; hesap, ölçüm değil). Model dosyası varsayılan olarak belleğe eşlenir (mmap; `--no-mmap` belleğe okur). Ağırlıklar işletim sisteminin paylaşılan sayfa önbelleğinde durur, aynı modeli çalıştıran işlemler tek kopyayı paylaşır; 128 MiB'lık modelde işlemin özel belleği 128.6 MiB'tan 0.6 MiB'a indi. Model doğrudan dosya görüntüsünden çalışır, ağırlıkların ikinci kopyası yoktur (128 MiB'lık sentetik modelde tepe bellek 260 MiB'tan 133 MiB'a indi), F16/BF16 gömme tablosu ve LM head 16 bit kalır, KV önbelleği yalnızca üretilen konum kadar büyür ve `--kv int8` ile yaklaşık 4 kat küçülür (demo modelde en kötü logit benzerliği 0.998, ilk token 64 adımın 60'ında aynı; rastgele ağırlıklı demo, gerçek model kalitesi iddiası değildir). Dilin bugünkü tanımı [docs/SPECIFICATION.md](docs/SPECIFICATION.md) içindedir ve oradaki her örnek testlerde çalıştırılır. Test durumu için `cargo test --workspace` ve CI rozetine bakın. Hızlı başlangıç: [docs/GETTING_STARTED.md](docs/GETTING_STARTED.md).

---

## The v2 syntax: fewer tokens than Python

A line that is a value shows it; loops can be nameless; one-line functions, case lists, `where`, paren-less calls, column access, `csv` and `@` replace the boilerplate. The full rules are in [docs/DESIGN_V2.md](docs/DESIGN_V2.md) and [docs/SPECIFICATION.md](docs/SPECIFICATION.md).

```ahsare
for 1 to 15: "FizzBuzz" if it % 15 == 0 else "Fizz" if it % 3 == 0 else "Buzz" if it % 5 == 0 else it

fn grade(score) =
    "A" if score >= 90
    "B" if score >= 80
    "F"

rows = csv("name,qty\napple,3\npear,5")
for rows: "{it.name}: {it.qty} ({grade(it.qty * 20)})"
"total: {rows.qty.sum}"
2..30 where it.odd

model Account(owner, balance):
    fn deposit(amount):
        balance += amount
        "{owner}: {balance}"

acc = Account("Ayse", 100)
acc.deposit(50)
```

On the 28 benchmark tasks, counted with real tokenizers ([bench/tokens/RESULTS.md](bench/tokens/RESULTS.md)), Ahsare needs **0.74x** Python's tokens (`o200k_base`, total; geometric mean 0.75x, shorter in 26 of 28 tasks). Against JavaScript it needs 0.57x, against Rust 0.51x and against C 0.31x. Every task prints the same output on the interpreter and natively.

## General-Purpose Language Examples

* **`examples/fib_native.ahs`** — Recursive Fibonacci + prime counter compiling to native `-O3 -g` C99 (`./fib_native` prints `fib(10) = 55, primes(<50) = 15`), plus `ahsare trace`.
* **`examples/finance_units.ahs`** — Compile-time dimensional analysis (`Meter / Second`, `USD`) and `secret(...)` checks.
* **`examples/word_freq.ahs`** — Word-frequency analyzer using `Map`/`List`, `serde_json` encoding, and the built-in `tensor_t158_bench(4, 64, 128)`.
* **`examples/ffn_t158.ahs`** — Standalone 3-line kernel DSL (supported by every backend):
```ahsare
@bare @noalloc @tile(64)
fn ffn[B,D,H](x:f16[B,D], w1:t158[D,H], w2:t158[H,D]) -> f16[B,D]:
    rms(x) |> (w1 ⊕ silu) |> w2
```
* **`examples/mlp_sparse.ahs`** — An `f32` kernel with an `sp24` weight. The reference evaluator runs it; `ahsare kernel-check` prints that the C99/WGSL/CUDA backends do not support it.

Kernel details: `@tile(N)` accepts 16/32/64/128/256 and affects the C99 and CUDA output only (the WGSL shader uses a fixed workgroup size of 64). Activations are exactly what the source says (identity when none is written; `relu`, `silu`, `gelu`, `tanh`, `sigmoid`, `softmax` are supported). `f16` tensors are computed in 32-bit float.

---

## Commands and What They Actually Do

```bash
# Build once, then use the binary (or prefix with `cargo run --release -p ahsare-cli --`)
cargo build --release -p ahsare-cli
```

| Command | Behaviour |
| :--- | :--- |
| `ahsare kernel-check <file.ahs>` | Verifies symbolic shapes, lowers to the IR and prints a **per-backend support list** (reference / C99 / WGSL / CUDA), plus both token comparisons. |
| `ahsare gpu-emit <file.ahs> --target wgsl\|cuda [-o out]` | Emits WGSL or CUDA source (ternary `t158`, 1-2 projections only). The CUDA wrapper `launch_ahsare_cuda_<name>` returns an `int` error code. |
| `ahsare gpu-bench [--batch N] [--dim N] [--hidden N]` | Runs the very shader `gpu-emit` produces on a real `wgpu` device and checks the output against the CPU reference. Reports host dispatch-latency percentiles (20 warmup + 50 timed), on-device time from GPU timestamp queries when the adapter supports them, and one-off upload / shader-compile / readback costs separately. Device limits are checked before allocation and device errors are returned, not aborted on. |
| `ahsare bench [--batch N] [--dim N] [--hidden N] [--rank N] [--iters N]` | One **synthetic, single-threaded FFN workload**. Prints the host CPU, warns on debug builds, reports avg/p50/min per engine. Error columns compare against FP32 on **random** weights, so they say nothing about real model quality. The low-rank row is the optimal rank-r truncation of the same dense weights (its reconstruction error is printed). The bare-metal C99 row runs the harness's own synthetic weights in a separate process: timing only, accuracy columns are `n/a`, and its real output is verified against the IR reference evaluator. |
| `ahsare quantize <file\|dir\|index.json\|--demo> [-o out.ahsq] [--group-size N] [--preserve-sensitive]` | Writes a real persistent `.ahsq` file (temp file, read back and verified, then atomically renamed). Only 2-D float tensors are quantized; every other tensor, including all integer/bool dtypes (all 13 SafeTensors dtypes are parsed), is preserved verbatim. Prints an estimated peak RAM and, on Linux, the OS-measured process peak RSS. The parser enforces the SafeTensors layout rules (contiguous, fully covering, no overlap, no duplicate keys, string-to-string metadata) and rejects NaN/Inf weights. |
| `ahsare inspect <model.ahsq>` | Inspects a checksum-verified `.ahsq` file. |
| `ahsare infer [--demo\|<model.ahsq>] [--tokens N] [--group-size G]` | Runs a Transformer over integer token IDs. `--demo` is a tiny **randomly initialised** model: it demonstrates the pipeline, not model quality. |
| `ahsare sysinfo` | Reports host CPU SIMD, `wgpu` adapter and C99 toolchain. |
| `ahsare mcp` | Starts the stdio MCP server (see [SECURITY.md](SECURITY.md) for its limits). |

```bash
cargo run --release -p ahsare-cli -- kernel-check examples/mlp_sparse.ahs
cargo run --release -p ahsare-cli -- gpu-bench --batch 8 --dim 256 --hidden 512
cargo run --release -p ahsare-cli -- bench --iters 100
cargo run --release -p ahsare-cli -- quantize --demo -o demo.ahsq
cargo run --release -p ahsare-cli -- inspect demo.ahsq
```

### `run` vs `build`: what each path supports

| Feature | `ahsare run` (interpreter) | `ahsare build` (native) |
|---|---|---|
| Int / Float / Bool / String arithmetic, checked Int overflow and division | yes | yes |
| Lists, maps, models, comprehensions, slicing, multiple assignment | yes | yes |
| Standard library (`len`, `sorted`, `counts`, `zip`, string methods, ...) | yes | yes |
| `json_encode` / `json_decode` (RFC 8259 numbers) | yes | yes |
| Units of measure (`12.5 USD`, `Meter/Second`) | yes | yes |
| Unicode `upper()` / `lower()` | yes | yes (same pinned tables) |
| `secret` / `gizli` values | yes | no: rejected with the source line |
| `view` / `route` declarations | yes | no: rejected with the source line |
| `table_*`, `file_*`, `tensor_t158_bench` built-ins | yes | no: rejected with the source line |
| `try` / `except` / `raise` (`dene` / `yakala` / `fırlat`) | yes | yes (setjmp unwinding, leak-checked) |
| `import "file"` / `al "file"` modules (`fn` and `model` declarations) | yes | yes |
| Call depth / loop iterations | 64 / 100000 | 20000 / unlimited |

A rejected program prints the line and the feature, e.g. `line 4: native compilation does not yet support 'secret' values`, and suggests `ahsare run`. CI checks the table: `scripts/native_equivalence.py` runs every benchmark task and example through both paths (real `-O3` build) and fails on any difference, and the differential tests in `crates/ahsare-lang/src/aot_dyn_tests.rs` run under AddressSanitizer/UBSan on Linux. `ahsare run` also prints the entry function's non-Unit return value (`Return value: ...`); a native binary does not.

### `ahsare check --json` (for editors and AI agents)

`ahsare check file.ahs --json` statically checks a program without running it and prints a versioned JSON report: `ok`, `diagnostics[]` (`kind` such as `parse`, `secret_leak`, `dimension_mismatch`, `capability`, `unknown_symbol`, plus `line`, `message`, `help`), the declared functions/models/globals with their types, and whether `ahsare build` can compile it natively (and why not). It exits non-zero when there are diagnostics. The language as implemented is described in [docs/SPECIFICATION.md](docs/SPECIFICATION.md); every example there is run by the test suite.

### Hugging Face checkpoints and text (`quantize <hf_dir>`, `infer --prompt`)

- **Importing a checkpoint:** `ahsare quantize <hf_dir> -o model.ahsq` reads a Hugging Face `LlamaForCausalLM` / `MistralForCausalLM` directory: `config.json` plus `model.safetensors` or a sharded index. During import it:
  - transposes the projections to this project's `[in, out]` layout;
  - reorders the q/k rows from HF's `rotate_half` RoPE pairs to the runner's interleaved pairs;
  - handles tied embeddings;
  - embeds the config, so `infer` needs no flags.
- **Memory while importing:** shards are memory-mapped, and only the tensor being quantized is widened to `f32`.
- **Precision:** embeddings, the LM head and norms stay full precision for HF directories. `--int8-embeddings` still applies.
- **Refused checkpoints:** attention/MLP biases, RoPE scaling, non-SiLU activations, other architectures and pre-quantized checkpoints are refused, and the error names the field.
- **Text in, text out:** `ahsare infer model.ahsq --tokenizer tokenizer.json --prompt "text" [--tokens N]` prints the prompt IDs, the generated IDs and the decoded text. `ahsare tokenize tokenizer.json "text"` shows the IDs, pieces and round trip.
  - Supported tokenizers are BPE `tokenizer.json` files of two kinds:
    - byte-level (GPT-2 / Llama-3 splits);
    - SentencePiece-style (Metaspace `▁`, byte fallback).
  - Added/special tokens and the BOS/EOS post-processor are supported.
  - Unigram tokenizers, other split patterns and unknown normalizers are refused.
- **Measured on a real checkpoint (TinyLlama-1.1B-Chat-v1.0, BF16, 2.2 GB; one x86 laptop, 16 threads):**
  - **Import:** the import is exact. Ahsare kept every weight in 16 bits, and its logits were compared with an independent numpy transcription of the HF Llama forward pass on 13 positions. Max logit difference was 1.1e-4 (logits up to 20); cosine was 0.9999999; top-1 matched on 13 of 13.
  - **Text:** `infer --tokenizer --prompt "The capital of France is"` continues with " Paris.".
  - **Speed and memory:** 16-bit perplexity on a 146-token Wikipedia-style passage is 3.43, at 7.8 tokens/s. Peak RSS is 2.1 GiB, mostly shared, memory-mapped file pages.
  - **Tokenizer:** the real `tokenizer.json` round-trips English, Turkish and emoji exactly. "Hello world" encodes to `[1, 15043, 3186]`.
  - **1.58-bit is not usable on a real model:** post-training ternary quantization (no calibration, no retraining) makes the model unusable, so it needs quantization-aware training, as BitNet does.

    | Variant | File | Perplexity | Top-1 vs 16-bit | Speed |
    |---|---|---|---|---|
    | 16-bit (no quantization) | 2.2 GB | 3.43 | 100% | 7.8 tok/s |
    | 1.58-bit per tensor | 505 MB | 60,756 | 0% | 33.6 tok/s |
    | 1.58-bit, groups of 64 | 565 MB | 53,700 | 0% | 4.0 tok/s |
    | 1.58-bit + int8 embeddings | 374 MB | 52,423 | 0% | 33.6 tok/s |

    The 1.58-bit runs are fast and small but produce no usable text. Groups of 64 used to run at 0.2 tok/s; a 16-entry lookup per block, as T-MAC does, made it 20× faster.
- **How it is verified on synthetic checkpoints (in the test suite):**
  - Runners built from the HF layout give the same logits, to 1e-4, as runners built from the original layout. Checked for MHA, GQA, tied embeddings, shards, BF16 and F16.
  - The imported runner matches an independent `f64` transcription of the HF Llama forward pass (`rotate_half`, `repeat_kv`) to 1e-4.
  - A transpose-only import without the reordering differs by more than 1e-3, so this check can fail.
- **Not yet verified:**
  - Only one real checkpoint has been measured (above), and none at 7B scale.
  - Generation is greedy and does not stop at EOS.

### JIT (`ahsare run --jit`)

`ahsare run --jit file.ahs` compiles the program in-process with Cranelift, with no C compiler needed.
- **Covered programs:** integer and boolean values, functions (including recursion), `if`/`while`/`for`, arithmetic, comparisons, `abs`/`min`/`max`, and `print` of these values with string interpolation.
- **Fallback:** anything else (floats, strings as values, lists, maps, models, stdlib calls) is reported in one stderr line and the program runs on the interpreter.
- **Matching the interpreter:** the JIT keeps the interpreter's results, error messages, overflow checks, call-depth limit (64) and loop limit (100,000 iterations). The interpreter is the reference here; the typed C backend allows deeper recursion and unlimited loops.
- **Verification:**
  - every eligible benchmark/example program is compared with the interpreter (stdout, stderr, exit code);
  - 38 targeted tests;
  - 1,500 random generated programs.
- **Speed:** `fib(27)` takes 0.6 s on the interpreter and about 2 ms with `--jit`, compilation (0.5 ms) included.
- **Options:** `AHSARE_JIT_TIMING=1` prints compile and run time. `cargo build -p ahsare-cli --no-default-features` builds without Cranelift.
- **Platforms:** tested on Linux x86_64. macOS and Windows run the test suite in CI.

### 4-bit and 8-bit weights (`quantize --bits 4|8`)

`ahsare quantize <model> --bits 8` or `--bits 4` stores each projection as 8-bit or 4-bit integers with one scale per group of 32 columns (`--group-size N` changes the group size).
- **How the scales are chosen:** 8-bit uses absmax. 4-bit tries 19 candidate scales per group and keeps the least-squares best, as llama.cpp does.
- **Storage:** the scales are F16, and the integers sit next to them as ordinary `.ahsq` tensors, so the file format did not change. Inference reads them in place from the memory-mapped file.
- **Kernels:** on x86-64 with AVX2/FMA/F16C, the kernels widen 8 weights per step. Each row's scales are decoded once with `vcvtph2ps` and four rows share each output load/store. Other CPUs use a portable kernel; a test checks that both give the same result.

**Measured on TinyLlama-1.1B-Chat** (same 146-token passage and laptop as above; perplexity and top-1 agreement are against the 16-bit model):

| Weights | File | Peak RSS (`infer`) | Perplexity | Top-1 vs 16-bit | Speed |
|---|---|---|---|---|---|
| 16-bit (BF16) | 2.20 GB | 2.07 GiB | 3.43 | 100% | 7.8 tok/s |
| 8-bit | 1.31 GB | 1.24 GiB | 3.43 | 99.3% | 12.6 tok/s |
| 4-bit | 808 MB | 792 MiB | 3.52 | 86.9% | 10.2 tok/s |
| 4-bit + `--int8-embeddings` | 677 MB | 668 MiB | 3.51 | 87.6% | — |
| 1.58-bit (for comparison) | 505 MB | — | 60,756 | 0% | 33.6 tok/s |

- **Quality:** 8-bit is indistinguishable from 16-bit. 4-bit costs 2.6% perplexity.
- **Memory:** the 4-bit + int8-embedding model needs a third of the memory: 668 MiB peak, of which 13 MiB is private and the rest shared file pages.
- **Text:** every 4/8-bit variant completes "The capital of France is" with " Paris.".
- **Speed:** reading fewer bytes makes 8-bit and 4-bit faster than 16-bit. On one 2048×5632 projection, 8-bit runs at 0.60 ms, 4-bit at 0.91 ms and BF16 at 1.22 ms.
- **Group size:** groups of 64 give a slightly smaller file (777 MB) at perplexity 3.60.
- **Limits:**
  - These numbers come from one model, one passage and one machine; it is not a benchmark suite.
  - 4-bit needs an even column count and an even group size.
  - Inference is single-threaded.

### Inference memory (`ahsare infer`)

The `.ahsq` runner keeps the model small in memory, not only on disk:
- **Memory-mapped by default:** `ahsare infer` maps the `.ahsq` file instead of reading it into private memory (`--no-mmap` reads it). The checksum is still verified.
  - The weights live in the OS page cache, so every process running the same model shares one copy.
  - For a file on disk, the OS can drop those pages under memory pressure and re-read them later.
  - The file must not be rewritten in place while it is in use. `ahsare quantize` replaces files atomically, which is safe.
- **One copy of the weights:** the loaded model multiplies straight from the file image. Ternary layers (2 bits per weight) and preserved `F32`/`F16`/`BF16` embedding tables and LM heads are views into it; only the small norm vectors are decoded. A 16-bit table is never widened to `f32`.
- **int8 embedding table and LM head:** `ahsare quantize --preserve-sensitive --int8-embeddings` stores both as int8 with one `f32` scale per token. The runner multiplies from those bytes directly.
  - Size: a quarter of `f32`, half of `F16`/`BF16`. These two tensors are often the largest part of a small model.
  - Measured on a synthetic model (4 layers, dim 512, vocab 32000, 8 query and 2 key/value heads):
    - the `.ahsq` file fell from 128 MiB to 34 MiB;
    - `ahsare infer` peak RSS fell from 132 MiB to 39 MiB;
    - the generated tokens were unchanged.
  - On the random-weight demo model, against the same model with 32-bit tables:
    - worst logit cosine 0.998, same top-1 at 27 of 32 positions;
    - `infer --demo --int8-embeddings` gives KL 0.00245 against FP32, versus 0.00243 without int8.
  - This is not a quality claim for real models.
- **Grouped-query attention (GQA):** models whose config has fewer key/value heads than query heads (`ahsare.num_kv_heads`) run with only the key/value heads cached. The KV cache is `num_heads / num_kv_heads` times smaller.
  - This is arithmetic, not a measurement. With a Llama-3-8B-like layout (32 layers, 32 query heads, 8 key/value heads, head size 128), an `f32` cache needs 256 KiB per position instead of 1 MiB. At 8192 positions that is 2 GiB instead of 8 GiB, or about 0.5 GiB with `--kv int8`.
  - The cached path is tested against an independent full-sequence reference at 8/2, 8/1 and 4/2 heads.
- **KV cache:** it grows with the positions actually generated instead of being preallocated for `max_seq_len`. `--kv int8` stores keys and values as int8 with one scale per position and head, about 4x smaller than `f32` for real head sizes.

`ahsare infer model.ahsq --kv int8` prints the file, weight and KV-cache bytes and the peak RSS measured by the OS.

Measured on a synthetic 128 MiB `.ahsq` file: 4 layers, dim 512, vocab 32000, embedding and LM head kept in `f32`. Running `ahsare infer` on it:
- The peak RSS fell from 260 MiB to 133 MiB, about the size of the file.
- The generated tokens were unchanged.
- The earlier version held the file image and a parsed copy of the weights at the same time.
- With the file memory-mapped (on btrfs), the process's private memory after generation is 0.6 MiB, against 128.6 MiB with `--no-mmap`. The weights sit in 132 MiB of shared, mapped file pages instead.
- Total RSS is the same in both modes, because verifying the checksum reads the whole file once.

int8 KV accuracy is measured only on the random-weight demo model, which has nearly flat logits (test `int8_kv_cache_is_four_times_smaller_and_tracks_f32_logits`). Over 64 positions it gives:
- worst logit cosine 0.998 against the `f32` cache;
- the same top-1 token at 60 of 64 positions.

This is not a quality claim for real models.

### How to read numbers

* **Storage:** ternary weights `{-1, 0, +1}` carry `log2(3) ≈ 1.585` bits of information, but `BitMat158` stores them at **2 bits per weight** (4 per byte). "1.58-bit" is the information content, not the on-disk size. The `16x` figure is the weight-storage reduction **versus FP32 weights only** (about `8x` vs FP16); it is not a whole-model or peak-process memory reduction (scales, preserved tensors and conversion RSS are extra).
* **Timings, speedups and cosine/error numbers** printed by `bench`, `gpu-bench`, `quantize` and `infer --demo` are valid only for the machine, build profile and shape they were measured on, and the accuracy columns use random weights. They are **not** general properties of Ahsare and this README deliberately quotes none; run the commands on your own hardware.
* **Token counts:** `bench` and `kernel-check` print two comparisons. The DSL is shorter than a low-level Triton/bit-packing reference but **longer** than a concise high-level PyTorch FFN; both are reported, and the counts are a heuristic, not a real tokenizer.
* **Token benchmark (real tokenizers):** [bench/tokens/RESULTS.md](bench/tokens/RESULTS.md) compares the same 28 small programs in Ahsare, Python, JavaScript, Rust and C with tiktoken's `o200k_base` and `cl100k_base`; every solution is executed and must print the expected output, and CI checks that the file is current. Ahsare solves all 28 tasks with about 5% **fewer** tokens than Python, 27% fewer than JavaScript, 35% fewer than Rust and 60% fewer than C (`o200k_base` totals); the margin over Python is small and task-dependent (Ahsare is shorter in 14 of 28 tasks), and the report lists every task a language cannot express.

---

## Try in 60 Seconds

Prebuilt binaries are published **only for `linux-x86_64` and `macos-arm64`** (the Windows `.exe` is a manual download from [**GitHub Releases**](https://github.com/ocop0909/ahsare/releases/latest)). Other platforms build from source.

Safer path (download, inspect, then run):
```bash
curl -fsSLo install.sh https://raw.githubusercontent.com/ocop0909/ahsare/main/scripts/install.sh
less install.sh          # read it first
bash install.sh
ahsare version
```
Shortcut (executes a remote script without inspection; only if you trust the source):
```bash
curl -fsSL https://raw.githubusercontent.com/ocop0909/ahsare/main/scripts/install.sh | bash
```
The installer verifies the SHA-256 checksum, smoke-tests the new binary, installs atomically and keeps the previous binary as `ahsare.previous`. `AHSARE_VERSION=core-v0.3.0-alpha` pins a tag and `AHSARE_INSTALL_DIR` sets the destination. Release artifacts carry GitHub build-provenance attestations (`gh attestation verify <file> --repo ocop0909/ahsare`).

Build from source:
```bash
cargo install --git https://github.com/ocop0909/ahsare ahsare-cli
# or, inside a checkout, run the same checks CI runs:
RUSTFLAGS="-D warnings" cargo test --workspace --all-targets
cargo clippy --workspace --all-targets -- -D warnings
```

---

## Limitations / What Is Not Claimed

- **Not a finished language.** No package registry (only local path packages), database drivers or web UI framework. The JIT covers only integer/bool programs. There is no studio/IDE, no P2P/mesh, no quantum or TEE support, no autodiff, no database and no CRDT. [docs/VISION.md](docs/VISION.md) is a long-term vision, not a feature list; [docs/SPECIFICATION.md](docs/SPECIFICATION.md) describes the language as implemented today (its examples are run by the test suite).
- **`verify_shapes` is a shape check, not a proof of correct numerics.**
- **AOT coverage:** `ahsare build` does not compile `secret` values, `view`/`route` declarations or the `table_*`/`file_*`/tensor built-ins (these run on the interpreter). Native binaries allow a call depth of 20000 and have no loop-iteration cap, while the interpreter stops at depth 64 and 100000 loop iterations; a runtime error in a native binary prints `error: ...` after the output produced so far.
- **`secret` and `uses` are compile-time checks** of this interpreter. No cryptographic memory pinning or wiping exists.
- **GPU/CUDA:** the WGSL path runs on real devices through `wgpu`. The CUDA emitter produces source only; it is syntax-checked with clang's CUDA front end in tests but has **never been compiled with `nvcc` or run on a GPU** in this repository. C99/WGSL/CUDA support only packed ternary `t158` weights with 1-2 projections.
- **Quantization is naive:** post-training absmean ternarisation with no calibration or fine-tuning, so accuracy loss on real models is large. No evaluation on real public checkpoints has been done; the demo's metrics come from random weights.
- **1.58-bit needs a model trained for it:** importing a real Llama checkpoint is exact in 16 bits (TinyLlama-1.1B, above). Ternary post-training quantization of that model is not usable (perplexity 3.43 → over 50,000), so 1.58-bit only pays off with quantization-aware-trained (BitNet-style) weights. For existing models, use `--bits 8` (no measurable loss) or `--bits 4` (+2.6% perplexity, a third of the memory). There is no GGUF import ([ROADMAP.md](ROADMAP.md)).
- **Testing limits:** CI runs tests on Linux/macOS/Windows with warnings as errors, clippy with warnings as errors, `cargo audit` and CLI smoke runs. There are deterministic fuzz-style tests, but no coverage-guided fuzzing and no miri. The NEON code path is not exercised by local x86 development, and CUDA is not executed anywhere. For the current test status see the CI badge or run `cargo test --workspace`.
- **Why GitHub shows `Rust 100%`:** `.ahs` is not in GitHub's Linguist dictionary.

---

## Workspace Crates (`8` Crates)

| Crate | Purpose |
| :--- | :--- |
| `ahsare-ast` | Canonical IR/AST nodes, De Bruijn indexing, capabilities, dimensional vectors |
| `ahsare-lang` | Lexer, parser, static unit/secret/capability checker, tree-walking interpreter (`serde_json`), C99 `-O3 -g` AOT, tracer, formatter |
| `ahsare-matrix` | `DenseMatF32`, `BitMat158` (`AVX2 vpshufb` / `NEON vqtbl1q_s8`), 2:4 sparse, low-rank, fused L1 FFN |
| `ahsare-ai-dsl` | Tensor kernel parser, symbolic shape check, lowering to `TensorIr`, reference evaluator, C99 codegen, token metrics |
| `ahsare-gpu` | `wgpu` WGSL execution + benchmark runner, CUDA `.cu` source emitter |
| `ahsare-safetensors` | SafeTensors reader, sharded `index.json` quantizer, persistent `.ahsq`, small Transformer inference demo |
| `ahsare-mcp` | Resource-bounded, path-sandboxed JSON-RPC 2.0 `stdio` MCP server |
| `ahsare-cli` | The `ahsare` binary (`run`, `check`, `build`, `trace`, `fmt`, `repl`, `kernel-check`, `gpu-emit`, `gpu-bench`, `sysinfo`, `infer`, `quantize`, `inspect`, `bench`, `mcp`, `version`) |

---

## License & Security
- **License:** [Apache-2.0](LICENSE) (declared in [Cargo.toml](Cargo.toml)) · **Security:** [SECURITY.md](SECURITY.md) · **Guide:** [docs/GETTING_STARTED.md](docs/GETTING_STARTED.md) · **Roadmap:** [ROADMAP.md](ROADMAP.md)
