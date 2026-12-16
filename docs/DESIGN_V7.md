# Ahsare 0.4, seventh round: a resolved core

> **Türkçe özet:** Bu tur yorumlayıcının çekirdeğini yeniden yazar; dile hiçbir şey eklemez ve hiçbir programın çıktısını değiştirmez. Program artık çalışmadan önce bir kez işlenir: her ad numaralı bir yere bağlanır, her çağrı neyi çağırdığını önceden bilir.
> - On bir döngü ağırlıklı programda süre 1,6 ile 4,1 kat arasında kısaldı (on beşer koşunun ortancası, aynı makine).
> - Python ile karşılaştırma: on bir programın yedi tanesi artık Python 3.13 ile aynı hızda ya da daha hızlı; kalan dört tanesi (`fib`, `records`, `wordcount`, `strings`) hâlâ 1,1 ile 2,2 kat yavaş. Önceki turda on birinin hepsi yavaştı.
> - Altı görev programında (gizli sınama girdileriyle): asal sayılar 2,5 kat, labirent 1,9 kat hızlandı; öbür dördü küçük girdilerle çalışıyor, süreleri programın açılışından geliyor ve değişmedi.
> - Eski ve yeni yorumlayıcı 4000 rastgele programda, sınırları zorlayan 24.432 programda ve depodaki 80 programda aynı çıktıyı, aynı hata iletisini ve aynı çıkış kodunu verdi. Tarayıcı sürümü de eskisiyle aynı sonucu veriyor.
> - Yapılmayanlar aşağıda "Not done" başlığında: `+` ile büyüyen metnin uzunluk sınırı yok (4000 rastgele programdan bitmeyenlerin nedeni), kayıtların iç düzeni ve komut listesine derleme.

First released in 0.4.0-alpha.8.

## Why

The sixth round ([DESIGN_V6.md](DESIGN_V6.md)) made every loop program 1.35 to 2.3 times faster and left all eleven slower than CPython, 1.6 to 6.6 times. It named the reason under "Not done": the interpreter still found a name by its text every time the name was read, and a call still built a list of names. This round does that work.

## Where the time went

Instruction counts under callgrind on main, on four reduced programs (`fib(22)`, a sieve to 150000, 2000 records changed 20 times through a helper, a helper called 60000 times):

1. **Names.** Reading a local walked the live names of the function from the innermost outward and compared texts. A script-level name, a function or a model was hashed by its text on every use.
2. **Calls.** A call pushed its arguments under their names, opened a block, and on return cut the name list back. Whether the callee was a function, a model or a built-in, and whether it changes what it is given, was asked again on every call.
3. **Each step.** Every expression went through one large function with a large stack frame; a literal, a name and `a + b` paid for the frame the rare cases need.
4. **Shortcuts found late.** `s = s + x`, `xs[i]`, `p.x` and `len(xs)` were recognised by looking at the tree on every pass.

## The design, and why this one

Three designs were weighed against the measurements.

- **Tune the tree walker again.** The sixth round already did; what was left was the lookup itself.
- **Compile to a list of instructions (bytecode).** The fastest in the end, but the limits of the language are defined on the parser's tree: a program stops when an expression is nested 20,000 nodes deep, or when its 1000th call is entered, and the error names the line. An instruction list would have to rebuild that counting exactly to stop every program at the same place, and the browser build, the tracer and hot reload would each need the same care. Too much room for a difference in behaviour in one step.
- **Resolve names once, keep the tree's shape.** Chosen. A pass before the run turns the checked tree into a second tree with one node for each node of the first. Everything a program can observe is counted on the same nodes as before, so equal behaviour can be shown by running the old and the new interpreter side by side; and the measured costs (names, calls) are exactly the ones it removes.

## What changed

`resolve.rs` is new and runs once per installed program; `eval.rs` is new and runs its result. The old evaluator is gone from `interpreter.rs`, which keeps the hosts (script, REPL, routes, views, hot reload). The language, the parser, the checker and the other engines were not touched.

