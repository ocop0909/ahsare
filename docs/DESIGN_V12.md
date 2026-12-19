# Ahsare 0.4, twelfth round: `ahsare build` makes every kind of program fast, not only the ones made of whole numbers

> **Türkçe özet:** Bu tur `ahsare build` komutuyla ilgili: programı makine koduna çevirip tek başına çalışan bir dosya üretir.
> - **Önceki durum.** Derleyici vardı ama yalnız tamsayılardan oluşan programlarda hızlıydı. Liste, metin, sözlük, kayıt ya da ondalık sayı kullanan bir programda yorumlayıcıyla aynı hızda, iki programda yorumlayıcıdan 25 ila 31 kat yavaştı.
> - **Şimdi.** On bir ölçüm programının hepsi Python'dan hızlı: en azı 3,6 kat (sözlükte kelime sayma), en çoğu 83 kat (tamsayı döngüsü). Yedi programda önceki derleyiciye göre 2 ila 214 kat hızlanma var; yalnız tamsayı kullanan dört program zaten hızlıydı ve aynı kaldı.
> - **Nasıl.** İkinci bir derleyici yazılmadı. Var olan derleyici, programın tamamına bakıp her değişkenin hep tamsayı, hep ondalık ya da hep doğru/yanlış olduğunu çıkarıyor ve onları düz makine sayısı olarak tutuyor; listeden ve kayıttan okurken kopya çıkarmıyor; sözlük artık anahtarı doğrudan buluyor.
> - **Çıktı aynı.** Derlenmiş program yorumlayıcıyla aynı çıktıyı verir, aynı sınırlarda aynı iletiyle durur. Bilinen farklar "Differences that remain" başlığında tek tek yazılı; hiçbiri bu turda doğmadı.
> - **Hata metinleri.** Derlenmiş program dokuz tür yanlışta (olmayan yöntem, yanlış türde anahtar, aralık sınırı, tekrar sayısı gibi) yorumlayıcıdan başka sözcüklerle hata veriyordu; bu eskiden beri böyleydi, bu turdaki tarama buldu ve dokuzu da yorumlayıcının sözcüklerine getirildi.
> - **Dosya okuma ve yazma** (`file_read`, `file_write`) artık derleniyor; yapay zekâ denemesindeki altı görev programının altısı da derlenip gizli testlerin tamamını geçiyor.
> - **Nerede çalışır.** Linux, macOS ve Windows'ta, makinede `clang` kuruluysa. Tarayıcıda yalnız yorumlayıcı vardır. `ahsare run` (yorumlayıcı) hiçbir yerde değişmedi.
> - **Derlenmeyenler.** `secret` değerler, `view`/`route` bildirimleri, `table_*` ve `tensor_t158_bench` yerleşikleri. Bunları kullanan program derleme sırasında açık bir iletiyle reddedilir ve yorumlayıcıyla çalışır.
> - **Eksik kalan.** Derleme bir saniye kadar sürer (uzun programlarda daha çok); çok büyük listelerde (üç milyon elemanlı elek) kazanç 7 kat ile sınırlı, çünkü liste elemanları hâlâ 16 baytlık kutularda duruyor.

Not released yet: in `main` after 0.4.0-alpha.8.

## Why

`ahsare build file.ahs` has existed since 0.3: it writes C and has `clang` compile it. It had two paths. A program made only of `Int` and `Bool` took the typed path and ran at the speed of C. Every other program (a list, a text, a map, a record, a `Float`) took the dynamic path, where every value is a 16-byte tagged box with a reference count, every `+` is a call into the runtime, every read of a variable counts a reference up and down, and a `try` registers every local on a stack.

Measured before this round, on the eleven loop programs of `bench/loops`, the dynamic path was at most 1.6 times ahead of the interpreter on four programs, behind it on `mandel`, and far behind on two: `bubble` took 3.2 s against the interpreter's 0.12 s, and `wordcount` 2.6 s against 0.08 s. A compiler that is slower than the interpreter on a bubble sort is not something to point at.

So the aim of the round: a program that uses lists, texts, maps and records compiles to code several times ahead of Python, with the output the interpreter gives.

## The route, and the ones not taken

Three routes were open.

1. **A new compiler with its own core language** (LLVM or Cranelift, typed, grown feature by feature). It would start by supporting less than the dynamic path does today, and every feature would have to be written, and proven equal to the interpreter, a second time.
2. **Widen the typed C path** to lists and texts. Same problem: a second implementation of every operation and every error message.
3. **Make the dynamic path specialise.** It already compiles the whole language except the parts listed below, already matches the interpreter on limits and messages, and is already tested on three systems. What it lacks is knowledge: which values are always numbers, which reads cannot be disturbed, which calls cannot fail.

