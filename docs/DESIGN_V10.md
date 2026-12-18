# Ahsare 0.4, tenth round: a function says what it needs, and the language looks for the input that breaks it

> **Türkçe özet:** Bu tur hız değil, dilin kendisi. Yapay zekânın yazdığı kodda asıl soru şudur: bu işlev gerçekten söylediğini yapıyor mu? Şimdiye kadar bunun cevabı ayrı bir test dosyasıydı. Bu turdan sonra cevap işlevin kendi başında durur ve dil onu denetler.
> - **Koşul satırları.** Bir işlevin başına `gerektirir koşul` (`requires`: çağıran neyi vermek zorunda) ve `sağlar koşul` (`ensures`: işlev neyi geri vermek zorunda; `sonuç` dönen değer, `eski(x)` girişteki değer) yazılır. Tutmayan satır programı durdurur; ileti işlevi, satırı ve o andaki değerleri söyler. `dene` ve `else` bu hatayı yutmaz.
> - **Kimin hatası olduğu belli.** `gerektirir` tutmadıysa hata çağıranındır ve çağrı satırı gösterilir; `sağlar` tutmadıysa hata işlevindir ve dönüş satırı gösterilir.
> - **Çalıştırmadan yakalama.** Değerleri açık yazılmış bir çağrı (`çek(120, 500)`) koşulu bozuyorsa `ahsare check` bunu program çalışmadan söyler.
> - **`örnek` satırları.** `örnek kare(3) == 9` işlevin başında durur; bilinen bir cevabı kaydeder.
> - **`ahsare test`.** Ayrı test dosyası yazmadan: örnek satırlarını çalıştırır, sonra koşulu olan her işlev için koşulu bozan girdiyi arar ve bulduğunu yapıştırılabilir bir çağrı olarak yazar: `ortanca([])`. Aynı tohum aynı çağrıları yapar.
> - **Eski programlar değişmedi.** Beş yeni kelime ayrılmış kelime değil; ad olarak kullanan programlar aynı çalışır. Yeni kelimeleri ad olarak kullanan 7.440 program eski ve yeni sürümde karşılaştırıldı.
> - Bu fikirlerin hiçbiri tek başına yeni değil (Eiffel, D, Dafny; Python'da Hypothesis). Yeni olan, ek kütüphane ve ayrı dosya olmadan dilin ve komutlarının içinde, yapay zekânın okuyacağı iletilerle bir arada durmaları.
> - **Ölçüm (dürüstçe).** On iki yapay zekâ oturumuyla denendi: koşul satırı olan ve olmayan kolun ikisi de bütün görevleri doğru çözdü, adım sayısı aynı kaldı. Yani bu deneme koşul satırlarının yapay zekâyı daha doğru yaptığını göstermedi. Gösterdiği: `ahsare test` üç hatalı programın üçünde hatalı işlevi ilk çalıştırmada adıyla buldu; diğer kol aynı hatayı Python'da ikiz program yazıp karşılaştırarak buldu. Ayrıntı "Measurements" başlığında.

Not released yet: in `main` after 0.4.0-alpha.8.

## Why

Rounds five to nine removed what a model trips over and made loops fast. Neither is a reason to pick a language. The question of this round is the one a person has when a model hands over a program: **does each function do what it says?** Today the answer lives outside the function, in a test file somebody has to write, keep and run, and in a review somebody has to do.

Three things are different when a model writes the code:

1. **A model writes the statement of intent as cheaply as the body.** A person skips "the result is sorted and has the same length"; a model writes it in one line if the language has a place for it.
2. **A model fixes what an error message names.** "index out of range at line 20" starts a search. "`withdraw` requires amount <= balance; here amount = 500, balance = 120, called from line 12" is the fix.
3. **A model cannot be trusted to have tried the awkward input.** Its own tests cover the cases it thought of, which are the cases its code already handles.

So the round adds one place for the statement of intent (contract lines at the head of a function), makes a broken one read as a repair instruction, and adds a command that goes looking for the input the author did not think of.

None of the parts is new. Contract lines are Eiffel's (1986) and are in D, Ada 2012, Dafny and others; searching for a counterexample is QuickCheck's idea, and Python has both as libraries (`icontract`, Hypothesis, CrossHair). What this round does is put them in the language and its own commands, with no library and no second file, checked on every engine with the same message, and reported in the JSON forms an agent already reads.

## What changed

### Contract lines

```ahsare
fn withdraw(balance: Int, amount: Int) -> Int:
    requires amount > 0
    requires amount <= balance
    ensures result == balance - amount
    return balance - amount

fn add_all(xs, extra):
    ensures len(xs) == old(len(xs)) + len(extra)
    for v in extra:
        xs.push(v)

print(withdraw(120, 20))
items = [1]
add_all(items, [2, 3])
print(items)
# output:
# 100
# [1, 2, 3]
```

- `requires cond` (`gerektirir`) must hold on entry; `ensures cond` (`sağlar`) must hold on every way out. In an `ensures` line `result` (`sonuç`) is the returned value and `old(expr)` (`eski`) is the value `expr` had on entry.
- The lines stand at the head of a block function's body, one condition per line. A method of a model may carry them too.
- A line that does not hold stops the program:

```text
error: Requirement not met: `withdraw` requires amount <= balance (line 3); here amount = 500, balance = 120
  --> bank.ahs:12
   |
12 |         print(withdraw(left, 500))
   = help: the call on the marked line passes a value the function does not accept: fix the call, or test the value before it. No `try` and no `else` takes this error
```

  The message has the function, the condition as written, the line it is written on and the value of every name the condition reads (at most six, long values cut). The marked line is the **call** for a requirement and the **`return`** for a guarantee, so the diagnostic says whose mistake it is.
- **`try` and `a else b` do not take it.** A broken contract is a mistake in the program. If it could be caught, `x = f(y) else 0` would turn every such mistake into a silent zero, which is the failure this round is against. A function that wants to refuse input in a way its caller can handle still has `raise`.

### Examples in the function

```ahsare
fn slug(title: String) -> String:
    ensures not result.contains(" ")
    example slug("Hello World") == "hello-world"
    example slug("  a  b ") == "a-b"
    return title.trim.lower.split.join("-")

slug("Tenth Round")
# output:
# tenth-round
```

`example cond` (`örnek`) records a known answer where the function is. A normal run skips it; `ahsare test` evaluates it and, when a comparison does not hold, prints both sides. An `example` line may also stand at the top level of a file.

### Caught before the program runs

A call whose arguments are all written out is decided by `ahsare check` (and by `run` and `build`, which check first), when the function has no `uses` clause and its `requires` lines read only its parameters and call only built-in functions:

```ahsare-reject
# contract
fn withdraw(balance: Int, amount: Int) -> Int:
    requires amount <= balance
    return balance - amount

print("start")
print(withdraw(120, 500))
```

Nothing is printed, not even `start`. `check --json` reports it with `kind: "contract"`, the line of the call and the same message a run would give. Every other call is checked when it runs. This is evaluation of the written call, not a proof about the program: `withdraw(a, b)` with names is not decided here.

### `ahsare test`: the input the author did not think of

```text
$ ahsare test stats.ahs
example   ok      clamp(5, 0, 3) == 3  (line 4)
example   ok      median([3, 1, 2]) == 2  (line 14)
function  ok      clamp: 300 calls, no counterexample (195 made-up inputs did not meet `requires`)
function  FAILED  median: counterexample median([])
                  List index -1 out of bounds (len=0) (line 20)
                  nothing in `median` rules this input out: add a `requires` line, or handle the input
function  FAILED  bad_abs: counterexample bad_abs(-8)
                  Guarantee broken: `bad_abs` ensures result >= 0 (line 40); here result = -8 (line 42)
2 failed, 3 passed, 0 skipped
```

- The program is started without output (top-level statements run once, `main` is not called), the `example` lines are evaluated, and then every function with a `requires` or `ensures` line is called with made-up input.
- **Where input comes from.** The parameter types (`Int`, `Float`, `Bool`, `String`, `List`, `Map`) and the literal arguments the program itself passes to the function in calls and `example` lines. Edge values go first (0, 1, -1 and a few larger numbers, the empty text, a space, text with separators and with non-ASCII letters, the empty list, one element, a repeat, unsorted order, the empty map), then random values and small changes of inputs that were accepted, from a seeded generator. Made-up numbers stay within a million either way.
- **What a `requires` line does here.** It is the filter: an input that does not meet it is not called, and the count is shown. The stricter the lines, the fewer false alarms; a function with none is told so when it breaks (`nothing in median rules this input out`).
- **What counts as broken.** An `ensures` line that does not hold (`kind: "guarantee"`); a `requires` line of another function the call reaches (`"requirement"`: this function passes on something it should not); a runtime error on allowed input (`"error"`). A function's own `raise` is an answer and is counted, not reported.
- **Smaller is better.** A found input is cut down (shorter lists and texts, numbers toward zero) while it still fails, so the report shows `median([])` and not a list of forty numbers.
- **It ends.** A call has a step budget (function entries and loop passes; 200000 by default) on top of the language's limits. A call that passes it is "too large for a test" and left out; a function none of whose calls ended is reported, with the hint that a path may not reach a `return`.
- **It says what it did not test.** A function is skipped with the reason: a `uses` clause (the test never touches files), a record, quantity or secret parameter, a parameter with no type and no call to learn one from (`annotate it (a: Int)`), or no made-up input that met the `requires` lines.
- **It is repeatable.** The same `--seed` makes the same calls on every machine. `--json` prints one record (`kind: "test"`, `test_report_version` 1) with every example and function, counts, and for a failure the call, the kind, the message and the line.

No counterexample after 300 calls is evidence, not proof, and the report words it that way (`300 calls, no counterexample`).

### Switching the checks off

`ahsare run --no-contracts` and `ahsare build --no-contracts` leave every contract line out: no check is evaluated and none is compiled in. With the checks on, a contract costs what its condition computes, on every call (see Measurements).

### What an agent reads

- `check --json` lists a function's lines as written under `declarations.functions[].requires`, `ensures` and `examples`, so the contract of every function in a file can be read without reading bodies. A function without lines has no such keys, and the report of a program without contract lines is the same as before.
- `version --json` carries `test_report_version` and a `semantics.contracts` line.
- Hints: `assert` points to contract lines; a contract line below the first statement says where it belongs; `result` or `old` outside an `ensures` line says where they have a meaning.

## Old programs

The five words (`requires`, `ensures`, `example`, `result`, `old`) and their Turkish forms are not reserved.

- `requires`, `ensures` and `example` start a contract line only at the head of a function (for `example` also at the top level), and only when a condition follows: a name, a number, a text, `(`, `not`, `!`, `true`, `false`. `requires = 3`, `example[0]`, `ensures += 1`, `example.len` are what they were.
- A word operator after the word, with a value after it, keeps the old reading: `example in xs`, `requires not in xs`, `ensures by key`, `example to 3`.
- In a program that declares a function or a model with one of these names (`fn example(x):`, `model requires(a, b)`), that word is never a contract word.
- `result` and `old(...)` have their meaning only inside an `ensures` line.

Checked with 7440 programs that use the ten words as parameters, script names, functions, methods, fields, models and loop names in 80 statement shapes (`tools/words_gen.py` in the measurement folder), old build against new: every program that ran before prints the same. 366 that were errors before are valid contract lines now (`fn f(requires):` followed by `requires (1)`), and 966 errors read differently because the hint was added.

What does change for an old program: nothing in its output. Two things a tool author may notice: `check --json` has the new `declarations` keys only where contract lines exist, and the capabilities record has two more fields.

## Engines

- The interpreter (both the instruction lists and the tree walker) and the dynamic C runtime check the lines with the same messages; the native differential tests compile this round's programs and compare. The browser build checks them like the interpreter.
- A program with contract lines is not taken by the JIT or the typed C backend (a check builds its message from text values); `--jit` runs it on the interpreter after its usual note, and `build` uses the dynamic runtime. With `--no-contracts` such a program is an integer program again and both take it.
- The checks are woven in by the last pass of `desugar`, as ordinary statements at the entry and at each way out, so every engine runs them without knowing about them. `ahsare test` adds a step counter the same way, only in test mode; a normal run does not carry it.

## Measurements

### Old against new

The build of `main` before this change (`b39dfa9`) against this one, same program, same output expected:

| programs | count | result |
| --- | --- | --- |
| every `.ahs` file of the repository | 80 | 0 different |
| random programs (the generator of `docs/DESIGN_V6.md`, seeds 50000 to 51999) | 2000 | 1998 identical; 2 run out of memory on both builds and differ in the byte count of that message |
| programs written for the instruction-list paths (`docs/DESIGN_V9.md`) | 3708 | 0 different (5 pass the 20 s limit on both) |
| programs that sit on the limits (nesting, calls, loop passes) | 14928 | 0 different |
| programs that use the ten words as names (above) | 7440 | 0 that ran before changed |

The browser build passes its 153 checks.

### Speed of programs without contract lines

Nothing in the instruction lists or the tree walker changed, yet the first build of this change ran `sieve` 15% slower and four other loop programs 5% to 9% slower. Two causes, both about what the compiler puts into the interpreter's main loop:

- the bookkeeping for the line an error came from grew by one thread-local and was inlined into the loop's error path; it is now marked cold and kept out of line;
- with sixteen codegen units, adding `contracts.rs` changed how the crate was split and with it the loop's machine code (fewer instructions executed, more time). `ahsare-lang` is now compiled as one unit in release builds (`Cargo.toml`), so unrelated code no longer moves the loop.

After both, median / fastest of 15 interleaved runs in ms, old and new (Linux x86-64, a shared cloud machine, so the spread is wide):

| program | old | new |
| --- | --- | --- |
| bubble | 138 / 109 | 140 / 90 |
| calls | 82 / 64 | 94 / 65 |
| collatz | 368 / 317 | 374 / 330 |
| fib | 95 / 78 | 94 / 77 |
| mandel | 86 / 79 | 86 / 74 |
| matmul | 89 / 68 | 78 / 66 |
| records | 72 / 52 | 65 / 49 |
| sieve | 563 / 467 | 548 / 484 |
| strings | 89 / 80 | 97 / 83 |
| sumloop | 119 / 105 | 129 / 113 |
| wordcount | 86 / 76 | 86 / 76 |

No program is faster or slower beyond the spread of the runs. This round is not a speed round.

### What a contract line costs

A line is an ordinary condition evaluated on every call. Median of 15 runs, ms:

| program | no lines | lines, `--no-contracts` | lines checked |
| --- | --- | --- | --- |
| `clamp` with one `requires` and one `ensures` line, 3,000,000 calls | 182 | 181 | 410 |
| `mean` of 200 items with `requires len(xs) > 0` and `ensures result >= min(xs) and result <= max(xs)`, 30,000 calls | 83 | 81 | 223 |

So about 75 ns for the two lines of a three-line function, and a guarantee that walks the list costs what walking the list costs. A function called millions of times in a loop is where `--no-contracts` matters; a program that reads a file and prints a report does not notice.

### Trial with model sessions

Does any of this help a model get a program right? Twelve fresh sessions of one model, six tasks, two arms. Arm B: the build of `main` before this change with its documents. Arm A: this build with its documents and one sentence saying that contract lines and `ahsare test` exist. Each session got the one-page reference, at most 40 tool calls, and was scored on hidden input files it never saw (12 to 14 per task).

- Three tasks to write from a description (time windows with negative times, merging ranges, wrapping text).
- Three tasks to repair: a program of 60 to 80 lines with one planted fault that the example in the task does not show (a percentile rank that is one too high when it divides evenly, a binary search that cannot return the end of the list, `%` on a negative count of minutes). In arm A the program carries the contract lines an author would have written; in arm B the same program without them.

| | passed every hidden case | tool calls (mean) | tokens (mean) |
| --- | --- | --- | --- |
| write, arm B | 3 of 3 | 6.0 | 157,049 |
| write, arm A | 3 of 3 | 7.7 | 160,455 |
| repair, arm B | 3 of 3 | 7.3 | 158,097 |
| repair, arm A | 3 of 3 | 7.0 | 160,429 |

**The trial shows no difference in outcome and none in effort.** Every session delivered a correct program in both arms. What it does show:

- In all three repair tasks of arm A the first `ahsare test` run named the faulty function with an input of one or two values (`percentile([0], 100)`, `lower_bound([0], 1)`, `wrap(-1)`), at the second or third command of the session.
- The sessions of arm B found the same three faults without it: each wrote a Python twin of the task and compared hundreds of random inputs. A capable model with Python at hand already has a way to find such faults; the contract lines replaced that way, they did not beat it.
- Of the three write sessions of arm A, one used contract lines on its own (a `requires`, an `ensures` and four `example` lines on its floor-division helper; they passed first time). The other two wrote a program without functions and said the lines had nothing to hold on to.
- A cost showed. In the binary-search task the lines `requires xs == xs.sorted` and `ensures len(xs where it < v) == result` walk the whole list on every call, which turns a search of 17 steps into 50,000: with the fault repaired, the program no longer finished the largest hidden input in time. The session noticed, kept the cheap lines and removed the walking ones. A guarantee that costs more than the function is for `ahsare test`, not for every run; the documents now say so.
- With three sessions per cell and a model that solves all of these tasks, the trial could only have shown a large effect. It says nothing about models that are weaker, programs that are larger, or work without a second language to test against.

Tasks, briefs, programs, logs and scores: the measurement folder of this round (`trial/`).

## Not done

- **Records as test input.** `ahsare test` makes numbers, texts, lists and maps. A function that takes a model record is skipped with the reason; methods are checked when they run, not searched.
- **A contract for a whole model** (an invariant that holds after every method).
- **Proof.** Nothing here proves a line for all inputs. The check before the run only evaluates calls whose arguments are written out.
- **Loop invariants and conditions in the middle of a function.** `if not ok: raise "..."` is still the way.
- **The formatter** leaves contract lines as written (it only applies its usual spacing rule).
- **An MCP tool for `ahsare test`.** The MCP server still runs no program; the check report it returns does list the contract lines.
