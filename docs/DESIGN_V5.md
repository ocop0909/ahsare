# Ahsare 0.4, fifth round: what a model trips over

> **Türkçe özet:** Bu tur şu sorudan çıktı: kod yazan bir yapay zekâ bu dilde neye takılıyor? Altı genel görevde Python ile Ahsare aynı koşullarda denendi; Ahsare her görevi geçti, ama Python'a göre daha çok deneme yaptı. Denemelerin nedeni dilin kısa yazımı değil, dört engeldi. Bu tur onları kaldırır.
> - **Fonksiyon, kendisine verilen listeyi değiştirir.** `ekle(liste, 3)` artık çağıranın listesini değiştirir (Python'daki gibi). Eskiden fonksiyon kopya üzerinde çalışır, değişiklik sessizce kaybolurdu. `b = a` hâlâ kopyadır.
> - **Sınırlar büyüdü.** İç içe çağrı 64'ten 1000'e, döngü 1 milyondan 10 milyon tura çıktı. Tarayıcı sürümü 200 çağrıda durur.
> - **`if` / `else` içinde iki yolda da atanan ad, bloktan sonra da okunur.**
> - **Biçimli yazım:** `"{fiyat:.2f}"`, `"{ad:<10}{puan:>5}"`, `"{no:05}"`.
> - **Anahtara göre sıralama:** `kişiler by it.yaş`, `satırlar by [it.takım, -it.puan]` (`göre` de yazılır).
> - Derlenmiş programlar büyük bir yığında çalışır; tarayıcı sürümü derin özyinelemede çökmez, hata verir.
> - Ölçüm aşağıda, "Measurements" başlığında.

First released in 0.4.0-alpha.8.

## Why

The fourth round ([DESIGN_V4.md](DESIGN_V4.md)) added the forms a model writes from habit. The question of this round was narrower: with those forms in place, where does a model that writes Ahsare still lose time?

Six general tasks were written first, each with a Python reference and hidden cases (`bench/agent_trial2`, `scripts/agent_trial2.py`): a shortest path on a grid, a sorted and aligned report, a recursive-descent calculator, a prime sieve, a stateful log, a dependency order. One session per task wrote Python and one wrote Ahsare 0.4.0-alpha.6, from the same brief, with the one-page reference in the prompt. All twelve passed every hidden case. The Ahsare sessions needed more tool calls, and their own notes and programs say why:

1. **A helper function could not change a list.** `fill(grid, r, c)` worked on a copy and the change was lost without an error. Sessions found this by a wrong result, then rewrote helpers as `xs = fill(xs, ...)`, which also copied the whole list on every call.
2. **The limits were below ordinary programs.** A recursive-descent parser passed 64 calls on a nested expression, so one session wrote an explicit stack instead. A sieve to three million passed the loop limit of one million, so the loop was cut into pieces.
3. **A name set in both branches of an `if` was gone after it.** The session got an unknown-name error on a program that reads as correct.
4. **A report needs widths and decimals.** There was no way to write `3.50` or to align a column, so every session wrote its own padding and rounding. Sorting by a field needed a list of pairs built by hand.

None of these made a strong model fail. Each cost a probe, a workaround or a retry.

## What changed

### A function changes the list, map or record it is given

`xs.push(v)`, `xs[i] = v`, `m[k] = v`, `p.field = v` and a block method, done through a parameter, now change the caller's variable, element or field. That is what Python, JavaScript and most languages a model knows do, and what the sessions assumed.

Ahsare keeps value semantics everywhere else, so this is not sharing. The rule is "copy in, copy out, without the copy":

- The compiler decides for each function which parameters it changes in place (`effects.rs`), following calls to other functions.
- For such a parameter the caller's value is moved into the function and moved back when the call ends, also when it ends with an error. Nothing is copied, so a helper that appends to a list of a million elements costs one append.
- `b = a` still gives `b` a value of its own. The loop variable of `for row in grid:` is still a value of its own.
- A parameter that is given a new value (`xs = []`, `xs += [1]`) becomes the function's own name from that point; the caller keeps what the variable held then.

One variable cannot be changed in two ways during one call: `swap(xs, xs)` where both parameters are changed, or a function that changes script variable `log` by name while `log` is also its argument. Languages with references let both happen and one change wins silently. Ahsare stops with an error that names the variable and the function.

The interpreter and the dynamic C runtime implement the same rule (the C runtime passes a pointer to the caller's place where the interpreter moves the value) and are compared on the same programs. The JIT and the typed C backend do not compile lists.

### Limits

| | before | now | browser build |
| --- | --- | --- | --- |
| nested calls | 64 | 1000 | 200 |
| iterations of one loop | 1000000 | 10000000 | 10000000 |
| elements one built-in builds | 1000000 | 10000000 | 10000000 |
| nested evaluations (interpreter) | 400 | 20000 | 1000 |

1000 calls is Python's default, so recursion written from habit runs as written. The limits still exist and every engine still stops at them with the same message.

The deeper nesting needs stack, so:

- the `ahsare` command runs programs on a 256 MiB stack (address space, used only as far as a program nests);
- a compiled program (`ahsare build`) starts its own thread with a 256 MiB stack, because a main thread has 1 MiB on Windows;
- the interpreter measures the stack it runs on and stops with an error before it ends, so a program embedded through the library on a small thread cannot overflow it;
- the browser build cannot size its stack. It stops at 200 calls and 1000 nested evaluations with the same messages; measured in Node 22, that leaves half of the stack a page gets. If a host gives less, the loader reports an error and starts a new instance instead of failing.

The unit tests of the language crate run with a small profile (64 calls, 1000000 iterations), so they stay as fast as before; `scripts/native_equivalence.py` and `web/test.mjs` check the real limits.

### Names set on both ways of an `if`

A name that every way of an `if` ... `else` or `try` ... `except` assigns now belongs to the block around the statement. A way that always leaves (`return`, `raise`, `break`, `continue`) does not count. A name set on one way only still ends with its block, and the unknown-name error now says so and says to give it a first value before the block.

### Formats

`"{value:format}"` and `fmt(value, format)`, with the format `[[fill]side][0][width][.places f]`: `{price:.2f}`, `{name:<10}`, `{n:>6}`, `{title:*^20}`, `{id:05}`, `{x:8.2f}`. These are the forms of Python's format language a model writes most. A format the language does not know is an error that lists them, found when the program is read.

A format may take a part from a value, `"{name:>{width}}"` or `"{x:.{places}f}"`, as in Python. A session of the second trial wrote exactly that and failed on it, so it was added after the trial; such a format is checked when the line runs.

Decimal places are rounded as `round(x, places)` rounds and printed as every Float prints, then filled with zeros. Both engines already shared those two steps, so the output is the same on every platform without the platform's `printf`. It also means halves round away from zero: `{2.5:.0f}` is `3`, where Python prints `2`.

### Sorting by a key

`xs by key` gives the elements in the order of `key`, with the element as `it`, like `xs where cond`: `people by it.age`, `words by -it.len`, `rows by [it.team, -it.score]`. Equal keys keep their order. It needs no function values: the parser turns it into a list of `[key, element]` pairs and one built-in that orders them by key.

## Measurements

Two kinds of measurement, both from runs on one Linux machine on 15 December 2026.

**1. Sessions of a model solving a task.** Six tasks (`bench/agent_trial2/tasks`: maze, leaderboard, calculator, primes, inventory, build order), each solved by a fresh session of the same strong model with the quick reference in its instructions, scored by hidden cases. One session per task and arm. An empty session of this kind is 134,658 tokens, so that part cannot move.

| | Python | Ahsare before | Ahsare after |
|---|---|---|---|
| Tasks passing every hidden case | 6 of 6 | 6 of 6 | 6 of 6 |
| Tool calls per session | 7.3 | 12.7 | 9.0 |
| Tokens per session | 143,746 | 153,079 | 148,097 |
| Tokens above the empty session | 9,088 | 18,421 | 13,439 |
| Seconds per session | 168 | 215 | 102 |
| Program size, characters | 2,053 | 2,112 | 1,867 |
| Runs of the program that failed | 0 | 5 | 1 |

Per task, as tokens / tool calls / seconds:

| Task | Python | Ahsare before | Ahsare after |
|---|---|---|---|
| maze | 139,921 / 4 / 19 | 143,431 / 5 / 21 | 143,607 / 5 / 19 |
| leaderboard | 140,944 / 4 / 22 | 148,831 / 9 / 41 | 145,301 / 6 / 31 |
| calculator | 146,234 / 10 / 135 | 149,098 / 7 / 48 | 149,034 / 7 / 46 |
| primes | 140,400 / 4 / 35 | 149,992 / 7 / 33 | 145,251 / 6 / 149 |
| inventory | 155,071 / 18 / 783 | 179,465 / 39 / 1104 | 159,140 / 23 / 329 |
| build order | 139,909 / 4 / 14 | 147,659 / 9 / 42 | 146,247 / 7 / 36 |

How to read it:

- Nothing failed before, so nothing could be fixed in pass rate. What moved is the work around the program: fewer tool calls and fewer failed runs.
- More than half of the difference in the means comes from one task, inventory (39 calls before, 23 after). One session per task cannot tell a lasting gain from a lucky session there. Without inventory: 7.4 calls before, 6.2 after, Python 5.2; tokens above the empty session 13,144 before, 11,230 after, Python 6,824.
- A whole session is about 3% cheaper (153,079 to 148,097 tokens), because the empty session is nine tenths of it.
- Python is still ahead on every line except time, and the time figure is dominated by the inventory sessions.
- The new forms were used without being asked for: the leaderboard and inventory programs sort with `by`, the calculator and leaderboard use a format, and the build-order program passes its heap to `heap_push(h, v)` and `heap_pop(h)`; before, the same task kept the heap in a script-level name because a function could not change a list it was given.
- One run failed after: the leaderboard session wrote `"{r:>{rw}}"`, a width taken from a variable as in Python, and got the unknown-format error; it then wrote its own padding functions. That form was added afterwards (see Formats), so the table does not include it.
- The primes session spent its time on runs: the sieve to 3,000,000 takes 4.9 s here. Loop speed is the largest gap left.

The solutions and the usage numbers of all 18 sessions are in the channel's files (`ahsare-dream/ai-wishlist/`), not in the repository.

**2. Time of a helper function that fills a list.**

| Program | Before | After |
|---|---|---|
| `xs = put(xs, i)` 20,000 times, with a map count (the only way before) | 3.99 s | 0.08 s |
| `put(xs, i)` 200,000 times and 200,000 map counts (the new way) | did not change the list | 0.84 s |

Before, every call copied the list, so the time grew with the square of its length. This is the one change of this round that moves something by more than a few percent.

## What was verified, and what was not

- `cargo test -p ahsare-lang` with clang required: 239 passed, 0 failed. This includes the differential tests that compile programs with the dynamic C runtime under AddressSanitizer and UndefinedBehaviorSanitizer and compare every line with the interpreter, now also for the programs of this round (`v5_tests.rs`).
- `scripts/native_equivalence.py` on the release build: 38 programs matched, among them the call-depth and loop-limit cases at the real limits.
- The browser build: `web/test.mjs`, 147 checks, with new cases for its own limits. The first run of a page was also checked in separate Node processes with the usual stack, half of it and a quarter of it: an error every time, never a failed module.
- A compiled program with a heavy recursive function 490 calls deep ran with a 256 KiB main-thread stack.
- **macOS and Windows:** not run while this was a branch; the automatic tests then ran on Linux, macOS and Windows for the pull request that merged it (all ten checks passed, 238 or 239 language tests on each system), which also compiled and ran the Windows part of the large-stack thread for the first time. One fix was needed, in the browser build: a field that build does not read.
- **Not measured:** more than one session per task. Six sessions per arm show direction, not a precise size.

## What changed for existing programs

- A function that changed a list, map or record it was given used to change a copy. Now the caller sees the change. A program that relied on the copy (changing a parameter as scratch space) behaves differently: it should copy first (`work = xs`).
- A program that expected the errors at 64 calls or 1000000 iterations gets them at 1000 and 10000000.
- A name set on both ways of an `if` used to be unknown after it; that program was an error before and runs now.
- `"{x:...}"` used to be a parse error with a hint; `by` and `göre` after a value used to be a parse error.

## Open decisions

- **`for row in grid: row[0] = 1`** still changes a copy. Changing it would make the loop variable a second name of the element, which the rule above avoids. `grid[i][j] = v` is the way.
- **`{2.5:.0f}` is `3`**, as `round(2.5)` is. Matching Python's `2` would need a second rounding rule.
- **Formats left out:** thousands separators (`{n:,}`), percent, exponent form, a sign flag. Each is an error that lists the supported forms.
- **The loop limit** is still one fixed number.
- **The browser's limits** are a measurement on one engine (V8), with a factor of two kept free.

## Not done

Function values and lambdas, default and keyword arguments, reading standard input, Int keys in maps, and `match`. Loops were two to four times slower than Python's on large inputs ([bench/collections](../bench/collections/README.md)); the sixth round ([DESIGN_V6.md](DESIGN_V6.md)) measures that on eleven programs and narrows it.