- **A local name is a number.** Each function, script, route and view has a frame whose size is known before it runs; a parameter, a `let`, a loop variable and a handler's name each have a fixed place in it. Scoping in Ahsare is static, so the place is the same on every pass.
- **All frames share one array.** A call evaluates its arguments straight into the next free places of that array and runs the callee there; nothing is allocated, and the places are emptied when the call ends. A call that would not fit gets a piece of its own, so the limits on calls and nesting decide where a program stops, as before, not the size of the array.
- **Script-level names and declared globals are numbers too,** read from a table; whether one exists yet is still checked when the line runs, because that depends on what has run.
- **A call knows what it reaches.** Function, model, built-in or method, and whether the arguments have to be lent (a function that changes the list, map or record it is given), is decided once.
- **The shortcuts are node kinds** (`x += n` on a local, `name[i]`, `name[i] = v`, `name.field`, `len(name)`), not tests made on every pass.
- **Common steps stay small.** A literal, a local, a comparison or arithmetic on two Ints that are already in places, a list read at an index in range, and a map read of a present key are answered without entering the general step. Anything else, and every case that fails (overflow, division by zero, an index out of range, a missing key), goes to the general code, so every error is the old error.

The nesting limit, the call limit, the loop limit and the stack check are counted at the same points as before.

## Measurements

From [bench/loops](../bench/loops/README.md): median of fifteen runs each (three passes of five, one after another), release builds, one Linux x86-64 machine, CPython 3.13. "Before" is main at `aaa7ef0` (the sixth round).

| Program | Before | After | Python | Speed-up | After / Python |
| :--- | ---: | ---: | ---: | ---: | ---: |
| `bubble` | 1.17 s | 0.32 s | 0.39 s | 3.71x | 0.8x |
| `calls` | 0.74 s | 0.20 s | 0.23 s | 3.78x | 0.9x |
| `collatz` | 3.58 s | 1.08 s | 1.74 s | 3.33x | 0.6x |
| `fib` | 0.96 s | 0.23 s | 0.15 s | 4.10x | 1.5x |
| `mandel` | 0.52 s | 0.26 s | 0.27 s | 1.98x | 1.0x |
| `matmul` | 0.76 s | 0.28 s | 0.31 s | 2.76x | 0.9x |
| `records` | 0.52 s | 0.28 s | 0.13 s | 1.88x | 2.2x |
| `sieve` | 3.09 s | 1.06 s | 1.18 s | 2.92x | 0.9x |
| `strings` | 0.37 s | 0.23 s | 0.20 s | 1.62x | 1.1x |
| `sumloop` | 0.96 s | 0.30 s | 0.73 s | 3.25x | 0.4x |
| `wordcount` | 0.74 s | 0.35 s | 0.27 s | 2.10x | 1.3x |

Instructions executed under callgrind, before and after: `fib(22)` 140 million to 35 million; sieve to 150000, 726 million to 220 million; records, 275 million to 162 million; calls, 315 million to 104 million.

**What moved:** every program, by 1.6 to 4.1 times. Seven of the eleven now run at CPython's speed or faster (0.4 to 1.0 times its time): plain loops, index reads and writes, lists of lists, Float arithmetic and plain calls. In the sixth round all eleven were slower.

**What did not:** four programs are still slower than Python, by 1.1 to 2.2 times: `fib` (recursive calls, 1.5 times), `records` (2.2 times), `wordcount` (a map, 1.3 times) and `strings` (1.1 times). What is left on them is the layout of records and maps and the building and hashing of texts, which this round did not touch, and on `fib` the cost of walking a tree for each call (see Not done). The machine was not quiet: Python's own times moved by up to a third between passes, so the last column is good to about one place. By the best run of the fifteen instead of the median, the four are 1.2 to 2.4 times slower and `matmul` and `sieve` are level with Python rather than ahead.

The six task programs of the fifth round (`bench/agent_trial2`: maze, leaderboard, calculator, primes, inventory, build order) were timed with the solutions a model wrote for them, on the hidden cases of each task. One run is all the cases of a task, each started as its own process; the table has the median of ten runs. Every case printed the expected text with both builds.

