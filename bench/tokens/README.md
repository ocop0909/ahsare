# Token benchmark

Ahsare's goal is to be a language that AI models can write with fewer tokens. This benchmark
checks that claim with real tokenizers instead of estimates. The current numbers are in
[RESULTS.md](RESULTS.md), which CI regenerates and compares on every push.

> **Türkçe özet:** Aynı 28 küçük görev Ahsare, Python, JavaScript, Rust ve C'de yazılır. Her
> çözüm çalıştırılır ve çıktısı `expected.txt` ile birebir aynı olmak zorundadır. Kaynakların
> token sayısı gerçek BPE tokenizer'larla (`o200k_base`, `cl100k_base`) ölçülür. Sonuçlar
> [RESULTS.md](RESULTS.md) dosyasındadır ve CI her gönderimde bu dosyanın güncel olduğunu denetler.
> Ahsare'nin ifade edemediği görevler gizlenmez, "Not expressible" bölümünde nedeniyle listelenir.

## What is measured

- **Tasks:** `tasks/<NN-name>/` holds a one-line, language-neutral description (`task.md`), the
  exact expected standard output (`expected.txt`) and one solution per language (`main.ahs`,
  `main.py`, `main.js`, `main.rs`, `main.c`).
- **Correctness:** every solution is executed (`ahsare run`, `python3`, `node`, `rustc -O`,
  `cc -std=c11 -O2`) and its output must match `expected.txt` exactly. A wrong solution fails the
  benchmark instead of being counted.
- **Tokens:** each source file is counted as-is with tiktoken's `o200k_base` and `cl100k_base`
  encodings. Characters and non-blank lines are reported too.
- **Coverage:** when a language cannot express a task with its standard library, the task holds
  `<language>.missing` with the reason. Such tasks are excluded from that language's token totals
  and listed in the report, so a missing feature is visible rather than hidden.

## Rules for solutions

1. Idiomatic code a competent developer would write, using only the standard library. Use the
   language's built-ins where they exist (for example `sorted` in Python, `sort` in Rust,
   `qsort` in C); do not golf.
2. No comments (the script rejects full-line comments).
3. Formatted by the language's standard formatter with default settings: `ahsare fmt`, Black,
   Prettier, rustfmt (edition 2021) and clang-format (LLVM style with 4-space indent, see
   [.clang-format](.clang-format)). `--check-format` enforces this.
4. Scripts stay scripts: Ahsare, Python and JavaScript use top-level code; Rust and C need `main`.

## Running it

```bash
cargo build --release -p ahsare-cli
python3 -m pip install -r bench/tokens/requirements.txt
npm install --global prettier@3.10.2
python3 scripts/test_token_bench.py
python3 scripts/token_bench.py --check-format --check
```

`python3 scripts/token_bench.py` rewrites `RESULTS.md`; `--write-format` formats every solution in
place; `--json out.json` also writes the raw numbers. The first run downloads the official
tokenizer vocabularies through tiktoken.

## Adding a task

Create `tasks/<NN-name>/` with `task.md`, `expected.txt` and, for each of the five languages,
either `main.<ext>` or `<language>.missing`. Run `--write-format`, then regenerate the report and
commit it together with the task.

## Limits of this benchmark

- **Source length is not the whole cost.** The tokens a model spends on a task also include failed
  attempts and the error messages it reads back. Models have seen little or no Ahsare, so they will
  make more mistakes in it. This benchmark does not measure that; a follow-up should give the
  `task.md` descriptions to models and count attempts and total tokens until the output matches.
- **Tokenizers:** only OpenAI's public encodings are used. Claude's tokenizer is not public, and the
  open-weight tokenizers (Llama, Qwen, DeepSeek) are not included yet. Counts between `o200k_base`
  and `cl100k_base` differ very little for code, but other tokenizers may rank languages differently.
- **Task set:** 28 small, deterministic scripts written by one author. They do not represent large
  programs, libraries, I/O-heavy code or concurrency, and no task reads input.
- **Go and other languages** are not included yet; any language with a command-line runner can be
  added in `scripts/token_bench.py`.
