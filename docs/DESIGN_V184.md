# Ahsare 0.4: two recursive calls side by side in built programs

> **Türkçe özet:** `ahsare run`'da olduğu gibi (docs/DESIGN_V172.md), derlenen programlarda da kendini çağıran bir işlevin `return` satırındaki iki çağrısı (`fib(n - 1) + fib(n - 2)`, `toplam(n.sol) + toplam(n.sag)`, `merge(msort(a), msort(b))`) özyinelemenin üst katlarında aynı anda yapılıyor.
> - **Yapılan.** Çalışma zamanına iç içe iş devredebilen iş parçacıkları eklendi: boşta bir iş parçacığı varsa ilk çağrı ona veriliyor, ikincisini çağıran yapıyor; ilk çağrıyı bekleyen iş parçacığı da beklerken kendisine devredilen çağrıları üstleniyor, böylece çekirdekler dolu kalıyor. Bir yerde iki çağrı kısa sürüyorsa orada bir daha bölünmüyor. Çağrılardan biri hata verirse satır tek çekirdekteki gibi baştan çalışıyor; hata da aynı. Çağrıların döndürdüğü sayılar sayı olarak kalıyor (kutusuz).
> - **Ölçülen.** 4 çekirdekte, derlenmiş: fib(35) 136–143 ms'den 47–51 ms'ye; `bench/parallel/fib_calls.py` (fib(32)) 31–37 ms'den 15–16 ms'ye; `bench/parallel/divide.py` (nesne ağacı toplamı + birleştirerek sıralama) 101–111 ms'den 59–65 ms'ye (Python 478 ms). Tek çekirdekte süreler aynı kalıyor.
> - **Sınır.** İş parçacıkları yalnızca sayıları, metinleri ve en çok üç kat derinliğindeki liste ve kayıtları okuyabiliyor; daha derin bir ağacın üst katları tek çekirdekte kalıyor. Ahsare'nin kendi kurallarıyla yazılmış, yalnızca tam sayıyla çalışan işlevler eskisi gibi tipli arka uçta tek çekirdekte kalıyor (orada zaten çok hızlılar); Python programlarının tam sayıları sınırsız olduğundan onlar genel çalışma zamanıyla derleniyor ve bölünüyor. macOS'ta henüz kapalı.

Not released yet: in `main` after 0.4.0-alpha.13.

## How

`par::aot_rewrite` runs `par::fork_stmts` (docs/DESIGN_V172.md) on each function that calls itself. A function of plain numbers is left as written in a program of Ahsare's own rules, which the typed backend makes plain C (faster on one core than the dynamic backend on four); a Python program's whole numbers have no bound (docs/DESIGN_V182.md), so it takes the dynamic backend anyway and its functions of numbers go side by side too. A program with such work takes the dynamic C backend. `__par_fork_try` now names its place (`"__par_fork_N"`); the interpreter ignores it.

The dynamic C backend emits:

- `__par_fork_try("__par_fork_N")` as `ahs_fork_try(ahs_fks_N)`: true at call depth 24 or less, with more than one thread allowed, not inside a comprehension spread over threads, and not at a level where this place's calls proved short (`ahs_fks_N[depth]`).
- `__par_fork("__par_fork_N", [caps])` as a comprehension's context and worker over the sides `0..2` (`emit_par_context`), then `ahs_fork_two(worker, &ctx, out, ahs_fks_N)` when every captured value is one threads may read (`ahs_par_ready_deep(v, 3)`): `[true, first, second]`, else `[false]`.
- `__par_fk_N[0..2]` read as the made function gives them: a whole number stays an `int64_t`, so `fib` keeps whole numbers in and out.
- The made functions, and what they call, keep their temporaries on the root stack, as functions under a `try` do: a side that fails gives back what it made.

`ahs_fork_two` (aot_runtime.c): threads kept for calls side by side take tasks from a queue. A call is queued only when a thread is idle for it (`ahs_fork_idle`), and the thread that queued it makes the second call, then, while the first is not back, counts as idle and takes queued calls itself, so cores stay busy and no thread waits on itself. Each task runs under a handler of its own; when a side fails, `0` makes the statement run as written, with its own error. While calls go side by side, reference counts change atomically (`ahs_par_on`); a comprehension inside them runs on one thread. Two calls that took under 0.2 ms of the program's time (`clock`) are made one after the other at that place and level from then on (not under `AHSARE_PAR_EAGER`). Off where a thread's values are reached through a call (macOS, docs/DESIGN_V117.md) and under `AHS_PAR_OFF`.

## Measurements

4-core cloud machine, four runs each, ms, built, against the previous main with #233 (Python programs on the dynamic backend): fib(35) 136 to 143 against 47 to 51, one thread 111 to 150; `bench/parallel/fib_calls.py` 31 to 37 against 15 to 16, one thread 36 to 39; `bench/parallel/divide.py` 101 to 111 (before) against 59 to 65, one thread 93 to 111; Python 246 (fib(32)) and 478 (`divide.py`).

## Checks

- `v184_tests.rs`: five places built side by side in a Python program (`build` and `fib` among them), none for `fib` in a program of Ahsare's own rules; a tree of records, a sort, `fib`, and a call that fails deep down on one side print what the interpreter prints, forced onto four threads and on one (under the sanitizers the tests use, which caught a side's temporaries left behind on an error before they were rooted).
- 350 random recursive programs (tree sums, merge and quick sorts, text joins, counts that fail on some inputs): built against the interpreter, with defaults and forced onto four threads, the same; built on one thread, forced and with the previous main the same.
- ThreadSanitizer on `fib`, `divide.py` and random programs forced onto four threads: only the plain read of a reference count beside another thread's atomic change, the pattern comprehensions on threads show too.
