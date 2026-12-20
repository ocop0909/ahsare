# Ahsare 0.4, thirty-eighth round: every core, with no change to the program

> **Türkçe özet:** Program hiç değiştirilmeden bütün işlemci çekirdeklerinde çalışıyor.
> - **Yapılan.** Ahsare program yüklenirken hangi fonksiyonların dışarıda hiçbir şeyi değiştirmediğini (ekrana yazmadığını, dosyaya yazmadığını, dışarıdaki bir listeyi ya da değişkeni değiştirmediğini) kendisi buluyor. Böyle bir fonksiyonu çağıran liste üreteci (`[f(x) for x in xs if g(x)]`) bütün çekirdeklere dağıtılıyor. Böyle bir fonksiyonu her turda çağıran `for` döngüsünde çağrılar parça parça önceden, bütün çekirdeklerde hesaplanıyor; döngünün gövdesi yine sırayla, tek çekirdekte çalışıyor. Python yazımında da Ahsare yazımında da geçerli.
> - **Nasıl.** Çıktı, sırası, sözlüklerin sırası ve hata raporu tek çekirdekteki ile birebir aynı: sonuçlar sıraya göre birleştirilir; bir eleman hata verirse o eleman ana iş parçacığında yeniden çalıştırılır ve tek çekirdekte çıkacak rapor çıkar. Kısa işler iş parçacığı açmaz: ilk elemanlar sırayla çalışır, kalan iş birkaç milisaniyeyi geçecekse dağıtılır. Döngü gövdesi listeleri yerinde değiştiriyorsa daha sıkı kurallar var; `break` ya da `return` olan döngülere dokunulmaz.
> - **Ölçülen.** 4 çekirdekli makinede, yorumlayıcı, tek çekirdeğe göre: asal sayı üreteci 1,90 s'den 0,63 s'ye (3 kat; Python 18,0 s), aynı iş `for` döngüsüyle 1,70 s'den 0,81 s'ye (2,1 kat), Mandelbrot 178 ms'den 59 ms'ye (3 kat; Python 5,0 s), 200 dosyada kelime sayma 648 ms'den 276 ms'ye (2,3 kat; Python 560 ms). Eski ve yeni sürüm binlerce programda aynı çıktıyı veriyor; 2000 rastgele programda üç kipte (tek çekirdek, her zaman paralel, otomatik) 0 fark.
> - **Sınır.** Yalnız yorumlayıcıda çalışır; `ahsare build` ile yapılan program ve tarayıcı hâlâ tek çekirdek. Bir döngü erken biterse önceden hesaplanan birkaç çağrı boşa gitmiş olur (en çok yapılan işin iki katı kadar).

Not released yet: in `main` after 0.4.0-alpha.9.

## Why

He asked for radical, accelerating work rather than more Python compatibility. The machine every program runs on has several cores and Ahsare used one. Languages that use all of them make the programmer say so: Rayon's `par_iter()`, Chapel's `forall`, Julia's `Threads.@threads`, Mojo's `parallelize`. A model writing a program does not add those words unless asked, and a wrong one (a `forall` over a loop that is not independent) gives wrong answers that nothing reports. Ahsare already knows what a function touches: capabilities (`uses Files`, `uses Net`) since round three, and the interpreter's values became `Send + Sync` in round thirty. So the interpreter can find the independent work itself and keep the one-core meaning exactly.

## What is taken

`par.rs` reads the whole program once, after the Python front end and before name resolution.

**Functions that change nothing.** A function is *safe* when, also through every function it calls (found by a fixed point over the call graph):

- it gives values only to its own parameters and locals, never to a script name (`global`, `nonlocal`, `var` at the top),
- it changes in place (`append`, `pop`, `xs[i] = ..`, `p.x = ..`, the set and dict methods that change) only lists, maps and records it made itself or got as a parameter; which parameters it changes is noted, and a call is safe only when it hands those parameters a value of its own making,
- it calls no built-in that reaches outside the program or changes its state: `print`, `log`, writing files, `tool`, tables, the clock, input, `exit`; reading a file is allowed (`open(path)` with no mode or `"r"`),
- its capabilities ask for nothing beyond `Files`.

