# Ahsare 0.4, eighth round: instruction lists and numbered record fields

> **Türkçe özet:** Bu tur, yedinci turdan sonra Python'dan yavaş kalan dört programı (`fib`, `records`, `wordcount`, `strings`) hedef alır; dile hiçbir şey eklemez ve hiçbir programın çıktısını değiştirmez. İki şey değişti: bir kaydın alanları artık sıra numarasıyla tutuluyor, ve fonksiyon gövdeleri ile döngüler çalışmadan önce kısa bir komut listesine çevriliyor.
> - Dört hedef program (on beşer koşunun ortancası, aynı makine): `records` ve `wordcount` 2,7 kat, `fib` 1,7 kat, `strings` 1,15 kat hızlandı.
> - Python 3.13 ile karşılaştırma: `records` (Python'un süresinin 0,9 katı) ve `wordcount` (0,6 katı) artık Python'dan hızlı; `fib` (ortancada 1,1, en iyi koşuda 1,0) ve `strings` (1,0) Python'la başa baş. Öbür yedi program da 1,1 ile 1,7 kat hızlandı; yavaşlayan yok.
> - Altı görev programında fark küçük: asal sayılar yüzde 10, labirent yüzde 7 hızlandı; öbür dördü değişmedi (süreleri programın açılışından geliyor).
> - Eski ve yeni yorumlayıcı 6000 rastgele programda, sınırları zorlayan 51.948 programda ve depodaki 80 programda aynı çıktıyı, aynı hata iletisini ve aynı çıkış kodunu verdi. Tarayıcı sürümü de eskisiyle aynı sonucu veriyor; bu karşılaştırma bir hatayı birleştirmeden önce yakaladı (aşağıda).
> - Kütüphaneyi Rust'tan kullananlar için bir değişiklik var: `Value::Model` artık bir `Record` taşıyor (aşağıda "For Rust hosts").
> - Yapılmayanlar "Not done" başlığında: metnin uzunluk sınırı yine yok; `print`, metot çağrıları ve liste kurma ifadeleri hâlâ eski yoldan çalışıyor.

First released in 0.4.0-alpha.8.

## Why

The seventh round ([DESIGN_V7.md](DESIGN_V7.md)) brought seven of the eleven loop programs to CPython's time or below and left four slower: `fib` (1.5 times), `records` (2.2 times), `wordcount` (1.3 times) and `strings` (1.1 times). It named two changes under "Not done" that it had left out, the layout of records and an instruction list. This round makes both.

## Where the time went

Instruction counts under callgrind on main at `daf84d2`, the four programs as they stand in `bench/loops`:

- **`fib`, 1593 million.** No single place. Each of the 1.66 million calls walks about twenty tree nodes, and every node is a Rust call with its own nesting check and its own `Result` on the way back.
- **`records`, 2262 million.** A field read or write looked the field up by its text in a sorted map; each of the 600,000 helper calls took a record out of its list, lent it and put it back through the general path for places.
- **`wordcount`, 2233 million.** `m[w] = (m[w] else 0) + 1` is two lookups by text, a call of the small function `else` is lowered to, a `try` and a store; the key `"w{i % 5000}"` is built through the general text formatter.
- **`strings`, 1890 million.** The same formatter, `split`, `int` and `+=` on a text.

So the cost was spread over many small steps; no one of them was more than a fifth of a program.

## What changed

### Record fields by number

A record used to hold its model's name as a `String` and its fields in a sorted map from name to value. It now holds a shared *shape* (the model's name and the field names, kept once for all records of a model) and one value per field, in the order of the names. A program's field names are kept once, so finding a field is a walk over the shape's few names comparing addresses, then an array read; a name that comes from elsewhere (a host, JSON) is compared by its text. The order in which a record prints, compares and is walked is the sorted order of field names, as before.

This alone took about 8% off `records`.

### Instruction lists

`resolve.rs` still builds the resolved tree. `vm.rs` is new: once per installed program it turns each function body, the script and each route into a list of small instructions (16 bytes each) that one loop runs. A local name is a place in the frame, as in the seventh round; the values an expression is working on are places right after them, chosen when the list is built, so the arguments of a call are already where the called function's frame starts.

A call from one list into another does not call the loop again: the loop notes where to go back to and goes on with the called body. A call costs no native stack.

What a program can observe is still defined by the tree walker in `eval.rs`, and the list keeps to it by construction:

- **Anything without an instruction goes to the tree walker as it is**, at its nesting level: `print`, method calls, comprehensions, lending calls other than the shape below. The two share one frame layout, so they call each other freely.
- **The nesting limit is not counted in the list.** Each list knows the deepest level any of its nodes stands at. It runs only when that level is under the limit from where it is entered; otherwise the tree walker runs the body and stops at the exact node, with the same error. So a program stops at the same place in both.
- **The call limit and the loop limit are counted at the same points** as before, and an error carries the line of the innermost statement around the instruction that raised it.
- **Operands are read in the tree walker's order.** A name is read late, where it is used, only when nothing evaluated in between can change it.
- **`ahsare trace` runs the tree walker**, so a trace is what it was.