| Task | Hidden cases | Before | After | Python | Speed-up |
| :--- | ---: | ---: | ---: | ---: | ---: |
| maze | 11 | 303 ms | 159 ms | 315 ms | 1.91x |
| leaderboard | 10 | 39 ms | 41 ms | 333 ms | 0.95x |
| calc | 13 | 82 ms | 78 ms | 237 ms | 1.06x |
| primes | 13 | 2882 ms | 1133 ms | 563 ms | 2.54x |
| inventory | 12 | 63 ms | 63 ms | 229 ms | 1.00x |
| build-order | 13 | 106 ms | 85 ms | 376 ms | 1.25x |

The two tasks with real work in them moved: primes 2.5 times, maze 1.9 times. The other four are small inputs; their time is 10 to 13 starts of the program (4 to 6 ms each), which this round did not touch. The Python column is mostly Python's own start (20 to 35 ms per case with its imports), except on primes, where the Python solution fills its sieve with slice assignment, which runs in C; the Ahsare solution writes each item in a loop.

## What was verified

Old means the release build of main at `aaa7ef0`; new means this change.

- `cargo test -p ahsare-lang` with clang required: 240 passed, 0 failed (the 246 of the sixth round less the 6 tests of the name list, which no longer exists).
- **Random programs, old against new.** The generator of the sixth round wrote 4000 programs; standard output, the error text and the exit status were compared. All 4000 were the same: 1182 ran to the end, 2809 stopped with the same error at the same line (1182 of them before printing anything), and 9 were still running after 40 seconds on both builds.
- **Programs at the limits.** 24,432 generated programs that put a call, a block or an expression just below, at and just above each limit (call depth, evaluation nesting, the two together, lending calls): the same output and the same error from both builds, in the native build and, with the browser's smaller limits, in the browser build.
- Every `.ahs` file in the repository (80), the eleven hand-written edge cases of the sixth round and seven new ones for the short ways above (index and key reads and writes that fail, lending calls whose last argument is moved, interpolation, overflow): the same output from both builds.
- `ahsare trace` on 1987 random programs, with the times removed: the same trace.
- `scripts/native_equivalence.py` on the release build: no mismatch between the interpreter and compiled programs.
- The browser build under `-D warnings` and `web/test.mjs`: 147 checks; the old and the new browser builds were also run against each other on the 1987 random programs and the limit programs.
- Peak memory on the deepest programs is lower than before in both release and unoptimised builds.
- The automatic tests on Linux, macOS and Windows ran on the pull request that merged this.

### Why some random programs never finish

The sixth round reported 22 of the 4000 random programs as never finishing. Looked at one by one on main, with a cap of 12 seconds and 2 GiB, 23 do not finish, for two reasons:

- **8 run out of memory.** A text is added to itself in a loop (`s += s`) and doubles until the process dies with `memory allocation of N bytes failed`. A list or a range stops with an Ahsare error at ten million items; text built with `+` has no such limit.
- **15 are simply long.** A function calls itself two to four times, inside `try` or `else`, so the number of calls grows exponentially while every limit is respected (never more than 1000 calls deep, never ten million passes of one loop); or values keep doubling inside nested loops.

Neither is a fault of the interpreter, old or new, and both builds behave the same on them. The first is a gap in the language's limits (see Not done).

## What changed for existing programs

Nothing that a program can see: the same output, the same errors, the same limits. No version number was changed by this round.

## Not done

- **Text has no length limit.** A list or a map stops at ten million items, but `s += s` doubles a text until memory runs out, and the process dies without an Ahsare error. A cap would be a change to the language (a program that builds a very large text would now stop with an error), so it was left out.
- **The layout of values.** (Records: done in the eighth round, [DESIGN_V8.md](DESIGN_V8.md).) A record still carries its model's name and keeps its fields in a sorted map; fields at numbered positions and a shared name would help `records`-style programs most. That changes a public type of the library.
- **An instruction list.** (Done in the eighth round, [DESIGN_V8.md](DESIGN_V8.md).) Compiling the resolved tree further would remove the remaining cost of walking it, which is what is left on `fib`. See "The design" above for why it was not done in the same step.
- **Declared globals** keep their map behind the table, and built-ins are still found by name inside the standard library.
- `xs = add(xs, v)` still copies once per call, as before.