**Comprehensions.** `[item for x in xs if cond]` whose item and condition are safe and call a function of the program becomes `__par_map(xs, "__par_item_N", "__par_cond_N", [captured])`: the item and the condition are moved into generated functions, the names they read from around them are passed as values.

**`for` loops.** A `for` loop without `break` or `return` whose body always makes a safe call of the program's own function (the first one found in the statements that run on every pass, before any `continue` or `raise`, outside the second side of `and`/`or` and the branches of `a if c else b`) is written as:

```
let __par_it = xs
let __par_pre = []
let __par_b = 0
let __par_k = -1
for x in __par_it:
    __par_k += 1
    if __par_k - __par_b >= len(__par_pre):
        __par_b = __par_k
        __par_pre = __par_pre(__par_it, "__par_item_N", "", [captured], plain, __par_k)
    ... the body, with the call read as
        (__par_pre[__par_k - __par_b] if __par_k - __par_b < len(__par_pre) else f(x))
```

`__par_pre` works out the calls for the next part of the list on every core, up to the first element whose call fails. Parts grow with the position (from 32 elements per thread to 32,768), so a loop that stops early (an error out of the body) has made at most about twice the calls it needed, and memory stays bounded. An element whose call failed is called again by the body itself, where the error is raised or caught as on one core.

The call is taken only when nothing the body does can change what it reads:

- no name the call reads (its arguments, and the script names the function and the functions it calls read) is given a value in the body or changed in place by name;
- when the body changes any list, map or record in place, or calls a function that does, the list walked must be made on the loop line (`range`, a literal, a comprehension, `sorted(..)`, `list(..)`), the call may read no script name through its function, and every element and captured value must be a plain value (number, text, bool) at run time, else nothing is worked out ahead. This covers a change through another name (`al = glob`, then `al[0] = x`).

Nothing is taken inside a function that can reach itself through its calls (`fib`, a tree walk, mutual recursion): each level would run its elements through a generated function, and the count of nested expressions that stops a runaway recursion (`Evaluation nesting too deep`) would no longer be one core's. A comprehension at the top that calls such a function is taken; its elements start the count where the comprehension stands, so a recursion inside one may go a few levels deeper than on one core before that limit, never less. A generated function takes no place of its own in the count of calls.

Python's `for i in ..` is written `for __for_i in ..: i = __for_i` when `i` is used elsewhere; the call then reads `i` and is taken as reading the element.

## Running

`interpreter.rs` (`par_map`, `par_pre`, `par_rest`):