### Shapes with an instruction of their own

Four shapes that loop programs are made of have an instruction that answers the plain case and falls through to the general instructions for every other case, so every error is the old error:

- **A call that lends one item of a list**, `f(v, xs[i])` where `f` changes its last parameter: the item is moved out of the list, the call runs in the loop, and the item goes back when the call ends, also when it ends with an error. An index out of range, a root that is not a list, a function that changes more than that parameter: the general lending call.
- **A count kept in a map**, `m[k] = (m[k] else d) + n`: when the map is not shared, the key is there and holds an Int, and the sum does not overflow, the number is changed in place. A missing key, a shared map, a Float, an overflow: the general instructions.
- **A text with holes**, `"w{i % 5000}"`: the pieces are appended to one buffer in order; an Int and a text are appended directly, anything else through the formatter that was used before (which is also what refuses a secret).
- **`a[i][k]`** on a list of lists reads the item without first copying the inner list out.

A read of a list item that is an Int, a field read and a field write on a record in a local place are answered in the loop as well.

`split` with a one-character separator searches for a character instead of a text.

## Measurements

From [bench/loops](../bench/loops/README.md): median of fifteen runs each (three passes of five, one after another), release builds, one Linux x86-64 machine, CPython 3.13. "Before" is main at `daf84d2` (the seventh round). The machine is not the one of the seventh round's table (it is about one and a half times faster), so compare within this table.

| Program | Before | After | Python | Speed-up | After / Python |
| :--- | ---: | ---: | ---: | ---: | ---: |
| `bubble` | 0.21 s | 0.15 s | 0.25 s | 1.36x | 0.6x |
| `calls` | 0.13 s | 0.10 s | 0.16 s | 1.35x | 0.6x |
| `collatz` | 0.73 s | 0.45 s | 1.20 s | 1.60x | 0.4x |
| `fib` | 0.16 s | 0.10 s | 0.09 s | 1.68x | 1.1x |
| `mandel` | 0.18 s | 0.16 s | 0.17 s | 1.12x | 0.9x |
| `matmul` | 0.17 s | 0.10 s | 0.22 s | 1.70x | 0.4x |
| `records` | 0.18 s | 0.07 s | 0.08 s | 2.68x | 0.9x |
| `sieve` | 0.91 s | 0.75 s | 0.79 s | 1.20x | 1.0x |
| `strings` | 0.13 s | 0.11 s | 0.11 s | 1.15x | 1.0x |
| `sumloop` | 0.17 s | 0.15 s | 0.34 s | 1.15x | 0.4x |
| `wordcount` | 0.23 s | 0.08 s | 0.14 s | 2.73x | 0.6x |

Instructions executed under callgrind, before and after: `records` 2262 million to 1023 million; `wordcount` 2233 million to 1028 million; `strings` 1890 million to 1653 million; `fib` 1593 million to 1549 million.

**What moved:**

- `records`, 2.7 times faster, from 2.3 times Python's time to 0.9. Most of it is the lending call that stays in the loop and the field writes by number; the layout alone was 8%.
- `wordcount`, 2.7 times faster, from 1.7 times Python's time to 0.6: the count changed in place and the key built without the formatter.
- `fib`, 1.7 times faster, from 1.8 times Python's time to 1.1 by the median and 1.0 by the best run. It is level with Python, not ahead of it.
- The seven programs that were already at Python's time or below gained 1.1 to 1.7 times (`matmul` 1.7, `collatz` 1.6, `bubble` and `calls` 1.35). None got slower.

**What moved little:** `strings`, 1.15 times faster, from 1.1 times Python's time to 1.0. Its time is in `split`, `int` and text building inside the standard library, which this round only touched at the edges.

**A note on `fib`:** it runs almost the same number of instructions as before and takes 0.6 of the time. This machine offers no cycle counters, so the reason is a reading, not a measurement: the tree walker made a Rust call and a return per node and moved 40-byte values through `Result`s, and the loop does neither. The instruction count was a poor guide to time throughout this round; every step was kept or dropped by wall time.

The machine was not quiet: single runs moved by up to a half between passes. By the best run of the fifteen instead of the median, the four are at 0.9 (`records`), 0.7 (`wordcount`), 1.0 (`fib`) and 0.9 (`strings`) times Python's time.

The six task programs of the fifth round (`bench/agent_trial2`), with the solutions a model wrote for them, on the hidden cases of each task; one run is all the cases of a task, each started as its own process; median of ten runs. Every case printed the expected text with both builds.

