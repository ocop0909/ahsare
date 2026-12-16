# Ahsare 0.4, ninth round: numbers outside their box, literals inside the instruction

> **Türkçe özet:** Sekizinci tur on bir döngü programının hepsini Python 3.13'ün süresine ya da altına getirmişti; dördü (`fib`, `mandel`, `sieve`, `strings`) Python'la başa baş, ikisi (`records`, `wordcount`) az öndeydi. Bu turun hedefi hepsini açık farkla öne geçirmekti. Dile hiçbir şey eklemez ve hiçbir programın çıktısını değiştirmez.
> - On bir programın hepsi hızlandı (on beşer koşunun ortancası, aynı makine): en çok `mandel` (2,4 kat), en az `records` ve `wordcount` (1,13 kat). Yavaşlayan yok.
> - Python 3.13 ile karşılaştırma: on bir programın hepsi artık Python'un süresinin 0,79 katında ya da altında. En yakın kalan ikisi `records` (0,79) ve `fib` (0,74); öbürleri 0,27 ile 0,67 arasında.
> - Altı görev programında: asal sayılar 1,35 kat, labirent 1,11 kat hızlandı; öbür dördü yüzde 3 ile 8. Asal sayılar görevi hâlâ Python'dan yavaş (1,4 kat): Python oradaki işi tek bir C çağrısıyla yapıyor.
> - Eski ve yeni yorumlayıcı 4000 rastgele programda, bu turun yeni yollarını zorlayan 3708 programda, sınırlardaki 66.876 programda ve depodaki 80 programda aynı çıktıyı, aynı hata iletisini ve aynı çıkış kodunu verdi. Tarayıcı sürümü de eskisiyle aynı sonucu veriyor.
> - Kütüphaneyi Rust'tan kullananlar için değişiklik yok.
> - Yapılmayanlar "Not done" başlığında: metnin uzunluk sınırı yine yok; `print` ve değişken değerli liste kurma ifadeleri hâlâ eski yoldan çalışıyor.

On main; not in a published version when this was written.

## Why

The eighth round ([DESIGN_V8.md](DESIGN_V8.md)) left all eleven loop programs at CPython's time or below, but six of them only just: `fib`, `mandel`, `sieve` and `strings` were level with it, `records` and `wordcount` a little ahead. The aim of this round was a clear margin on every one of the eleven, each at 0.85 of Python's time or less, with no change to what a program can observe.

## Where the time went

Instruction counts under callgrind on main at `d785646`, and what the profile of each showed:

- **`mandel`, 2428 million.** Every Float went through a 40-byte `Value`: read out whole, matched on its tag, the result written back whole. Storing a `Value` and reading part of it right after makes the processor wait for the store; the instruction count does not show that wait, the wall time does.
- **`fib`, 1548 million.** `n < 2`, `n - 1` and `n - 2` each looked up what kind of operand the literal was, fetched it from the constants, and checked both tags. The returned number travelled back as a whole `Value`.
- **`sieve`, 4370 million.** The `while` test jumped to the top of the loop and back each pass; a list write copied the Bool as a whole `Value`; `[true for i in 0..n]` ran the item expression three million times through the tree walker.
- **`strings`, 1657 million.** `int(..)`, `len(..)` and `str(..)` were found by their name on every call; a method call copied its target out of its place and built the `.split()` label for messages on the heap each time, used or not.
- **`records`, 1023 million and `wordcount`, 1027 million.** Already short after the eighth round; what was left of the above applied to them in a small way.

## What changed

All of it is inside `ahsare-lang`: `vm.rs` (the instruction loop), `value.rs` (number helpers), `eval.rs` and `stdlib.rs` (method calls, list-building).

### Numbers and Bools outside their `Value`

A new small type, private to the crate, holds an Int, a Float or a Bool with no reference count and no heap part. The loop reads two operands where they stand, computes on the plain numbers, and writes the plain result to the destination, instead of moving three `Value`s. The same is done for:

- a number or Bool read from a list by a position the list has, and one written to it;
- a number or Bool written to a field of a record that is in a local place;
- a number or Bool returned to a caller that is in the same loop;
- `x += y` on a local name and on a name of the script, changed where it stands.

Every case that is not two numbers (a text, a list, a secret, an overflow, a division by zero) falls through to the instruction that was there before, so every error is the old error with the old text.