- The first elements run on the calling thread. After 200 µs, if what is left is estimated at 2 ms or more, the rest goes to threads; under 0.5 ms it finishes on the calling thread without looking at the clock again. A list of cheap calls never starts a thread.
- The rest is cut into blocks (elements / (threads × 16)), taken by the threads from a shared counter, so slow and quick elements even out. Each thread has its own interpreter: the same compiled program (shared, read only), its own copy of the script values and the captured values, its own 256 MB call stack as the main thread has, and the main thread's dict order rule. The threads use machine code (`vmjit`) as the calling thread does.
- Results are put back in element order. When an element fails, the threads stop taking blocks; the blocks before the failed one are finished and the failing element is called again on the calling thread, so the error and its report (`= here`, `= called from`) are those of one core.
- Each thread's interpreter carries the program's table of script names, so an element that reads a name not yet given a value fails as on one core (the first build left the table empty and a thread could stop with an internal error; the Linux run of the automatic tests found it). A traced run uses one thread.
- A comprehension in a `let` at the top of an Ahsare file runs its elements through the generated function, so an error inside one gets one more report line than on one core: `= called from line N: let r = [...], where i = ..`.
- Work inside work stays on its thread: a comprehension inside an element runs in order, and a loop inside an element worked out ahead is not worked out ahead again (a failing call deep inside would otherwise be made again at every level).
- `AHSARE_THREADS=n` sets the number of threads (default: the machine's cores, at most 64); `AHSARE_THREADS=1` leaves the program as written. `AHSARE_PAR_EAGER=1` sends every taken comprehension and loop to threads at once, for tests. `AHSARE_PAR_DEBUG=1` prints the generated functions and the loops taken.

## Measured

Interpreter (`AHSARE_NATIVE=0`), cloud machine with 4 cores, best of 3, milliseconds. Programs in `bench/parallel/`; each `.py` is also its own Python twin.

| Program | Python 3.13 | Ahsare, 1 thread | 2 threads | 4 threads | 4 vs 1 |
| --- | ---: | ---: | ---: | ---: | ---: |
| primes.py (comprehension, 3,000,000 numbers) | 17,972 | 1,897 | 1,135 | 627 | 3.0x |
| primes_loop.py (the same as a `for` loop) | 19,278 | 1,701 | 1,275 | 812 | 2.1x |
| mandel.py (1200 × 900, comprehension of rows) | 5,009 | 178 | 99 | 59 | 3.0x |
| mandel_loop.py (rows appended in a loop) | 5,681 | 178 | 96 | 56 | 3.2x |
| wc.py (200 files counted, then merged) | 560 | 648 | 410 | 276 | 2.3x |
| wc_loop.py (counted and merged in one loop) | 606 | 666 | 422 | 286 | 2.3x |
| grid.py (300 × 300 cells) | 443 | 56 | 45 | 29 | 2.0x |
| primes.ahs (Ahsare, comprehension) | | 1,043 | 701 | 435 | 2.4x |
| primes_loop.ahs (Ahsare, `for` loop) | | 957 | 955 | 674 | 1.4x |

`python3 bench/parallel/make_data.py` writes the texts the word counts read; `python3 bench/parallel/time.py target/release/ahsare` makes this table and fails if any output differs from Python's or from one thread's.

What is left on one core: building the list of three million numbers and putting the results together (primes), merging the counts (word count), the loop's own body (the loop forms; in `primes_loop.ahs` the body runs as machine code on one thread and is the larger part). Python's twins use one core; `multiprocessing` would need the program rewritten.

The 24 programs of `bench/loops` (none of their work is independent but one comprehension of 2,000 cheap records) run as before: old/new within 0.95 to 1.04 across interleaved runs, the noise of this machine.

## Checked

- Old (main `f6b9b18`) against new with `AHSARE_PAR_EAGER=1`: 106 repository programs, 3,708 edge programs, 14,928 limit programs and 2,000 random programs, 0 different (one random program runs out of memory in both, with different byte counts).
- 2,000 random Python programs built for this round (`pargen`: comprehensions and loops over pure, printing, failing, deeply recursive and list-changing functions; bodies that change the list read through another name, append to the list walked, `continue`, `break`, inner loops, `try` around the call) run in three ways: one thread, always parallel, automatic: output, exit code and full error report identical in all 2,000; 984 of them had one or more loops taken.
- Habit programs the same as Python: 191 of 192 (unchanged), in eager mode too; model programs 22 of 30 (unchanged).
- `v37_tests.rs`: each test runs with threads forced on (four, eager) and compares against the program with the call made unsafe.

## Research that shaped it

- **Rayon** (Rust): work stealing over recursive splits; `par_iter` keeps order for `collect`. Here the blocks are smaller than the list divided by threads (×16) and taken from one counter, which gives most of work stealing's balance with no deque per thread; order is kept the same way, results by block.
- **Chapel `forall`** and **OpenMP**: the programmer promises independence; a wrong promise is a silent wrong answer. Ahsare makes no promise to check: it proves independence from the program text and runs the rest in order.
- **Julia `Threads.@threads`**: static chunks per thread are fast for even work and slow for uneven work (primes, Mandelbrot rows). Dynamic blocks are used for that reason.
- **Mojo `parallelize`**: explicit, closures over values; the generated item functions here are the same idea, written by the compiler.
- **Bend / HVM**: everything that can run in parallel does, by interaction-net reduction; startling speedups on tree-shaped work, a large constant cost per step. The lesson taken: find parallelism automatically, but only where it pays (the 200 µs sample and 2 ms estimate), and keep the single-core program as the meaning.

## Not done

- Built programs (`ahsare build`) and the browser run on one core. A C version of `__par_map` over the dynamic C path is the next step.
- `map(f, xs)`, `filter(..)` and generator expressions such as `sum(f(x) for x in xs)` were not checked in this round; a `while` loop is never taken.
- A loop whose body makes the safe call only on some passes (`if ok(x): v = f(x)`) is not taken.
- A loop with `break` is not taken: work ahead of a `break` could be large.
- Work ahead runs calls that one core would never reach when the body stops with an error. They change nothing, but one that runs very long or uses much memory costs that time or memory.