| Task | Hidden cases | Before | After | Python | Speed-up |
| :--- | ---: | ---: | ---: | ---: | ---: |
| maze | 11 | 89 ms | 83 ms | 218 ms | 1.07x |
| leaderboard | 10 | 31 ms | 31 ms | 259 ms | 1.02x |
| calc | 13 | 57 ms | 58 ms | 183 ms | 0.99x |
| primes | 13 | 1002 ms | 902 ms | 430 ms | 1.11x |
| inventory | 12 | 44 ms | 43 ms | 168 ms | 1.03x |
| build-order | 13 | 62 ms | 61 ms | 298 ms | 1.00x |

Little moved here: primes 1.11 times and maze 1.07 times; the other four are small inputs whose time is 10 to 13 starts of the program.

## What was verified

Old means the release build of main at `daf84d2`; new means this change.

- `cargo test -p ahsare-lang` with clang required: 241 passed, 0 failed (the 240 of the seventh round and one new test that walks each shape above through its plain case and its fall-through cases).
- **Random programs, old against new.** 6000 programs from the generator of the sixth round; standard output, the error text and the exit status were compared. 5998 were the same. The other two are programs that double a text until memory runs out (see the seventh round, "Why some random programs never finish"): both builds die the same way, and only the byte count in the allocator's own message differs. 11 were still running after 40 seconds on both builds.
- **Programs at the limits.** The 24,432 generated programs of the seventh round (a call, a block or an expression just below, at and just above each limit), and 27,516 new ones that put the shapes of this round there (a lent list item, a count in a map, a text with holes, `a[i][k]`, record fields, each also with an index out of range, a missing key and the call limit): the same output and the same error from both builds, in the native build and, with the browser's smaller limits (24,624 and 27,564 programs), in the browser build.
- Every `.ahs` file in the repository (80), the hand-written edge cases of the earlier rounds and 21 new ones: the same output from both builds.
- `ahsare trace` on 2000 random programs, with the times removed: the same trace (but for the one out-of-memory program above).
- `scripts/native_equivalence.py` on the release build: no mismatch between the interpreter and compiled programs.
- **The browser build** under `-D warnings` and `web/test.mjs`, 153 checks; the old and the new browser builds against each other on 1989 random programs that end by themselves, and on the limit programs.
- Peak memory on the loop programs and on the deepest limit programs is the same or lower.
- The automatic tests on Linux, macOS and Windows ran on the pull request that merged this.

### A fault the browser comparison caught

The first browser build of this round read `xs[n]` wrongly for an `n` of 2^32 or more: the new short path for an Int item turned the Int into a list position before checking it, and a position has 32 bits in the browser build, so 2^62 became 0 and the read returned the first item instead of failing. The native build has 64-bit positions and was never wrong, which is why no native test saw it. One of the 2000 random programs differed between the old and the new browser build and showed it. The four places that turn an Int into a position now check the Int first, and `web/test.mjs` has six checks that read and lend with indexes of 2^32, 2^32 + 1 and 2^62.

## What changed for existing programs

Nothing that a program can see: the same output, the same errors, the same limits. No version number was changed by this round.

## For Rust hosts

One public type of `ahsare-lang` changed.

- Before: `Value::Model { name: String, fields: Arc<BTreeMap<String, Value>> }`.
- Now: `Value::Model(Record)`. `Record` is exported from the crate root next to `Value`.
- `Record::new(name, fields)` builds one from a `BTreeMap<String, Value>`.
- `record.name()` is the model's name; `record.get("field")` and `record.get_mut("field")` read and change one field; `record.fields()` walks `(name, value)` pairs in the sorted order of names; `record.values()` is the values in that order; `record.len()` and `record.is_empty()`.
- A pattern `Value::Model { name, fields }` becomes `Value::Model(record)` with `record.name()` and `record.get(..)`.

Nothing else in the public interface changed: `AhsareInterpreter`, `eval_fn`, `logs`, the checker and the JSON reports are as they were, and a record still encodes to the same JSON.

## Not done

- **Text has no length limit**, as in the seventh round: `s += s` doubles a text until memory runs out. A cap would change the language and was not asked for.
- **`print`, method calls (`xs.push(v)`, `s.split(" ")`), comprehensions and the other lending calls** (method calls were made lighter and list-building with a literal item quicker in the ninth round, [DESIGN_V9.md](DESIGN_V9.md)) are still run by the tree walker from inside the list. A loop made mostly of those gains less.
- **The count-in-a-map instruction matches one written shape.** `m[k] += 1` on a key that is known to be there never needed it; a count written another way (through a helper, or with `m.get`) takes the general path.
- **Maps keep their sorted layout** (`BTreeMap`), which is what fixes the order a map prints in.
- **Declared globals** keep their map behind the table, and built-ins are still found by name inside the standard library.
- `xs = add(xs, v)` still copies once per call, as before.
