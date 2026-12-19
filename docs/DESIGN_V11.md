# Ahsare 0.4, eleventh round: an error that says what to change

> **Türkçe özet:** Bu tur hatalarla ilgili. Yapay zekâ bir hatayı gördüğünde genellikle araya `print` koyup programı yeniden çalıştırır, çünkü hata yalnızca satırı söyler. Bu turdan sonra yakalanmayan her hata, iletisinin ve satırının ardından üç şey daha yazar.
> - **`= here:`** hata veren satırdaki her adın, onu saran döngü değişkenlerinin ve işlevin parametrelerinin o andaki değeri.
> - **`= called from line N:`** oraya götüren her çağrı için aynısı: çağrı satırı ve o satırdaki değerler.
> - **`= fix:`** bu değerlerden ve program metninden çıkarılan onarım satırı: sözlükte gerçekten var olan en yakın anahtar, listenin geçerli sıra numaraları, modelin alanları, değer `()` ise `return` yazmadan biten işlev.
> - **Hata vermeyen dört yanlış için uyarı** (`ahsare check`): bir yolda değer döndürüp başka yolda sonuna varan işlev, son satırı değer olan ama `return` yazmayan işlev, işlev içinde betiğin değişkenini değiştirdiğini sanan düz atama, sonucu yanlışlıkla yazdırılan çağrı.
> - **`ahsare run --caught`:** `dene` bloğunun yuttuğu çalışma hatalarını da aynı raporla gösterir.
> - **Eski programlar değişmedi.** Hata iletisinin kendisi (programın `yakala e` ile gördüğü metin) aynı; yalnız yakalanmayan hatanın ekrana yazılan raporu uzadı. `AHSARE_PLAIN_ERRORS=1` eski biçimi verir; iki sürüm bu kipte 20.717 programda karşılaştırıldı.
> - **Ölçüm (dürüstçe).** On sekiz yapay zekâ oturumuyla, zor görevlerde, Python'a ve eski sürüme karşı denendi. Üç kolun hepsi bütün görevleri doğru çözdü; yani bu deneme de doğrulukta fark göstermedi. Dört hatalı programı onarmada Python oturumları ortalama 6, eski Ahsare 14,3, yeni Ahsare 12,3 araç adımı kullandı. Ayrıntı "Measurements" başlığında.

Not released yet: in `main` after 0.4.0-alpha.8.

## Why

When a program a model wrote stops with an error, the model's next move is usually not a fix. It adds a `print`, runs again, reads, and then fixes: the message names a line, and the line alone does not say which of its values was wrong or which call brought it there. Python's traceback has the calls and no values; Ahsare had the line and neither.

The interpreter knows all of it at the moment the error happens. This round makes it say so, in the place the model already reads, and adds warnings for four mistakes that never produce an error message at all.

## What changed

### The report of an uncaught error

```ahsare
xs = [1, 2, 3]
fn pick(i):
    return xs[i]
total = 0
for k in 0..3:
    total += pick(k)
print(total)
# output:
# 6
```

With `0..5` in place of `0..3`, the run used to end with the first five lines below. Now it prints all eight:

```text
error: List index 3 out of bounds (len=3)
  --> main.ahs:3
   |
 3 |     return xs[i]
   | ^^^
   = here, in `pick`: xs = [1, 2, 3], i = 3
   = called from line 6: `total += pick(k)`, where k = 3
   = fix: `xs` has 3 items, so its indexes are 0 to 2 (`[-1]` is the last); `i` was 3, one past the end. A loop over the indexes is `for i in 0..xs.len`, and the last one is `[2]`
```

- **`here`** lists the names the failing line reads or changes, then the variables of the `for` loops around it, then the parameters of its function that the line does not name. Each with the value it held when the error left the statement. A comprehension shows the element it failed on.
- **`called from`** is one line per call on the way: the calling line and its values. Deep recursion keeps the four innermost calls and the outermost one and counts the rest.
- **`fix`** is computed, not looked up from the message alone:

| error | what the line says |
| --- | --- |
| index out of bounds (list or text) | which name is the list, how many items it has, the valid indexes, which name was the index; an empty list and an index equal to the length get their own wording |
| key not found | which map, the key it has that differs only in case or spaces or by one or two characters, its keys (up to eight) |
| no such field | the model's line and its fields, the closest one |
| `()` in arithmetic or a comparison | which name is `()`, the line that set it, and the function that can end without `return`; followed through the calling lines when the `()` came in as an argument |
| text and a number | when the text reads as a number: `int(name)`; the generic hint ("turn the number into text") is left out because the values contradict it |
| division by zero | which name is 0, or which list is empty |
| `int("x7")` | the characters that are no part of a number, or `float` for a fraction |
| wrong number of arguments | the declaration line and its parameters |
| unknown name | the closest name that does exist there, and the line that sets it |
| map key that is no text | `m[str(k)]` |
| call depth, loop limit | what to compare in the values above |

