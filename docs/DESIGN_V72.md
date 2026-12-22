# Ahsare 0.4, seventy-second round: built programs on every core

> **Türkçe özet:** `ahsare build` ile makine koduna çevrilen programlar da artık bütün çekirdeklerde çalışıyor.
> - **Yapılan.** Otuz sekizinci turda yorumlayıcının bulduğu bağımsız işler (dışarıda hiçbir şeyi değiştirmeyen fonksiyonları çağıran liste üreteçleri ve `for` döngüleri) derlenen programda da bütün çekirdeklere dağıtılıyor. Yeni olarak `map(f, xs)`, `sum(f(x) for x in ..)` gibi biçimler ve çağrısı bir `if` altında olan döngüler de alınıyor: koşul da işçide hesaplanıyor, çağrı yalnız koşul tutan turlar için yapılıyor. Yalnız tam sayı kullanan Ahsare programları da paralel iş varsa çok çekirdekli yola geçiyor.
> - **Yolda düzeltilenler.** Derlenen programda fonksiyon içinde `i += 1` yapılan sayaç düz sayı yerine kutulu değer tutuluyordu (talimat sayısı yarıya indi). Python'un `a % b` işlemi üç bölme yerine tek bölmeyle yapılıyor. `global` ile bir genel adı değiştiren Python fonksiyonu artık "hiçbir şeyi değiştirmeyen" sayılmıyor (yorumlayıcıda da).
> - **Ölçülen.** 4 çekirdekli makinede, derlenen programlar, bir önceki sürümün derlediği programa göre: asal sayı üreteci 1,61 s'den 0,26 s'ye (6,1 kat; Python 29,8 s), aynı iş `for` döngüsüyle 1,60 s'den 0,31 s'ye (5,2 kat), Mandelbrot 216 ms'den 57 ms'ye (3,8 kat), ızgara 38 ms'den 14 ms'ye, kelime sayma 1,34 s'den 0,55 s'ye. Çıktı her zaman tek çekirdekteki ile aynı; 2100 rastgele programda derlenen ve yorumlanan 0 fark, bellek ve yarış denetleyicileri (ASan, UBSan, TSan) temiz.
> - **Sınır.** macOS'ta derlenen programlar şimdilik tek çekirdek. Tek çekirdekli makinede, yalnız tam sayı kullanan ve paralel işi olan bir Ahsare programı eskisinden yaklaşık yüzde 10 yavaş çalışır.

First released in 0.4.0-alpha.10.

## Why

Round thirty-eight (`docs/DESIGN_V38.md`) made the interpreter find independent work and spread it over every core with the one-core meaning kept exactly. Since round sixty-seven, `.py` programs build to machine code too, and a built program is 5 to 50 times faster than the interpreter on one core; it still used one core. A model writes `[score(x) for x in items]` or `for n in range(..): if is_prime(n): ..` without thinking of threads, and the four, eight or sixteen cores of the machine sat idle under the fastest form of the program.

## What is taken

`par.rs` gains `aot_rewrite`, run by the dynamic C backend (`aot_dyn.rs`) on a copy of the program. It uses the same analysis of functions that change nothing as the interpreter (round thirty-eight), with one correction for both engines: `x = ..` in a function without a `let x` before it gives the script's `x` a value (Python's `global x` is written so), so only a `let` (and a `for` variable) now makes a name a function's own. Before, a function that counted calls in a script name was taken as changing nothing; 4 of 300 random programs showed it when every call was forced onto threads.

**Comprehensions.** `[item for x in xs if cond]` with one variable, whose item and condition change nothing and call a function of the program: the item becomes `__par_item_N(x, captured..)` and the condition `__par_cond_N(x, captured..)`. Comprehensions inside are rewritten first; an outer one whose item holds an inner one is taken too, and the inner one then runs on one core inside each worker. `map(f, xs)` is a comprehension from the Python front end on (its variable is a generated `__hN`, now accepted), and so are `sum(f(x) for x in ..)`, `max(..)`, `min(..)`, `any(..)`, `all(..)` over a generator.

**`for` loops over a range.** A `for x in a..b` (`range(..)`) loop without `break` or `return` whose body makes, on every pass, a call that changes nothing and reads only `x` and names the body leaves alone (the rule of round thirty-eight, `loop_fit`): the call becomes `__par_loop_N(x, captured..)`. New in this round, for built programs: when no such call is made on every pass, the first such call made under an `if` among the body's statements whose condition is just as steady (changes nothing, reads only `x` and names the body leaves alone) is taken, and the condition becomes `__par_lcond_N(x, captured..)`. Workers work out the condition first and make the call only where it holds, so no call is made that the loop would not make.

Nothing is taken inside a function that can reach itself through its calls, as in round thirty-eight.

## Built code

**A comprehension** gets, besides its usual loop, a context struct (start of the range or the list walked, and the captured values) and a worker `ahs_pw_K(ctx, i, &out)` that returns whether the element is kept. The comprehension is emitted as

```c
if (fit) { AV made = ahs_par_list(n, ahs_pw_K, &ctx); out = made; } else { ..the usual loop.. }
```