This round takes the third. Nothing is compiled by two implementations, and each fast operation is the inline first case of the runtime operation that was there before, with that operation as its slow case. That is why the output cannot drift: there is one definition of what `a + b` means for two `Int`s (add, stop with `Integer overflow` when it does not fit), and the fast path is that definition written where the compiler can see it.

The typed path is still tried first for `Int`/`Bool` programs; forced through the new path, those four programs run at the same speed (minimum of nine runs: `sumloop` 6.9 ms against 7.0, `calls` 7.2 against 6.5, `fib` 11.7 against 11.2, `collatz` 24.8 against 26.0), so it could be removed later.

## What changed

### 1. Numbers are plain machine numbers

The emitter now works out, for the whole program, how each variable, parameter and function result can be held: `Int` (a C `int64_t`), `Float` (a `double`), `Bool`, or a boxed value. It starts by assuming the best about everything, emits the program, notes every store that contradicts an assumption, lowers that assumption, and emits again until nothing changes (three to ten rounds on real programs; after 48 it falls back to boxing everything). A function called with an `Int` in one place and a text in another gets a boxed parameter; a function always called with `Int`s takes `int64_t` and its calls pass registers.

Arithmetic on plain numbers is the checked instruction (`__builtin_add_overflow` and its kin) with the runtime's error on the rare side. `Float` arithmetic is done with fused multiply-add switched off (`#pragma STDC FP_CONTRACT OFF`), so a result has the same last digit as the interpreter's on every processor.

`mandel` (Float arithmetic on a grid): 99 ms to 4 ms.

### 2. Reads that take no reference

Reading `xs[i]` used to copy the box out of the list and count its reference up, then down. In a statement that cannot disturb the list (no call of a function that could change it, no method that changes its target) the element is now read in place. Which functions are harmless is worked out once for the program: a function that changes none of its parameters in place, assigns no script-level name and calls only such functions.

The same analysis removed the worst case. `counts[w] = (counts[w] else 0) + 1` became a call of a helper function for the `else`; the call made the statement "disturbing", the map was held twice, and the write copied the whole map each time. Now an `else` around an index or a field is a probe that asks the container directly and enters a `try` only when the probe cannot answer.

`bubble`: 3169 ms to 15 ms. That number is the removal of the copying, not a clever sort.

### 3. Maps find a key directly

A map kept its keys sorted in an array and searched it by halving, comparing texts at each step; inserting a new key moved everything after it. It now appends, keeps a hash index beside the array once it has more than eight keys, and sorts lazily at the moments the order can be seen (printing, iterating, `keys`, `values`, `items`, comparing, JSON). The order a program sees is the sorted one, as before.

`wordcount`: 2596 ms to 36 ms (with the previous point).

### 4. Smaller things

- A record field access by name remembers, per place in the program, where the field was in the last record's layout.
- Text built by `"{a} {b}"` is assembled in a buffer on the stack and allocated once; an `Int` is turned into digits by hand, not by `snprintf`.
- `for i in a..b` over plain numbers is a C `for` with the loop limit counted in a register.
- `[x for i in a..b]` reserves its list once.
- A function reachable from no `try` body no longer registers its locals for unwinding. One that contains a `try` keeps every local in memory (`volatile` for plain numbers), because `longjmp` may otherwise bring back a stale register.

### 5. `file_read` and `file_write`

Both are compiled now, with the interpreter's messages: ``file_read failed for `p`: No such file or directory (os error 2)``, `stream did not contain valid UTF-8`, `Expected string argument in ...`. On Windows the words come from the system's own message table, as Rust takes them, and the path is passed as UTF-16.

With them, the six task programs of the agent trial (maze, leaderboard, calculator, primes, inventory, build order), which read their input from a file, all compile.

### 6. Nine mistakes worded as the interpreter words them

Comparing the two engines on programs that catch an error and print it showed that the built program had its own wording for nine kinds of mistake, and had had it before this round. A sweep of 3132 calls, each with a value of the wrong kind inside a `try`, printed a different line in 1199 of them. The runtime now says what the interpreter says:

| Mistake | Built program said | Now, as the interpreter |
| :--- | :--- | :--- |
| a method a number or record does not have | ``Int has no method `.upper()` `` | ``Type Int has no method `.upper()` `` |
| a range bound that is not an `Int` | `Range bound must be an Int, found Float` | `Range bounds must be integers, found Float` |
| `n[0] = 1` where `n` is not a list or map | `Cannot index-assign into Int` | `Cannot index into Int` |
| `m[5]`, `m.contains(5)` on a map | `Map key must be a String, found Int` | `Map key must be a string, found Int` |
| `"ab".contains(5)`, `"a b".split(true)` | `` `Str.contains` expects a String argument, found Int `` | ``Expected string argument in `Str.contains`, found Int`` |
| `"ab".repeat(1.5)` | `` `*` needs an Int count, found Float `` | `` `repeat` needs an Int count, found Float `` |
| a text or list repeated past the limit | `` `repeat` would build too many elements (limit 10000000) `` | `` `repeat` would build 18446744073709551614 elements (limit 10000000) `` |
| two lists joined past the limit | `` `+` would build too many elements `` | `` `+` would build N elements (limit 10000000) `` |
| `true < false` | ``Cannot compare Bool and Bool with `<` `` | ``Cannot apply `<` to booleans`` |

