# Ahsare for coding agents (`0.4.0-alpha.2`)

> **Türkçe Özet:** Bu sayfa bir YZ ajanına bütün README yerine yüklenecek kısa kılavuzdur. Ortamına göre neyi teslim edebileceğini söyler: yalnız sohbet erişimi olan ajan kodu çalıştırmadığını belirtir, terminal erişimi olan ajan `check`, `run` ve bağımsız beklenen çıktıyla karşılaştırma yapar, yalnız MCP erişimi olan ajan statik rapor alır ama programı çalıştıramaz. Python'dan ayrılan noktalar (değer satırının kendini yazması, sıfıra doğru kesen tamsayı bölmesi, `else` yedeğinin taşmayı yutmaması, blok kapsamlı adlar) ilk bölümdedir. Bu sayfadaki her Ahsare örneği testlerde çalıştırılır.

Load this page, not the whole README: it is what a model needs to write, check and run Ahsare. The full language is in [SPECIFICATION.md](SPECIFICATION.md). Every `ahsare` example on this page is run by the test suite and prints what it says.

## 1. Where Ahsare differs from Python

```ahsare
print(-5 / 2, -5 % 2)
7 / 2
xs = [3,1,2]
xs.sorted
print(10 / 0 else "undefined")
m = {"a": 1}
print(m["b"] else 0)
double(n) = n * 2
double(21)
# output:
# -2 -1
# 3
# [1, 2, 3]
# undefined
# 0
# 42
```

- **A line that is a value prints it.** `7 / 2` on its own line prints `3`. A block function still needs `return` (or the one-line form `double(n) = n * 2`).
- **Integer `/` truncates toward zero** and `%` keeps the sign of the dividend: `-5 / 2` is `-2`, while Python's `-5 // 2` is `-3`. Use `float(a) / b` for a fraction. When you port Python, check negative inputs.
- **`a else b`** gives `b` when `a` fails with a value error: division by zero, a missing key, a bad index, a `raise`. It never hides integer overflow, a limit (64 calls deep, 100000 iterations per loop) or a file error: those stop the program.
- **Names are block-scoped.** A name first assigned inside an `if` or a loop does not exist after it; assign it before the block.
- **Every function can be called with a dot** (`xs.sorted`, `a.gcd(b)`), and `xs.price.sum` reads a column.

## 2. What you can deliver

| Your access | What you can deliver | What you must not claim |
| :--- | :--- | :--- |
| Chat only | The source and the output you expect from it | That it ran, or that it processed real data |
| A terminal | A checked program, its real output and a comparison with an expected output you did not derive from that output | Success before the comparison passes |
| MCP only (`ahsare mcp`) | A static check report (`ahsare_check_program`) and the kernel tools | That a program ran: no MCP tool runs programs |

Start by asking which build you talk to: `ahsare version --json` (or the MCP tool `ahsare_capabilities`) gives the version, the git commit, the check report version and the engines available on this machine.

## 3. The loop with a terminal

```bash
ahsare check main.ahs --json --save-report r1.json   # static report, nothing runs
# ... edit main.ahs ...
ahsare check main.ahs --json --since r1.json --save-report r2.json
ahsare run main.ahs --no-return-value > actual.txt
cmp expected.txt actual.txt
```

Read the exit status and the JSON together:

- A failing check exits non-zero and still prints a full report. A missing file prints no report at all, so empty stdout is never a clean report.
- `ok: true` means the static check found no error. It does not mean the program is correct, and `executed` is always `false`: nothing ran yet.
- `complete: false` or `truncated: true` means some errors were not looked for or not listed. Fix what is listed and check again.
- Warnings (`severity: "warning"`) never fail the check; read them anyway.
- `native_build` is only analysed with `--native`.

`--since` prints only the change since a **full** report (`kind: "snapshot"`). Keep full reports with `--save-report`; a diff (`kind: "diff"`), another file's report or an older report version is refused.

| Field | Meaning |
| :--- | :--- |
| `new` | Not in the old report, which had checked that phase completely: you introduced it |
| `first_seen` | Not in the old report, but the old report was cut short and may have missed it |
| `closed` | Gone, and the new report checked its phase completely |
| `unknown` | Gone from the list, but the new report did not recheck its phase: not fixed |
| `ambiguous` | The same error repeated in one function changed count; read the lines in the full report to see which one changed |

## 4. Engines

- `ahsare run` (interpreter) runs every program.
- `ahsare run --jit` compiles integer and boolean programs and falls back to the interpreter for the rest; `--require-jit` fails instead.
- `ahsare build main.ahs -o app` needs `clang`. It does not support secrets, file and table built-ins, tensors, `view` or `route`.

All engines print the same output and stop at the same limits with the same messages.

## 5. MCP

```json
{
  "mcpServers": {
    "ahsare": { "command": "ahsare", "args": ["mcp"], "env": { "AHSARE_MCP_ROOT": "/path/to/project" } }
  }
}
```

- `ahsare_capabilities`: the build and what it supports.
- `ahsare_check_program`: `source` (with an optional `file` name) or the `path` of a `.ahs` file inside `AHSARE_MCP_ROOT`. It returns the same report and the same ids as `ahsare check --json`.

Check the JSON-RPC `error` first, then `result.isError` (the call itself failed), then the report's `ok`. A report with errors is a successful call. Both tools also return their JSON as `structuredContent`, so you never need to parse the text.

## 6. A first task

Task 26 of the token benchmark (`bench/tokens/tasks/26-safe-divide`) asks for `10/2`, `5/0` and `9/3`, printing an error for the division by zero and carrying on:

```ahsare
for a, b in [[10,2],[5,0],[9,3]]: "{a} / {b} = {a / b else "error: division by zero"}"
# output:
# 10 / 2 = 5
# 5 / 0 = error: division by zero
# 9 / 3 = 3
```

Only after `cmp expected.txt actual.txt` passes, answer the user with what happened: two results (5 and 3), and one division that could not be computed. Do not report the three matching lines as three successful divisions.