`fit` holds when every captured value and every script name the functions read can be read by several threads at once: numbers, bools and texts (a text's character offsets are worked out before threads start, as they are filled in on first use); a list walked must also have such elements, and two or more threads must be at hand.

**A loop** gets a context, a list `pre` with the calls worked out ahead and its start, and at the top of each pass

```c
if (use && pass - base >= pre.len) { pre = ahs_par_window(n, pass, ahs_pw_K, &ctx, &use); base = pass; }
```

The marked call reads `pre[pass - base]` where the part reaches; else the loop makes the call as written in the program. `ahs_par_window` works out the next part (32 passes a thread at first, growing with the position up to 32,768) up to the first call that fails; a pass whose call failed makes it again in the body, where the error is the program's as on one core.

**Running** (`aot_runtime.c`, "every core"): the first elements run on the program's thread, the clock read only at the 1st, 2nd, 4th, 8th.. element; after 200 µs, when what is left is estimated at 2 ms or more, the rest is cut into blocks (elements / (threads × 16)) taken from a shared counter by `threads - 1` new threads, each with the program's 256 MB stack, and by the program's thread. Each block runs under a `try` frame of its own; an element that fails stops later blocks and is run again in order on the program's thread, so the report, and what a `try` in the program catches, are one core's. Results are kept in rooted lists, so a caught error leaks nothing. `AHSARE_THREADS` sets the number of threads (1 turns this off), `AHSARE_PAR_EAGER=1` spreads at once; both as in the interpreter.

What threads share and what they do not: the call depth, the `try` chain, the root stack, the key scratch and a few caches are thread-local (`_Thread_local`); reference counts change atomically while threads run (`ahs_par_on`), through out-of-line functions so the one-core path stays as short as before; a worker reaching a built limit (text length) stops with a plain failure that is then raised in order on the program's thread.

**Which backend.** Programs of whole numbers and bools took the typed backend (plain `int64_t`, one core). When `aot_rewrite` finds parallel work, such a program now takes the dynamic backend, which is about 10% slower on one core and runs on every core (`threads_pay` in `aot.rs`). On macOS built programs stay on one core for now (`AHS_PAR_OK 0`: thread-local variables there go through a function call on every use), and the typed backend keeps its programs.

## Two fixes on the way

- **`i += 1` in a function.** `x += v` on a name that holds a whole value goes through `ahs_append_place` (round ninety-one: a text owned by one name grows in place). The test asked whether the name's kind was *not* a plain number, and in the first pass of the inference every kind is still unknown, so the name was made a whole value for good. A counter in a `while` loop of a function (`i = 2; while i * i <= n: .. i += 1`) was boxed in every built program. The test now asks for a whole value. `is_prime` in a built `.py` program: 362 to 199 million instructions.
- **Python's `a % b`.** The Python front end writes it `((a % b) + b) % b`. On two whole numbers the built code now makes one division (`ahs_i_floormod`) with the same errors (`Modulo by zero`, and `Integer overflow` where `+ b` overflows, as the three steps give). Checked on 225 pairs of edge values against the interpreter and the previous build: the same.

Together with `ahs_append_place` adding two whole numbers in place without a call, these make the one-core built `primes.py` 1.61 s to 0.83 s.

## Measured

4 cores (cloud machine, clang 18), built programs, fastest of 5, ms. "Before" is the build of the previous `main`, "1 thread" this build with `AHSARE_THREADS=1`.

| program | Python | before | 1 thread | 4 threads | before / 4 threads |
|---|---|---|---|---|---|
| bench/parallel/primes.py | 29,754 | 1,608 | 829 | 262 | 6.1 |
| bench/parallel/primes_loop.py | 24,837 | 1,596 | 719 | 307 | 5.2 |
| bench/parallel/primes.ahs | | 786 | 755 | 240 | 3.3 |
| bench/parallel/primes_loop.ahs | | 712 | 791 | 311 | 2.3 |
| bench/parallel/mandel.py | 9,615 | 216 | 211 | 57 | 3.8 |
| bench/parallel/mandel_loop.py | 8,222 | 216 | 211 | 60 | 3.6 |
| bench/parallel/grid.py | 783 | 38 | 42 | 14 | 2.7 |
| bench/parallel/wc.py | 831 | 1,340 | 1,201 | 554 | 2.4 |
| bench/parallel/wc_loop.py | 754 | 1,019 | 1,180 | 565 | 1.8 |

On one core nothing slowed down that can be told from noise: the 22 programs of bench/loops (`.ahs` and `.py`) built before and after give the same fastest times.

## Checked

- 2,100 random programs (generators in the round's working files: comprehensions, loops with and without `if`, `map`, functions that print, change script names or lists, fail, recurse), interpreter against built program with every parallel site forced onto threads (`AHSARE_PAR_EAGER=1`): 0 different; 128 of them under ASan and UBSan: 0 different, no finding.
- TSan on the parallel benchmarks and on programs with texts, maps and classes: no race.
- The crate's tests, the native equivalence script, the browser build and the CLI tests.

## Not done

- macOS built programs use one core.
- Loops over a list or a map (not a range) in built programs, `while` loops, and loops whose call is under two `if`s.
- Nested parallel work: a site inside a worker runs on one core.
- The interpreter does not yet take a call under an `if` in a loop.