After the change the sweep prints the same 3132 lines on both engines. A program that printed one of the old lines from a built executable prints the interpreter's line now; that is the one visible change to built programs in this round.

## Measurements

One Linux x86-64 machine, 4 cores, clang 18.1.3, CPython 3.13.18, release builds made on that machine. Median wall time of fifteen runs (three passes of five, the four engines one after another), whole process including start-up. "Before" is `ahsare build` of main at `ccefc31`. Reproduce one pass with `python3 bench/loops/time.py --native OLD_AHSARE NEW_AHSARE 5`; it fails if a binary prints something else than the Python twin.

| Program | What it does | Python | `ahsare run` | `build` before | `build` after | After vs before | After vs Python |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: |
| `bubble` | bubble sort of 2000 numbers by index | 302 ms | 124 ms | 3169 ms | 15 ms | 214x | 20x |
| `calls` | a small helper called 1000000 times | 179 ms | 75 ms | 6 ms | 6 ms | same | 28x |
| `collatz` | a `while` with a branch, 100000 starts | 1321 ms | 357 ms | 23 ms | 24 ms | same | 56x |
| `fib` | `fib(30)`, 1664079 recursive calls | 106 ms | 81 ms | 9 ms | 10 ms | same | 10x |
| `mandel` | Float arithmetic on a 200 x 200 grid | 208 ms | 80 ms | 99 ms | 4 ms | 23x | 47x |
| `matmul` | product of two 120 x 120 lists of lists | 205 ms | 76 ms | 67 ms | 11 ms | 5.8x | 18x |
| `records` | 2000 records changed 300 times through a helper | 91 ms | 63 ms | 52 ms | 10 ms | 5.1x | 8.9x |
| `sieve` | primes below 3000000, list writes | 839 ms | 519 ms | 322 ms | 113 ms | 2.8x | 7.4x |
| `strings` | 200000 lines built, split and summed | 136 ms | 90 ms | 66 ms | 32 ms | 2.1x | 4.2x |
| `sumloop` | Int arithmetic, 4000000 inner passes | 406 ms | 125 ms | 5 ms | 5 ms | same | 83x |
| `wordcount` | 500000 words counted in a map | 132 ms | 83 ms | 2596 ms | 36 ms | 72x | 3.6x |

Read plainly:

- **Four programs did not move** (`calls`, `collatz`, `fib`, `sumloop`). They use whole numbers only and were already compiled to plain C by the typed path. Their distance to Python is not this round's work.
- **Seven programs moved**, by 2.1 to 214 times against the previous `ahsare build`. The two largest factors are a fault removed (a whole list or map copied on every write), not a new idea.
- **Against Python every program is now ahead**, by 3.6 times at the least (`wordcount`, `strings`) and 83 times at the most. Before, two of the eleven (`bubble`, `wordcount`) were far behind Python when built.
- **Against the interpreter** the built program is 2.3 times ahead at the least (`wordcount`) and 25 times at the most.
- **The weak end is real.** `strings` and `wordcount` spend their time allocating small texts and hashing them; `sieve` writes three million 16-byte boxes. A list of `Bool`s held as bytes would take `sieve` further; it is not done.
- **Start-up** of a built program is about 1 ms (the interpreter: 2.4 ms, Python: 13 ms). A program that runs for a few milliseconds is ahead of Python mostly by that.
- **Building costs time**: 0.7 s for a small program, 1 to 3 s for the task programs below, 13 s for a 13 KB machine-generated program at `-O3`. `ahsare run` starts at once. Build for a program that will run long or often.

The six task programs of the agent trial on their hidden cases (10 to 13 cases each; the sum over the cases, median of five runs; each case is one process that reads a small file):

| Task | Cases | Python | `ahsare run` | Built | Built vs Python |
| :--- | ---: | ---: | ---: | ---: | ---: |
| maze | 11 | 314 ms | 112 ms | 47 ms | 6.7x |
| leaderboard | 10 | 337 ms | 42 ms | 20 ms | 16x |
| calc | 13 | 235 ms | 74 ms | 40 ms | 5.8x |
| primes | 13 | 544 ms | 761 ms | 159 ms | 3.4x |
| inventory | 12 | 235 ms | 63 ms | 25 ms | 9.2x |
| build order | 13 | 342 ms | 75 ms | 31 ms | 11x |

