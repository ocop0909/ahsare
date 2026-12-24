# Ahsare 0.4: threads that hand back many small items cheaply

> **Türkçe özet:** Her öğesi küçük iş olan paralel üreteçler artık çok çekirdekte yavaşlamıyor, hızlanıyor.
> - Örnek: `[f(i) for i in range(3000000)]` (f küçük bir toplama). Dört çekirdekte 267 ms sürüyordu, tek çekirdekten de (168) yavaştı. Şimdi 138 ms (Python 325).
> - Sebep: iş parçacıkları öğeleri kırk baytlık kopyalara açıp sonuçları ayrı ayrı biriktiriyordu; 400 MB taze bellek demekti ve sistem onu verirken hepsi bekliyordu. Öğeler artık listede yerinde okunuyor, sayılar düz sayı olarak geri dönüyor.
> - `primes.py` 611 → 520 ms, `objects.py` 54 → 39 ms. 374 programlık taramada yavaşlayan yok, çıktı değişmedi.

Not released yet: in `main` after 0.4.0-alpha.13.

## Why

A parallel comprehension (DESIGN_V38) whose items are small sums was slower on four threads
than on one: `bench/parallel/small_items.py` took 168 ms with `AHSARE_THREADS=1` and 267 ms
on four. The run made 106,000 page faults against 6,000 on one thread and spent 113 ms in the
system: `__par_map` turned the list it walks into whole values (a range of three million is
24 MB of plain numbers, 120 MB as values), each block kept a `Result` per element, and the
list the comprehension gave was built from whole values once more. The threads waited on the
system for fresh memory.

## What changed

- `__par_map` and the threads read each element where its list keeps it (`List::get`); only
  a text or a map is turned into a list first, as before.
- A block's items go into a `list::Builder`, which keeps whole numbers, floats and Bools
  plain, and the failing element, if any, is kept apart with its error (`ParBlock`). The
  blocks are joined in order into one builder (`Builder::append`): a block of another kind
  than those before it makes the list one of whole values, as one thread does.

Errors are reported as before: the first failing element in order is worked out again on
the main thread for the report one thread gives.

## Numbers

Release build, cloud machine, four cores, median of 15 interleaved runs, ms:

| program | before | after | Python 3.13 |
|---|---|---|---|
| `bench/parallel/small_items.py` | 267.1 | 138.0 | 324.8 |
| the same with 300,000 elements | 29.1 | 17.9 | 38.3 |
| `bench/parallel/primes.py` | 610.8 | 520.4 | 17,578.5 |
| `bench/pyspeed/objects.py` | 54.3 | 39.3 | 93.2 |

`small_items.py` with `AHSARE_THREADS=1` stays at 168 ms; page faults on four threads went
from 106,000 to 18,000.

## Checked

- The 374 bench programs, before against after: no output changed; `primes.py`,
  `primes_loop.py` and `objects.py` moved, all faster.
- 500 random comprehensions (items of every kind, conditions, `None`, errors inside and
  outside a `try`, sources that are ranges, lists, texts and maps) with every comprehension
  sent to threads: the same output and error reports as the build before; against one
  thread, only the seven error reports that already differed (one thread names a variable of
  an inner comprehension in its `= called from` line).
- The library tests and two new ones in `v111_tests.rs`.
