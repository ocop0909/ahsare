# Ahsare 0.4: every core on macOS too, and loops whose call sits under an `if`

> **Türkçe özet:** macOS'ta derlenen programlar da artık bütün çekirdekleri kullanıyor; yorumlayıcı da çağrısı bir `if` altında olan döngüleri bütün çekirdeklere dağıtıyor.
> - **Yapılan.** Yetmiş dokuzuncu turda derlenen programlar Linux ve Windows'ta bütün çekirdeklere geçmişti, macOS tek çekirdekte kalmıştı: macOS'ta iş parçacığına özel bir değere her erişim bir fonksiyon çağrısı. Artık her çağrıda kullanılan değerler (çağrı derinliği, `try` zinciri, kök yığını) program tek iş parçacığındayken programın kendisinde duruyor, yalnız iş parçacıkları çalışırken her birine ayrılıyor. Yorumlayıcı da `for i in ..: if koşul(i): ... f(i)` biçimindeki döngülerde koşulu ve çağrıyı önceden, bütün çekirdeklerde hesaplıyor; çağrı yalnız koşulun tuttuğu turlar için yapılıyor.
> - **Ölçülen.** macOS makinesinde (Apple M1, 3 sanal çekirdek), derlenen programlar: Mandelbrot 207 ms'den 77 ms'ye (2,7 kat), asal sayı 333 ms'den 141 ms'ye (2,4 kat), ızgara 2 kat; bench/loops'un 22 programında tek çekirdekte fark gürültü düzeyinde (yüzde 0 ile 4). Yorumlayıcıda `if` altında çağrı yapan döngü 4 çekirdekte 193 ms'den 83 ms'ye.
> - **Sınır.** macOS'ta sözlük ağırlıklı işler (200 dosyada kelime sayma) üç çekirdekte hızlanmıyor; bellek ayırma iş parçacıkları arasında sıraya giriyor.

Not released yet: in `main` after 0.4.0-alpha.13.

## Why

Round seventy-nine (`docs/DESIGN_V79.md`) put built programs on every core with the per-thread state of the runtime in `_Thread_local` variables. On Linux and Windows such a variable is one load from a thread register. On macOS a thread-local variable is reached through a call into the dynamic loader (`tlv_get_addr`), and the call depth alone is read and written on every function call of a program, so macOS builds were left on one core. A model that writes `[score(x) for x in items]` gets the same program on a laptop that runs macOS; it should use the laptop's cores.

The interpreter took a loop's call only when the body made it on every pass. A body like `if is_prime(n): count += 1` or `if i % 7 == 2: out.append(work(i))` (the usual shape of a filter written as a loop) stayed on one core in the interpreter, though round seventy-nine already took it in built programs.

## macOS

`aot_runtime.c` defines `AHS_TLS_SLOW` on macOS. The values used on every call or every rooted value are gathered in `AhsHot` (call depth, the `try` chain, the root stack and its length and room, the flag of a raise the program made, the kept slot of a caught error), and `ahs_call_depth` and the rest are names for a field of `ahs_hot()`:

```c
static inline AhsHot *ahs_hot(void) {
    return __builtin_expect(ahs_par_on, 0) ? ahs_hot_mine : &ahs_hot_main;
}
```

While the program runs on one thread, `ahs_par_on` is 0 and every value is a field of one static struct: one load of a plain variable and a branch, as cheap as the plain variables were. While threads work, each thread's `ahs_hot_mine` (a real thread-local pointer) points at its own struct: a worker zeroes one on its stack, and the program's thread works on a copy of its struct, whose root stack (which may grow and move) is taken back after the threads are joined. The field caches at each field read in the program's code stand shared on macOS and are passed by while threads work.

`AHS_PAR_OFF` keeps a program on one thread on every system; whole-number programs with parallel work now take the threaded backend on macOS too.

## The interpreter: a call under an `if`

`par::loop_fit` already found, for built programs, the first call that changes nothing made under an `if` whose condition is just as steady (changes nothing, reads only the loop's element and names the body leaves alone). The interpreter's rewrite now takes it too: the condition becomes `__par_cond_N`, passed to `__par_pre` in the place that was always empty. `__par_pre` works out, for each element of the next part, the condition and, where it holds, the call; where it does not hold the element keeps its place with no value (`Unit`), and the body, whose own test gives the same answer, makes no call there. An element whose condition or call fails ends the part; the body then works out that pass itself and raises or catches the error as one core would.

## Measured

macOS 15 (GitHub's `macos-15`, Apple M1, 3 virtual cores), built programs, fastest of 5, ms; "one thread" is the same C with `AHS_PAR_OFF`, "threads, 1" the threaded build with `AHSARE_THREADS=1`:

| program | one thread | threads, 1 | threads |
|---|---|---|---|
| bench/parallel/mandel.py | 206.9 | 205.8 | 76.5 |
| bench/parallel/mandel_loop.py | 208.9 | 216.7 | 80.9 |
| bench/parallel/primes.py | 333.1 | 335.3 | 141.1 |
| bench/parallel/primes.ahs | 363.9 | 366.1 | 156.0 |
| bench/parallel/primes_loop.py | 344.6 | 320.8 | 196.1 |
| bench/parallel/grid.py | 36.7 | 36.9 | 18.1 |
| bench/parallel/wc.py | 622.9 | 625.6 | 626.3 |

The 22 programs of bench/loops: "threads, 1" against "one thread" between 0.92 and 1.11, centred on 1.01 (noise on a shared virtual machine).

Interpreter, 4-core Linux cloud machine: a loop that calls a 2,000-step function for every third element under `if i % 3 == 0`, 193 ms on one thread, 83 ms on four.

## Checked

- The macOS layout built and run on Linux (`-DAHS_TLS_SLOW`): same output on one and four threads, clean under ThreadSanitizer, AddressSanitizer and UndefinedBehaviorSanitizer; 300 random programs against the interpreter with every parallel site forced onto threads: no new difference (12 differ on `main` too: the `.py` interpreter now writes unbounded whole numbers where built programs report an overflow).
- 200 random programs with loops whose call sits under an `if`, in the interpreter on one thread, with threads forced and as usual: 0 different.
- All bench programs on the interpreter against `main`: 318 programs, same output, total 11.6 s → 10.2 s; the few that looked slower ran the same instruction count (code placement).
- The crate's tests (757), the native equivalence script (54 programs, 0 mismatched), the browser build and the CLI tests.

## Not done

- macOS's memory allocator serialises allocation-heavy work over threads (word counts with maps).
- Calls under two `if`s, and loops over a list or a map in built programs.