- Values are written as a program writes them (`"5"` is text, `5` a number, `()` no value). A long list, map or text is cut and says its length. A `secret` shows as `<secret>`, also inside a list or record.
- A line of an imported file is named with its file (`called from geo.ahs:12`).
- The error's message is not touched: `except e` receives what it received before, and `ahsare verify` matches the same text. Only the printed report of an uncaught error grows. `AHSARE_PLAIN_ERRORS=1` prints the old report.
- `ahsare check` (text mode) uses the same report when the script's own statements fail, and now prints the line.

### Errors a `try` took

`try` / `except e` takes every kind of error and hands over the message alone. A handler written for the program's own `raise` therefore also swallows a bad index in the code it wraps, and the program prints a strange message or a wrong result instead of stopping.

```text
$ ahsare run --caught main.ahs
caught by `try`: List index 3 out of bounds (len=3)
  --> main.ahs:2
   |
 2 |     return xs[i] * 2
   | ^^^
   = here, in `item`: xs = [1, 2, 3], i = 3
   = fix: ...
```

With `--caught` the run keeps the runtime errors a `try` block took (not those the program raised with `raise`, and not those `a else b` recovers from) and prints their reports on stderr after the program's output: at most twelve, the rest counted. Output and exit status are those of a run without the flag.

### Warnings for mistakes that raise no error

`ahsare check` lists them (`--json`: `severity: "warning"`; text mode: `warning:` lines after the result). They never fail a check.

| kind | the mistake |
| --- | --- |
| `missing_return` | a function returns a value on one path and can reach its end on another. There a call gives `()`, and the error comes later, somewhere else |
| `value_not_returned` | a function with no `return value` whose call is used as a value; when its last line is a value, the warning says that the line prints instead of returning |
| `local_hides_script_name` | `best = v` in a function that read the script's `best` before: the assignment makes a local and the script's variable keeps its value |
| `call_result_printed` | a line that is only a call of a function which returns a value and changes what it is given (`take(parser)`): a line that is only a value prints it, so the result lands in the output. `_ = take(parser)` calls without printing |

The last one was found the hard way: the reference solution of this round's own trial printed stray tokens until the calls were written `_ = take(p)`.

### What an agent reads

`ahsare guide` gained a section "Reading an error" and the `check` line names the warnings. [AGENT_GUIDE.md](AGENT_GUIDE.md) says the same in two points. `.chars`, `word[i]` and `word[a..b]` are now in the one-page reference.

## How it works

- The resolver (`resolve.rs`) keeps, per source line and per body, the names the line mentions and where each lives (a place in the frame, or a script-level name), plus the `for` variables around the line. A line can hold code of two bodies (`a else b` runs `a` in a function of its own), so every entry carries its body's number and an error reads only the entries of the body it is in.
- When a statement fails, the interpreter already recorded its line (`note_fault`). At the same moment it now copies the values of that line's names and the first places of the frame (the parameters) into a buffer of the thread (`fault.rs`). Copying a list or a map copies a pointer. Each body the error passes on its way out adds one entry; a handler that takes the error empties the buffer.
- Nothing is put into words until an error has stopped the program. Then `repair.rs` parses the source once more for the declarations a `fix` line quotes.
- A program that raises no error never reaches any of this. The instruction-list loop (`vm.rs`) calls one cold function with three small arguments where it called `note_fault` before.

## Old programs

- No program changes what it prints on stdout, its exit status, or the message an error carries. The report of an uncaught error (stderr) gains lines; a generic `help` line is left out only when a `fix` line computed from the values replaces it.
- `ahsare check` in text mode prints warnings it did not print before, and the line of a failing script statement.
- New in the Rust API: `ProgramRun::fault` and `ProgramRun::caught`, `SourceBundle::format_repair`, `last_fault()`, `warnings()`, `set_caught_reported()`.

## Engines

The interpreter records and reports. A native binary (`ahsare build`) and the JIT print the message and the line as before. The browser build gets `ProgramRun::fault`; its page does not show it yet.

## Measurements

### Old against new

The build of `main` before this change (`ccefc31`) against this one with `AHSARE_PLAIN_ERRORS=1`: same program, same stdout, same stderr, same exit status expected.

| programs | count | result |
| --- | --- | --- |
| every `.ahs` file of the repository | 81 | 0 different |
| random programs (the generator of `docs/DESIGN_V6.md`, seeds 70000 to 71999) | 2000 | 2000 identical (822 end in a runtime error, 607 in a checker error) |
| programs written for the instruction-list paths (`docs/DESIGN_V9.md`) | 3708 | 0 different (5 pass the 20 s limit on both) |
| programs that sit on the limits (nesting, calls, loop passes) | 14928 | 0 different |

A second pass ran the 2000 random programs without the variable set and checked that the new report is the old one plus lines that start with `= here`, `= called from`, `= fix` (or without a `= help` line): 1246 reports gained lines, 752 are unchanged, none differs in any other way (2 run out of memory on both builds and were left out).

### Speed of programs that raise no error

Instructions executed, counted with `valgrind --tool=callgrind` (wall time moves by several percent between two builds of the same source on this machine, see below):

