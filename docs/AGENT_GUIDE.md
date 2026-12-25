# Ahsare for coding agents (`0.4.0-alpha.14`)

> **Türkçe Özet:** Bu sayfa bir YZ ajanına bütün README yerine yüklenecek kısa kılavuzdur. Ortamına göre neyi teslim edebileceğini söyler: yalnız sohbet erişimi olan ajan kodu çalıştırmadığını belirtir, terminal erişimi olan ajan `ahsare verify` ile statik kontrolü, çalıştırmayı ve bağımsız beklenen çıktıyla karşılaştırmayı tek kayıtta yapar (çıkış kodu ile kaydın `ok` alanı hiç çelişmez), yalnız MCP erişimi olan ajan statik rapor alır ama programı çalıştıramaz. Python'dan ayrılan noktalar (değer satırının kendini yazması, sıfıra doğru kesen tamsayı bölmesi, `else` yedeğinin taşmayı yutmaması, blok kapsamlı adlar) ilk bölümdedir. Bu sayfadaki her Ahsare örneği testlerde çalıştırılır.

Load this page, not the whole README: it is what a model needs to write, check and run Ahsare. The whole syntax on one page, as one runnable program, is [QUICK_REFERENCE.md](QUICK_REFERENCE.md) (`ahsare guide` prints it); the full language is in [SPECIFICATION.md](SPECIFICATION.md). Every `ahsare` example on this page is run by the test suite and prints what it says.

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
- **Integer `/` truncates toward zero** and `%` keeps the sign of the dividend: `-5 / 2` is `-2`, while Python's `-5 // 2` is `-3`. Use `float(a) / b` for a fraction. When you port Python, check negative inputs, or keep the file named `.py`: there `/` and `%` are Python's.
- **`a else b`** gives `b` when `a` fails with a value error: division by zero, a missing key, a bad index, a `raise`. It never hides integer overflow, a limit (1000 calls deep, 10000000 iterations per loop) or a file error: those stop the program.
- **Names are block-scoped.** A name first assigned inside a loop, or on one way of an `if` only, does not exist after it; assign it before the block. A name that both ways of an `if` ... `else` assign can be read after it. In a function written with `def`, a name set in a block lives to the end of the function, as in Python.
- **A function changes the list, map or record it is given** (`xs.push(v)`, `grid[r][c] = v`, `seen[k] = v`), as in Python. So does a `for` loop over a list that changes its element. In an `.ahs` file `b = a` is a value of its own; a file named `.py` shares them, as Python does.
- **Formats and sort keys:** `"{price:.2f}"`, `"{name:<10}{n:>5}"`, `"{id:05}"`; `people by it.age`, `rows by [it.team, -it.score]`.
- **Every function can be called with a dot** (`xs.sorted`, `a.gcd(b)`), and `xs.price.sum` reads a column.
- **`break` and `continue` work as in Python**, in `for` and `while` loops, and `pass` is an empty block.
- **A function reads and updates the script's variables without `global`.** `count += 1` or `seen.push(x)` inside a function changes the script's `count` or `seen`. A plain `count = 0` inside a function makes a local, so `count = count + 1` there is an error that tells you to write `count += 1`.
- **`//` after a value divides and rounds down, as in Python** (`7 // 2` is `3`, `-7 // 2` is `-4`) when what follows reads as the rest of an expression over names the program has. Otherwise it starts a comment, like `#` (`x = 5 // five`), and `check` warns about it. `/` on two Ints cuts toward zero (`-7 / 2` is `-3`).
- **The word `not` covers a whole comparison**, as in Python: `not x in xs`, `not a == b`. The symbol `!` binds only to the value after it.
- **Python's spellings run.** `def`, `True` / `False` / `None`, `range(n)`, f-strings, `lambda`, `class`, default and named arguments, `with open(..)` and the others the quick reference lists are read as what Ahsare has, and a file named `.py` gets Python's results (`7 / 2` is `3.5`). Habits it does not take (braces around a block, `x++`, `null`, JavaScript's `function`) each get a hint that says what to write instead, and an uncaught error names its line.
- **Python's everyday modules are in the binary** (`os`, `pathlib`, `glob`, `shutil`, `subprocess`, `json`, `csv`, `argparse`, `datetime`, `itertools`, `random`, `hashlib`, ..), and `ahsare -c "..."`, `ahsare - <<'EOF'` or `ahsare py - <<'EOF'` (Python's rules) runs a program that is no file. Tuples, sets, shared objects and dict keys are Python's ([DESIGN_V69.md](DESIGN_V69.md), [DESIGN_V71.md](DESIGN_V71.md)). No network, no `sqlite3`.
- **Changes to files can be seen before and undone after.** `ahsare plan f.py` runs a program and touches nothing, `ahsare apply` carries the plan out, `ahsare undo` takes the last run back, `ahsare do <command>` gives `rm`, `git` and any other program the same way back inside the project's folder ([DESIGN_V68.md](DESIGN_V68.md)).
- **A script that failed half-way is gone on with, not begun again.** Mend it and call `ahsare resume f.py` (or `ahsare resume py - <<'EOF'`): commands that ran are not run again and files are not changed twice; it goes on where the mended program first does something else ([DESIGN_V72.md](DESIGN_V72.md)).
- **A wrong number is asked, not hunted with `print`.** `ahsare why f.py` lists the lines, values and conditions that led to the last line of output (`--of "text"`: to the line with that text; after an error: to the error), and touches no file ([DESIGN_V73.md](DESIGN_V73.md)).
- **An uncaught error is a repair instruction.** After the message and the line come `= here:` (the value of every name on the failing line, of the loop variables around it and of the function's parameters), `= called from line N:` (the same for each call that led there) and `= fix:` (what to change, worked out from those values: the closest key the map does have, the valid indexes, the function that ended without `return` when a value is `()`). Read them before adding a `print` and running again. `try` / `except e` takes every kind of error and gives the message only: when a message such as `List index 3 out of bounds` shows up in the output, `ahsare run --caught file.ahs` prints the full report of each error a `try` took.
- **`ahsare check` warns about mistakes that raise no error**: a path without `return` (`missing_return`), a last line that prints a value instead of returning it (`value_not_returned`), `name = value` in a function that read the script's `name` before (`local_hides_script_name`), and a bare call such as `take(parser)` whose result gets printed (`call_result_printed`; write `_ = take(parser)`).
- **Strings sort by code point**, as in Python. JavaScript's `.sort()` compares UTF-16 units, so outside the Basic Multilingual Plane the orders differ: `["😀", "～"].sorted` is `["～", "😀"]`, while JavaScript keeps `😀` first.
- **`json_decode` is approximate for ids and counters.** An integer beyond the 64-bit `Int` becomes an approximate Float and a repeated key keeps its last value. `json_decode_exact` refuses both, and a number that would read as zero, naming the byte. Floats keep their type through `json_encode` and back in every engine.

```ahsare
x = json_decode("1e16")
print(type(x), json_encode(x))
print(json_decode("12345678901234567890"))
print(json_decode_exact("12345678901234567890") else "refused")
print(json_decode_exact('{"id": 1, "id": 2}') else "refused")
# output:
# Float 1e16
# 12345678901234567000
# refused
# refused
```

```ahsare
total = 0
seen = []
fn note(x):
    seen.push(x)
    total += x
for i in 1..100:
    if i % 2 == 0: continue
    if i > 7: break
    note(i)
print(total, seen, 2 ** 10, 1 < total < 20, not 9 in seen)
seen.insert(0, 0)
seen.remove(5)
print(seen, seen.pop(0), seen[0..2], round(2.5), round(3.14159, 2))
# output:
# 16 [1, 3, 5, 7] 1024 true true
# [0, 1, 3, 7] 0 [1, 3] 3 3.14
```

## 2. What you can deliver

| Your access | What you can deliver | What you must not claim |
| :--- | :--- | :--- |
| Chat only | The source and the output you expect from it | That it ran, or that it processed real data |
| A terminal | A program that passes `ahsare verify` on cases whose expected output you did not derive from the program's own output | Success before `verify` exits 0 with `ok: true` |
| MCP only (`ahsare mcp`) | A static check report (`ahsare_check_program`) and the kernel tools | That a program ran: no MCP tool runs programs |

Start by asking which build you talk to: `ahsare version --json` (or the MCP tool `ahsare_capabilities`) gives the version, the git commit, the check report version and the engines available on this machine.

## 3. The loop with a terminal

Write the expected output first, from the task, not from a run. Then one command checks the program, runs every case and compares:

```json
{"cases": [
  {"name": "three", "files": {"n.txt": "3\n"}, "stdout": "1\n4\n9\n"},
  {"name": "negative", "files": {"n.txt": "-1\n"}, "error": "negative input"},
  {"name": "from a file", "files": {"n.txt": "5\n"}, "stdout_file": "expected/five.txt"}
]}
```

```bash
ahsare verify main.ahs --cases cases.json --save-report v1.json
# ... edit main.ahs ...
ahsare verify main.ahs --cases cases.json --since v1.json --save-report v1.json
```

- **Exit 0 exactly when `ok` is `true`.** The JSON record is printed either way, also when the check fails (then no case runs) or the cases file is wrong (then `error` says why).
- Each case runs in a new empty directory holding only its `files`, in its own process, under `timeout_ms` (10000 by default, `--timeout-ms N`). `--engine native` builds once with clang and runs the binary; a program it cannot compile gets `build_failed` with the reason.
- A case's `status` is `passed`, `wrong_stdout` (with the first differing `line`, `expected` and `actual`), `nonzero_exit`, `missing_error`, `wrong_error`, `unexpected_stderr`, `timeout`, `expected_unreadable`, `setup_failed` or `build_failed`. `\r\n` is read as `\n` on both sides.
- `source_id` names the program text that was checked (every imported file included); `execution_id` adds the build, engine, platform and cases. A result with another `execution_id` is not evidence for this run.
- `--since` prints only `changed` cases with details, the names of cases that `still_failing` the same way, and the `still_passing` count.

On a build without `verify`, chain the steps so that any failure stops the chain, and read the exit status:

```bash
ahsare check main.ahs --json --save-report r.json > check.json &&
ahsare run main.ahs --no-return-value > actual.txt &&
cmp expected.txt actual.txt
```

`ahsare check --json` is the static part alone, and the loop to use while the program does not compile yet:

- A failing check exits non-zero and still prints a full report. A missing file prints no report at all, so empty stdout is never a clean report.
- `ok: true` means the static check found no error. It does not mean the program is correct, and `executed` is always `false`: nothing ran yet.
- `complete: false` or `truncated: true` means some errors were not looked for or not listed. Fix what is listed and check again.
- Warnings (`severity: "warning"`) never fail the check; read them anyway.
- `native_build` is only analysed with `--native`.
- `report_id` names the findings (two sources with the same diagnostics share it); `source_id` names the source.

`--since` prints only the change since a **full** report (`kind: "snapshot"`). Keep full reports with `--save-report`, which replaces the file atomically and refuses to overwrite a baseline another run changed after it was read; a diff (`kind: "diff"`), another file's report or an older report version is refused.

| Field | Meaning |
| :--- | :--- |
| `new` | Not in the old report, which had checked that phase completely: you introduced it |
| `first_seen` | Not in the old report, but the old report was cut short and may have missed it |
| `closed` | Gone, and the new report checked its phase completely |
| `unknown` | Gone from the list, but the new report did not recheck its phase: not fixed |
| `ambiguous` | The same error repeated in one function changed count: only `before` and `after` are given, and none of its copies is counted as new, closed or unchanged. Read the lines in the full report |
| `source_changed` | Whether the source differs from the old report's (`source_id`) |

### Deduplication rules from examples

`ahsare rule dedup examples.json` takes a few examples of a repeated-event rule (`{"operation": "deduplicate", "key": "event_id", "clock": "event_time_ms", "window_ms": 100, "examples": [{"input": [0, 40, 160], "output": [0, 160]}]}`, where `40` is an event of key `a` and `"B@40"` one of key `B`). It answers with one question per decision the examples leave open, each a short input and what every choice outputs, and a `draft_decision`. Put the user's answers in the draft (`boundary`, `anchor`, `scope`, `late_event`) and run `--decision decision.json --emit rule`: `rule/dedup.ahs`, `rule/cases.json` and `rule/EXPLANATION.md` come from that one decision, and `ahsare verify rule/dedup.ahs --cases rule/cases.json` must pass. Never fill a decision the user did not make: leave it `"unresolved"`.

### Contract lines and `ahsare test`

State what each function needs and gives back at its head; then the language checks your program for you, also on input you did not think of:

```ahsare
fn average(xs: List) -> Float:
    requires len(xs) > 0
    ensures result >= min(xs) and result <= max(xs)
    example average([1, 2, 6]) == 3.0
    return float(xs.sum) / len(xs)

average([2, 4])
# output:
# 3
```

```bash
ahsare test main.ahs            # or --json: one record, exit 0 exactly when nothing failed
```

- `Requirement not met` names the function, the condition and the values, and marks the **call**: fix the caller. `Guarantee broken` marks the `return`: fix the function. Neither is taken by `try` or `else`, so do not try to handle them.
- `ahsare test` evaluates every `example` line and then calls each function that has contract lines with made-up input its `requires` lines allow. A failure is printed as a call you can paste (`average([])`) with the error it gives. When the input is one the function should never get, add the `requires` line that says so; when it is fair input, fix the body.
- Give parameters a type (`xs: List`, `n: Int`, `s: String`): untyped parameters are only tested when the program itself calls the function with literals. Functions with `uses`, and functions that take a record, are skipped, and the report says so.
- A line is evaluated on every call. `requires xs == xs.sorted` or `ensures len(xs where it < v) == result` walks the whole list each time; on a function that is called in a loop over large input this decides the running time (a binary search becomes a linear one). Keep such lines while you test, then drop them or run with `--no-contracts`; keep the cheap ones (`result >= 0 and result <= len(xs)`).
- "300 calls, no counterexample" is evidence, not proof. It does not replace the expected output of the task: use `ahsare verify` for that.

### `ahsare prove`: a line settled for every input

```bash
ahsare prove main.ahs           # or --json; exit 0 exactly when nothing failed (--strict: and nothing is open)
```

```text
function  proved  clamp: for every Int x, lo, hi that meets `requires`
                  ensures result >= lo and result <= hi  (line 3)
                  no such input stops it with an error
function  FAILED  bad_abs: counterexample bad_abs(-4)
                  Guarantee broken: `bad_abs` ensures result >= 0 (line 11); here result = -1 (line 14)
```

- `proved` holds for every input of the declared types that meets the `requires` lines. Such a line needs no more of your attention, and `ahsare run` no longer checks it.
- `FAILED` comes with a call that was run and broke the line: paste it, fix the function, prove again.
- `open` means neither: the report says which line is open and why. Type the parameters (`n: Int`, `flag: Bool`, `xs: List[Int]`); lines about text, Floats, maps and records stay open, and so do most products of two unknown numbers.
- `no such input stops it with an error` is a second claim: no index, division, `pop` or call in the function can fail. `(unless a number leaves 64 bits)` is added when that could not be ruled out. The size limits of the language (call depth, loop passes, list and text sizes) are not part of either claim.
- A line after a loop often stays open until the loop says what it keeps. Put that at the head of the loop body:

```ahsare
fn sum_to(n: Int) -> Int:
    requires n >= 0
    ensures result * 2 == n * (n + 1)
    total = 0
    for i in 0..n:
        invariant total * 2 == i * (i + 1)
        total += i + 1
    return total

sum_to(4)
# output:
# 10
```

`invariant cond` must hold at the start of every pass and where the loop ends; `decreases amount` names a whole number that is 0 or more and smaller on every pass, which is the reason a `while` loop ends. Both are checked when the program runs (`Invariant broken`, `Loop does not get closer to its end`) and proved by `ahsare prove`. Simple facts are found without a line: a counter stays in its range, a count stays at or below the number of elements passed, a list keeps its length or grows with the counter. A `while` loop whose condition compares two amounts (`lo < hi`, `n >= 10`, `b != 0`, `len(xs) > 0`) needs no `decreases` line when that difference gets smaller every pass: the report says ``the `while` loop on line 6 ends: `hi - lo` is 0 or more and smaller after every pass``.

### Lines about every element

A line may speak of all elements of a list of whole numbers. There is nothing new to learn: write the expression you would compute.

```ahsare
fn index_of(xs: List[Int], target: Int) -> Int:
    ensures result >= -1 and result < len(xs)
    ensures result == -1 or xs[result] == target
    ensures result != -1 or all([x != target for x in xs])
    for i in 0..len(xs):
        invariant all([xs[j] != target for j in 0..i])
        if xs[i] == target:
            return i
    return -1

index_of([4, 5, 6], 6)
# output:
# 2
```

- `all([cond for x in xs])` and `all([cond for j in a..b])` say `cond` of every element or position; `any([..])` says it of at least one; `xs == xs.sorted` says the list is in ascending order. They are proved in `requires`, `ensures` and `invariant` lines.
- A `for x in xs:` loop that returns or breaks on `if cond:` needs no loop line: that none of the elements passed met `cond` is found by `ahsare prove` itself, so `ensures result == any([x == t for x in xs])` is proved for the plain search.
- Any other loop says what holds of the part already passed, in terms of a counter: `for i in 0..len(xs)` and `invariant all([xs[j] != target for j in 0..i])`.
- A binary search takes `requires xs == xs.sorted` and one line per side: `invariant all([xs[j] < target for j in 0..lo])` and `invariant all([xs[j] > target for j in hi..len(xs)])`.
- A function that builds a list says what each element is: `invariant all([out[j] == 2 * j for j in 0..len(out)])`. From that, `ensures result == result.sorted` is proved without more.
- `a.sorted == b.sorted` says two lists hold the same elements, each as many times. A sort says both halves of what it does, `ensures xs == xs.sorted` and `ensures xs.sorted == old(xs).sorted` (or `result.sorted == xs.sorted` for a sorted copy), and an insertion sort that swaps neighbours is proved whole. That a loop keeps the elements is found by `ahsare prove` itself when the loop changes the list only by storing at an index (swaps); stores, `push`, `pop`, `sort` and `copy` outside loops are followed too. A store that overwrites an element gets its counterexample.
- The line itself must be readable everywhere: `all([xs[j] <= xs[j + 1] for j in 0..len(xs)])` reads one past the end and is reported as `FAILED`; the range is `0..len(xs) - 1`.
- A proved line is not checked when the program runs. An open one is, and it walks the list on every call or pass: get these lines proved, or leave them out of hot code.

### `ahsare prove --faults`: do the lines say enough?

```bash
ahsare prove main.ahs --faults
```

```text
function  proved  count_positive: for every List[Int] xs
                  ensures result >= 0 and result <= len(xs)  (line 2)
                  no such input stops it with an error
                  faults: 3 of 6 planted faults are noticed by a line; these are not:
                    line 5, `>` became `>=`: then count_positive([0]) returns 1, not 0
                    line 5, `0` became `1`: then count_positive([1]) returns 0, not 1
                    line 6, the statement was left out: then count_positive([1]) returns 0, not 1
```

- `ahsare prove main.ahs --fix` does the same and writes the `example` line for each unnoticed fault into the file (under `add: example ...` the report names the line without writing it). Read what it added: a line states what the function does today, so a wrong function gets its wrong answer written down.
- Every proved function is changed in small ways, one at a time, and proved again. A change after which every line is still proved shows that the lines allow a wrong function; the call printed with it was run on both bodies.
- Close the ones that matter: write the call as an `example` line (`example count_positive([0]) == 0`), or the `ensures` line that tells the two apart. An `example` line counts as noticing.
- `no call tried gives another result` usually means the change makes the same function. Leave it.
- ``but no input meets the `requires` lines together`` under a proved function means its `requires` lines contradict each other and the proof is about no call at all.

`ahsare skill language` prints this working order with reference tables; `ahsare skill --install <dir>` writes it as a skill folder.

## 4. Engines

- `ahsare run` (interpreter) runs every program. Loops and functions that run often become machine code inside the interpreter, with no C compiler needed; output and error reports are the same (`AHSARE_JIT=0` turns it off).
- `ahsare run --jit` compiles integer and boolean programs and falls back to the interpreter for the rest; `--require-jit` fails instead.
- `ahsare build main.ahs -o app` needs `clang`. It does not support secrets, table built-ins, tensors, `view`, `route`, `tool(...)` calls or Python's file and command-line built-ins (`open`, `sys.argv`, `input()`).
- `ahsare run` builds a program that runs for a while in the background and answers from the built program on later runs; the output is the same and an error is the interpreter's report. `--interp` (or `AHSARE_NATIVE=0`) keeps a run on the interpreter.

All engines print the same output and stop at the same limits with the same messages. A program with contract lines runs on the interpreter (also under `--jit`, unless `ahsare prove` proved every line) and builds through the dynamic C runtime, with the same contract messages. A browser build runs the interpreter and the checker as WebAssembly (`scripts/build_web.sh`); it has no files, imports or native builds.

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

- `ahsare_context` returns [compact text](FUNCTION_CONTEXT.md). Send `{"id":"F82"}` for a rule marked `# @id F82`, add `"impact":true` for callers or supply `test` and `new` for a preview.

Check the JSON-RPC `error` first, then `result.isError` (the call itself failed), then the report's `ok`. A report with errors is a successful call. The capabilities and program check tools also return their JSON as `structuredContent`, so you never need to parse the text.

For projects with [exclusions](NEVER.md), use `ahsare never check` before editing, `never gaps @id:ID` to inspect missing decisions, and `never probe @id:ID INPUTS` to explain a result. Review proposals with the owner. Never relax rules to make a change pass.

Use [fill](FILL.md) to preview a unique completion. `ahsare fill @id:NEW --from @id:OLD` reuses a supported decision locally and proves equality. For two boundaries use `--range`. Apply only an approved expression with the same arguments and `--apply REV` from its preview. Run the project tests after writing.

With examples and no helper, [infer a new rule](INFER.md) using `ahsare choices @id:SHIP --infer --table 'total;299=>false;300=>true'`. Use `infer:true` with `choices` in MCP. Keep all examples on follow-up requests. An `ask` line needs a real decision. Check the completed program.

Use [draft choices](CHOICES.md) with `ahsare choices @id:SHIP` or `ahsare_context` with `{"id":"SHIP","choices":"list"}` for one Boolean `return ?`. Resolve an `ask` line from known requirements before selecting. Add `--case 'total=300=>true'` to narrow the list and `--schema` for a string enum. Check the completed program.

For a [caller policy](CALLER_CHECKS.md), preview with `--caller @id:REG same` and use the revision from that preview on apply. Use `memory test` to replay saved counterexamples.

When changing an Ahsare threshold, [state the intended change](PRESERVE.md) with `--preserve` on both preview and apply. A counterexample or an unsupported proof stops the write.

## 6. A first task

Task 26 of the token benchmark (`bench/tokens/tasks/26-safe-divide`) asks for `10/2`, `5/0` and `9/3`, printing an error for the division by zero and carrying on:

```ahsare
for a, b in [[10,2],[5,0],[9,3]]: "{a} / {b} = {a / b else "error: division by zero"}"
# output:
# 10 / 2 = 5
# 5 / 0 = error: division by zero
# 9 / 3 = 3
```

With `{"cases": [{"name": "task", "stdout": "10 / 2 = 5\n5 / 0 = error: division by zero\n9 / 3 = 3\n"}]}`, only after `ahsare verify` exits 0 answer the user with what happened: two results (5 and 3), and one division that could not be computed. Do not report the three matching lines as three successful divisions.