All 72 cases print the expected text on all three. Five of the six tasks are small; most of their distance to Python is start-up (2 to 4 ms per case against 18 to 34 ms). `primes` is the one with real work, and the one where the interpreter is behind Python; built, it is 3.4 times ahead.

The interpreter itself was timed old against new on the eleven programs (fifteen runs) because unrelated code has moved its speed before: the fastest runs differ by less than 3% either way.

## What was checked

- **The crate's tests** with the native tests required (`AHSARE_REQUIRE_CLANG=1 cargo test -p ahsare-lang`): all 280 passed. The native differential tests build with `-Werror` and run under AddressSanitizer and UndefinedBehaviorSanitizer on Linux.
- **New tests** (`aot_dyn_fast_tests.rs`): 9 programs and 21 failing programs written for the new paths (a number that turns into a text half-way, a parameter that is `Int` in one call and `Float` in another, overflow in every operator, a variable changed inside a `try` that fails, an `else` around every kind of read, recursion to the call limit, the loop limit inside a comprehension), the file built-ins, and one program with a call for each of the nine wordings above. Each compares every printed line and the first line of the error with the interpreter.
- **`scripts/native_equivalence.py`** now also builds the eleven loop programs and four more failing programs: 56 programs, 54 matched, 2 not compiled (as before: `tensor_t158_bench`, `secret`), 0 mismatched.
- **Random programs**, interpreter against built program (exit status, every line, first error line): 1650 programs from the generator of the earlier rounds. 1000 ran on the build before the file built-ins and the wording change, 300 after the file built-ins, 150 more under AddressSanitizer and UndefinedBehaviorSanitizer (no report), 200 on the final build. About one in nine is refused by the checker or uses `secret` and is not built. Of the 1482 that were built and finished, 8 differed (and one more did not finish under the sanitizers), and every one of them is the text length limit of the next section (a text doubled in a loop: the built program stops at 40 MB, the interpreter runs out of memory).
- **Edge programs** of the ninth round (written to sit on limits and type mistakes): a sample of 740, of which 373 are built. 66 printed a different line, all of them one of the nine wordings above, and all of them the same on the build before this round. After the change, on the final build: 371 the same, 0 different, 2 that finish on neither engine in the time allowed.
- **Mistakes of kind:** the sweep of 3132 calls described above, 0 lines different.
- **Not checked here:** macOS and Windows beyond the automatic tests of the pull request; `gcc` (the generated C is C99 with two clang/gcc built-ins, and only clang is tested).

## Differences that remain

None of these was introduced by this round; the first two were found by it. They hold for main before it as well.

1. **Text has a length limit only when built.** A text over 40,000,000 bytes stops a built program with `String too long (N bytes)`; the interpreter goes on until memory runs out (or stops with another error first). Found by random programs that double a text in a loop.
2. **A declared script variable read before its line through a function.** `var first = peek()` above `var later = 5`, where `peek` reads `later`: the interpreter stops with ``unknown symbol `later` ``, a built program reads 0.
3. **The report after the error line.** A built program prints the `error:` line only. The source line, `= here:`, `= called from` and `= fix:` (eleventh round) are the interpreter's. To repair a program, run it with `ahsare run`.
4. **Expression nesting** (20000) is bounded by the interpreter alone, as before.
5. **Files:** a file over 40,000,000 bytes is refused by the text limit above; on Windows an empty path may be reported with other words than the interpreter's.

## Where it runs

| | `ahsare run` | `ahsare build` |
| :--- | :--- | :--- |
| Linux, macOS, Windows | everything, unchanged | needs `clang` on the machine; the result is one executable with no dependency on Ahsare |
| Browser | everything, unchanged | not there (no C compiler in a page) |

What `ahsare build` refuses, with a message that names the line and says to use `ahsare run`: `secret` values, `view` and `route` declarations, and the built-ins `table_insert`, `table_all`, `table_count` and `tensor_t158_bench`. Everything else in the specification compiles, contract lines included.

## Not done

- **Lists of plain numbers.** A list still holds 16-byte boxes. A list known to hold only `Bool` or `Int` could hold them bare; that is the rest of `sieve` and part of `matmul`.
- **`ahsare run --native`**: build, cache and run in one step, so that nobody has to choose. Today it is two commands.
- **Build time** of long programs (the C compiler's time, at `-O3` with debug information).
- **No C compiler on the machine**: `ahsare build` then has nothing to offer. A backend that writes machine code itself (the JIT's Cranelift) could take over the same specialised form; that is the larger step this round prepares but does not take.
- The typed path and the JIT still accept only `Int`/`Bool` programs; with the new path at the same speed, the typed path is now redundant and can be removed in a later round.