| program | instructions before | after | after / before | wall time before, ms | after, ms |
| --- | --- | --- | --- | --- | --- |
| bubble | 2064.3 M | 2028.2 M | 0.983 | 141 | 132 |
| calls | 1207.8 M | 1186.8 M | 0.983 | 84 | 81 |
| collatz | 4617.3 M | 4541.6 M | 0.984 | 393 | 389 |
| fib | 1316.9 M | 1287.3 M | 0.978 | 88 | 85 |
| mandel | 1249.7 M | 1226.2 M | 0.981 | 88 | 88 |
| matmul | 1199.3 M | 1187.3 M | 0.990 | 89 | 89 |
| records | 887.7 M | 887.7 M | 1.000 | 73 | 78 |
| sieve | 3307.9 M | 3294.5 M | 0.996 | 540 | 533 |
| strings | 1113.9 M | 1114.7 M | 1.001 | 97 | 96 |
| sumloop | 2030.7 M | 1994.7 M | 0.982 | 134 | 129 |
| wordcount | 958.7 M | 947.9 M | 0.989 | 90 | 96 |

Wall time is the median of 21 runs. No program executes more than 0.1% more instructions than before. Eight execute 1% to 2% fewer although nothing in their paths was changed on purpose; why the compiler now builds the loop slightly shorter was not looked into. The eleven wall times add up to 1817 ms before and 1796 ms after; `records` and `wordcount` are 7% slower and `bubble` 6% faster with the same instruction counts, which is the build-to-build spread described next.

A finding of this round, for whoever measures next: two builds of the **same source** made in two directories differed by up to 8% on single loop programs (mandel 102 ms and 94 ms, calls 84 and 77, wordcount 92 and 99), in both directions. The number of executed instructions was the same. So a difference of a few percent on one loop program between two builds says nothing by itself; the instruction count, or the eleven programs together, does. (The first version of this round's hook passed five arguments from the instruction-list loop and did cost 9 instructions per call of a function; the three-argument form costs none.)

### Trial with model sessions

Eighteen sessions of one model (Claude Opus), each in a fresh workspace with one task, four visible cases with expected output, and 18 hidden cases it never saw. Three arms: **P** Python 3; **B** Ahsare `main` before this round with its reference page; **A** this build with its reference page. The Ahsare arms were told not to use any other language. Three problems (an order ledger with stock, discounts and cancellation; a calculator language with functions, lazy `if` and seven kinds of error line; a room booking system with clashes, moves and free stretches), each used twice:

- **write**: the task text only;
- **repair**: a 115 to 290 line program with four planted faults (a lookup before its check, an index one past the end, a path without `return`, and one wrong computation that raises no error), the same four in the Python and the Ahsare program.

| | Python | Ahsare before | Ahsare with repair lines |
| --- | --- | --- | --- |
| repair: programs fully correct on the hidden cases | 3 of 3 | 3 of 3 | 3 of 3 |
| repair: tool calls per session (depot, calc, rooms) | 5, 6, 7 | 10, 16, 17 | 10, 16, 11 |
| repair: mean tool calls | 6.0 | 14.3 | 12.3 |
| write: programs fully correct on the hidden cases | 3 of 3 | 3 of 3 | 3 of 3 |
| write: tool calls per session (depot, calc, rooms) | 4, 7, 11 | 7, 8, 6 | 6, 16, 16 |
| write: mean tool calls | 7.3 | 7.0 | 12.7 |
| mean tokens per session | 153,500 | 159,300 | 161,800 |

What this says, plainly:

- **No difference in correctness.** All eighteen programs passed all hidden cases. As in the tenth round, the tasks did not separate the arms: this model repairs four faults in a 250-line program by reading it, whatever the error says. Every repair session had a fully correct program after its first round of edits, in all three arms.
- **Python needed about half the steps of Ahsare on the repair tasks** (6 against 12 to 14). The repair lines did not close that gap. With three tasks per arm, 12.3 against 14.3 is inside the noise: two of the three task pairs took exactly the same number of steps.
- **The higher step count of arm A on the write tasks is not a cost of the feature.** Two sessions chose to stress-test speed and rewrote a working solution (one of them after `run --caught` showed that its `try` had swallowed "Maximum call depth exceeded": the calculator's recursion sat on Ahsare's limit of 1000 nested calls, which the session then removed by keeping its own stack). The hidden cases did not test that depth, so the extra work earned nothing in the score.
- What the trial did show is use, not gain: every session of arm A ran `ahsare check` and got no false warning on its final program; one session used `--caught` and found a real fault with it.

A trial that could separate the arms needs programs too large to repair by reading (thousands of lines), or a weaker model, or a budget of steps small enough to bind. None of these was run.

Files of the trial (tasks, references in both languages, the planted faults, briefs, results) are kept outside the repository.

## Not done

- Column-exact marks under the failing expression (the `^^^` still stands under column 1).
- The same report in native binaries and the JIT.
- A JSON form of the report for tools (`ahsare verify` carries the text in `stderr`).
- Error kinds for `except` (catch your own `raise` and let a bad index through): `--caught` shows what a handler took, it does not stop the handler from taking it.
- The values at the handler's own line for `--caught` (it shows the failing body's values).
- Turkish wording of the report (keywords are bilingual, messages are English, as before).