### Whole-number literals inside the instruction

`n - 1`, `i < 2`, `i += 1`: when the right side is a whole-number literal that fits, the literal is written into the instruction itself. Five instructions do this (an operator, the two compare-and-jump forms, add-to for a local name and for a name of the script). They are put in place of the general ones after a list is built, and each falls through to the general code when the left side is not a whole number or the result overflows. An instruction is still 16 bytes.

### Loops

- **A `while` tests at the end of its body.** The condition is built twice, once before the loop and once after the body, so a pass is the body and one test with no jump back to a test at the top. The pass is counted for the loop limit at the same point as before.
- **A `for` over a list fetches the next item and jumps back to the body in one instruction.** A number or Bool item is written to the loop name without going through a whole `Value`.

### Built-ins and method calls

- **`int`, `float`, `str`, `len`, `abs`, `min` and `max`** on plain values they cannot fail on are answered in the loop, without the search by name. Anything else (a text that is not a number, a secret, a wrong count of arguments, a program's own function of the same name) takes the path it took before.
- **A method call reads its target where it stands** when nothing in the arguments can change it, instead of copying it out first, and its arguments are lent as a slice.
- **The label a message names a method by**, `.split()`, is written into a small buffer on the stack; it used to be a heap text built for every call.

### List-building with a literal item

`[true for i in 0..n]` with one loop name, no condition and a literal item builds the list in one step. The range limit and the nesting limit are checked first, as before, so a range over the limit is the same error.

## Measurements

From [bench/loops](../bench/loops/README.md): median of fifteen runs each (three passes of five, one after another), release builds, one Linux x86-64 machine, CPython 3.13.18. "Before" is main at `d785646`, which is the interpreter of `0.4.0-alpha.8`. The machine is not the one of the eighth round's table, so compare within this table.

| Program | Before | After | Python | Speed-up | After / Python |
| :--- | ---: | ---: | ---: | ---: | ---: |
| `bubble` | 117 ms | 96 ms | 238 ms | 1.22x | 0.40x |
| `calls` | 86 ms | 59 ms | 152 ms | 1.45x | 0.39x |
| `collatz` | 427 ms | 287 ms | 1054 ms | 1.49x | 0.27x |
| `fib` | 85 ms | 65 ms | 87 ms | 1.31x | 0.74x |
| `mandel` | 155 ms | 64 ms | 158 ms | 2.43x | 0.40x |
| `matmul` | 94 ms | 63 ms | 174 ms | 1.49x | 0.36x |
| `records` | 63 ms | 55 ms | 70 ms | 1.14x | 0.79x |
| `sieve` | 623 ms | 431 ms | 664 ms | 1.44x | 0.65x |
| `strings` | 103 ms | 72 ms | 108 ms | 1.42x | 0.67x |
| `sumloop` | 145 ms | 91 ms | 324 ms | 1.60x | 0.28x |
| `wordcount` | 77 ms | 68 ms | 106 ms | 1.13x | 0.64x |

Instructions executed under callgrind, before and after, in millions: `mandel` 2428 to 1238; `sieve` 4370 to 3281; `strings` 1657 to 1141; `fib` 1548 to 1297; `calls` 1469 to 1200; `records` 1023 to 883; `wordcount` 1027 to 965.

**What moved:**

- `mandel`, 2.4 times faster, from level with Python to 0.40 of its time: Float arithmetic no longer goes through whole `Value`s.
- `sieve`, 1.44 times, from 0.94 to 0.65: the loop test at the end of the body, Bool writes to a list, and the list built in one step.
- `strings`, 1.42 times, from 0.95 to 0.67: the built-ins answered in the loop and the lighter method call.
- `fib`, 1.31 times, from 0.98 to 0.74: literals in the instruction and the plain return.
- The five that were already well ahead (`bubble`, `calls`, `collatz`, `matmul`, `sumloop`) gained 1.2 to 1.6 times.

**What moved little:** `records` (1.14 times, from 0.90 to 0.79 of Python's time) and `wordcount` (1.13 times, from 0.73 to 0.64). Their time is in the lending call, the map lookup by text and the text building of the eighth round, which this round did not touch. `records` is the one program that only just reaches the margin this round aimed for.

By the best run of the fifteen instead of the median, the last column is within 0.03 of the table for every program.

The six task programs of the fifth round (`bench/agent_trial2`), with the solutions a model wrote for them, on the hidden cases of each task; one run is all the cases of a task, each started as its own process; median of ten runs. Every case printed the expected text with both builds.

| Task | Hidden cases | Before | After | Python | Speed-up |
| :--- | ---: | ---: | ---: | ---: | ---: |
| maze | 11 | 85 ms | 76 ms | 213 ms | 1.11x |
| leaderboard | 10 | 29 ms | 28 ms | 210 ms | 1.03x |
| calc | 13 | 51 ms | 48 ms | 156 ms | 1.07x |
| primes | 13 | 747 ms | 553 ms | 394 ms | 1.35x |
| inventory | 12 | 47 ms | 45 ms | 161 ms | 1.05x |
| build-order | 13 | 62 ms | 57 ms | 280 ms | 1.08x |

`primes` is still behind Python, at 1.4 times its time. The Python solution crosses out multiples with one slice assignment on a `bytearray`, which is a single call into C; the Ahsare solution writes each one in a loop. Closing that needs a way to say the same in the language, not a faster loop.

A linked-time-optimised build was tried and dropped: it made no program faster on this machine.

## What was verified

Old means the release build of main at `d785646`; new means this change.

- `cargo test -p ahsare-lang` with clang required: 241 passed, 0 failed.
- `bench/loops/time.py --check`: each of the eleven programs prints what its Python twin prints.
- **Random programs, old against new.** 4000 programs from the generator of the sixth round; standard output, the error text and the exit status were compared. 3999 were the same. The other one runs out of memory on both builds, and only the byte count in the allocator's own message differs. 6 were still running after 40 seconds on both builds.
- **Programs written for the new paths.** 3708 programs that put every operator against literals at the edges of what an instruction can carry (the largest and smallest values of 16, 32 and 64 bits and their neighbours), every `op=` form, stores into lists and records, the seven built-ins with each kind of value, method names around the length of the label buffer, loop shapes, list-building, calls, uncaught errors and secrets. 3703 were the same; the other 5 run past 20 seconds on both builds.
- **Programs at the limits.** The 24,432 and 27,516 generated programs of the seventh and eighth rounds and 14,928 new ones that put the shapes of this round just below, at and just above the nesting limit (a literal operand, a `while` with its test at the end, a `for` over a list, the quick built-ins, a method call, list-building with a literal item, stores into a list and a record field): the same output and the same error from both builds.
- Every `.ahs` file in the repository (80): the same output from both builds. `ahsare trace` on 1000 random programs, with the times removed: the same trace.
- Fifteen programs that define their own `int`, `float`, `str`, `len`, `abs`, `min` or `max`: the program's own function is called, as before.
- **The browser build** under `-D warnings` and `web/test.mjs`, 153 checks; the old and the new browser builds against each other on the 3703 programs above that end, on 1495 random programs that end by themselves, and on 39,744 limit programs with the browser's smaller limits: no difference.
- `scripts/native_equivalence.py` on the release build: no mismatch between the interpreter and compiled programs.
- `cargo fmt --all --check` and `cargo clippy --workspace --all-targets -- -D warnings`.
- The automatic tests on Linux, macOS and Windows ran on the pull request that merged this.

Not run this round: a comparison of peak memory.

### Found on the way, not changed

`[] * 9223372036854775807`, an empty list repeated a huge number of times, does not finish. Main at `d785646` does the same; it is not from this round and was left as it is.

## What changed for existing programs

Nothing that a program can see: the same output, the same errors, the same limits. No version number was changed by this round.

## For Rust hosts

Nothing. The new helpers are private to the crate; `Value`, `Record`, `AhsareInterpreter` and the JSON reports are as they were.

## Not done

- **Text has no length limit**, as in the two rounds before: `s += s` doubles a text until memory runs out. A cap would change the language and was not asked for.
- **`print`, comprehensions whose item is not a literal, and lending calls other than the one shape of the eighth round** are still run by the tree walker from inside the list.
- **Method calls still go to the tree walker**; they are lighter there, not moved into the loop.
- **Maps keep their sorted layout** (`BTreeMap`), which is what fixes the order a map prints in. It is the largest part of what is left on `wordcount`.
- **A bulk write to a list**, the thing the `primes` task would need to catch up with Python, would be a language addition.
- **Built-ins other than the seven above** are still found by name.
