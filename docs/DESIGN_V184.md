# Ahsare 0.4: two recursive calls side by side in built programs

> **Türkçe özet:** `ahsare run`'da olduğu gibi (docs/DESIGN_V172.md), derlenen programlarda da kendini çağıran bir işlevin `return` satırındaki iki çağrısı (`fib(n - 1) + fib(n - 2)`, `toplam(n.sol) + toplam(n.sag)`, `merge(msort(a), msort(b))`) özyinelemenin üst katlarında aynı anda yapılıyor.
> - **Yapılan.** Çalışma zamanına iç içe iş devredebilen iş parçacıkları eklendi: boşta bir iş parçacığı varsa ilk çağrı ona veriliyor, ikincisini çağıran yapıyor; ilk çağrıyı bekleyen iş parçacığı da beklerken kendisine devredilen çağrıları üstleniyor, böylece çekirdekler dolu kalıyor. Bir yerde iki çağrı kısa sürüyorsa orada bir daha bölünmüyor. Çağrılardan biri hata verirse satır tek çekirdekteki gibi baştan çalışıyor; hata da aynı. Çağrıların döndürdüğü sayılar sayı olarak kalıyor (kutusuz).
> - **Ölçülen.** 4 çekirdekte, derlenmiş: `bench/parallel/fib_calls.py` (fib(32)) 17–25 ms'den 10–12 ms'ye; fib(35) 63–79 ms'den 31–35 ms'ye; `bench/parallel/divide.py` (nesne ağacı toplamı + birleştirerek sıralama) 101–111 ms'den 57–64 ms'ye (Python 478 ms).
> - **Sınır.** İş parçacıkları yalnızca sayıları, metinleri ve en çok üç kat derinliğindeki liste ve kayıtları okuyabiliyor; daha derin bir ağacın üst katları tek çekirdekte kalıyor. Yalnızca tam sayı ile çalışan böyle işlevler artık tek çekirdekte biraz daha yavaş (fib(32) tek iş parçacığında 21'den 26 ms'ye), çünkü bu programlar genel çalışma zamanıyla derleniyor. macOS'ta henüz kapalı.

Not released yet: in `main` after 0.4.0-alpha.13.

## How

`par::aot_rewrite` runs `par::fork_stmts` (docs/DESIGN_V172.md) on each function that calls itself, without the interpreter's exception for functions of plain numbers (that one keeps them for the JIT). Such a program has work for every core, so it takes the dynamic C backend. `__par_fork_try` now names its place (`"__par_fork_N"`); the interpreter ignores it.

The dynamic C backend emits:

- `__par_fork_try("__par_fork_N")` as `ahs_fork_try(ahs_fks_N)`: true at call depth 24 or less, with more than one thread allowed, not inside a comprehension spread over threads, and not at a level where this place's calls proved short (`ahs_fks_N[depth]`).
- `__par_fork("__par_fork_N", [caps])` as a comprehension's context and worker over the sides `0..2` (`emit_par_context`), then `ahs_fork_two(worker, &ctx, out, ahs_fks_N)` when every captured value is one threads may read (`ahs_par_ready_deep(v, 3)`): `[true, first, second]`, else `[false]`.
- `__par_fk_N[0..2]` read as the made function gives them: a whole number stays an `int64_t`, so `fib` keeps whole numbers in and out.
- The made functions, and what they call, keep their temporaries on the root stack, as functions under a `try` do: a side that fails gives back what it made.

`ahs_fork_two` (aot_runtime.c): threads kept for calls side by side take tasks from a queue. A call is queued only when a thread is idle for it (`ahs_fork_idle`), and the thread that queued it makes the second call, then, while the first is not back, counts as idle and takes queued calls itself, so cores stay busy and no thread waits on itself. Each task runs under a handler of its own; when a side fails, `0` makes the statement run as written, with its own error. While calls go side by side, reference counts change atomically (`ahs_par_on`); a comprehension inside them runs on one thread. Two calls that took under 0.2 ms of the program's time (`clock`) are made one after the other at that place and level from then on (not under `AHSARE_PAR_EAGER`). Off where a thread's values are reached through a call (macOS, docs/DESIGN_V117.md) and under `AHS_PAR_OFF`.

## Measurements

4-core cloud machine, idle, five runs each, ms, built: `bench/parallel/fib_calls.py` 17 to 25 (previous main, typed backend) against 10 to 12, one thread 25 to 27; fib(35) 63 to 79 against 31 to 35; `bench/parallel/divide.py` 101 to 111 against 57 to 64, one thread 90 to 111; Python 246 and 478.

## Checks

- `v184_tests.rs`: five places built side by side (`build` among them), `fib` built with whole numbers; a tree of records, a sort, `fib`, and a call that fails deep down on one side print what the interpreter prints, forced onto four threads and on one (under the sanitizers the tests use, which caught a side's temporaries left behind on an error before they were rooted).
- 350 random recursive programs (tree sums, merge and quick sorts, text joins, counts that fail on some inputs): built against the interpreter, with defaults and forced onto four threads, the same; built on one thread, forced and with the previous main the same.
- ThreadSanitizer on `fib`, `divide.py` and random programs forced onto four threads: only the plain read of a reference count beside another thread's atomic change, the pattern comprehensions on threads show too.
