# Ahsare 0.4: objects that threads make without waiting on each other

> **Türkçe özet:** Sınıf nesnesi kuran ve yöntemini çağıran programlar artık çok çekirdekte yavaşlamıyor, hızlanıyor.
> - Her nesne kendi modelinin bilgisini (adı ve alan adları) paylaşılan bir sayaçla tutuyordu; nesne her kopyalandığında ve bırakıldığında bu tek sayaç artırılıp azaltılıyordu. Paralel üretimde dört iş parçacığı bu sayaçta birbirini bekliyordu: 200.000 nesne kurup yöntemini çağıran program tek çekirdekte 91 ms, dört çekirdekte 137 ms sürüyordu (Python 93).
> - Model bilgisi artık programın sonuna kadar yaşıyor ve nesne onu adresiyle tutuyor; sayaç yok. Aynı program dört çekirdekte 50 ms, tek çekirdekte 75 ms.
> - Bir sınıfın ilk nesnesi ağaç yorumlayıcısı yerine komutlarla kuruluyor; paralel iş parçacıkları makine kodu sayacına yazmıyor.
> - Çıktılar değişmedi: 900 rastgele sınıf programı eski sürümle, makine koduyla, tek ve çok çekirdekle aynı.

Not released yet: in `main` after 0.4.0-alpha.13.

## Why

`bench/pyspeed/objects.py` makes 200,000 objects of a class in a comprehension and sums a method
of each, as models often write it. It took 91 ms on one thread (Python 93) and 137 ms with the
four threads parallel comprehensions use (DESIGN_V38). A record held its shape (the model's name
and field names) as an `Arc<Shape>` that every record of the model shared, so each copy of a
record (passing it to `__init__` or to a method) and each drop changed one count. On one thread
that costs two atomic operations; on four threads it made every core wait for the one cache
line that holds the count, and the threads were slower than one.

## What changed

- **Shapes live as long as the process.** `Shape::new` leaks the shape and a record holds
  `&'static Shape`: copying or dropping a record touches no count but its values'. A program
  makes one shape per `model` and class, when it is read. `Record::new`, the host's way to make
  records one at a time, finds the shape for the same name and field names in a table instead,
  so a host making many records makes one shape. Records compare shapes by address first and
  by name and fields after, as before; machine code checks a record's shape by its address
  (`vmjit_cg`'s layout probe and field reads, now without the `Arc` header offset).
- **A class's first record as instructions.** `Model(..)` with its given fields and defaults
  that are constants compiles to a new `Rec { dst, base, x }`; any other (a field unknown or
  given twice, a wrong count, a default worked out at the time) stays with `eval.rs`. A class
  with `__init__` makes its object this way, then calls `__init__`.
- **No count written for ever.** With machine code off, `JitCell::heated` wrote a list's count
  on every call, for the whole run, and the threads of a parallel comprehension waited on that
  write too: it now counts nothing then. With machine code on, the count stops being written
  once the list is hot, as before.

## Numbers

Release build, cloud machine, four cores, median of 15 interleaved runs, ms:

| program | before | after | Python 3.13 |
|---|---|---|---|
| `bench/pyspeed/objects.py`, four threads | 136.6 | 49.9 | 93.0 |
| the same, `AHSARE_THREADS=1` | 91.1 | 74.8 | 97.2 |
| making the 200,000 objects alone, four threads | 50.3 | 25.9 | 79.3 |

## Checked

- 900 random Python programs of classes with `__init__`, methods that change `self`, `__eq__`,
  dataclasses with defaults, classes with nothing, objects in lists, maps and sets, `is`,
  aliases, `max` and `sorted` by a method, `hasattr`, `getattr` and printed objects: the same
  output and exit code as the build before with threads as usual, with `AHSARE_THREADS=1`, with
  every comprehension sent to threads (`AHSARE_PAR_EAGER=1`), with machine code at every first
  pass and with machine code off; the 500 that Python ran print what Python prints.
- 600 random programs of DESIGN_V107: the same output and full error reports.
- The `ahsare-lang` library tests and five new ones in `v109_tests.rs` (Python's output, every
  comprehension on threads, machine code at the first pass, one shape per name and field names,
  built programs).

## A correction

The first version of this change had the threads of a parallel comprehension, and the main
thread beside them, ask for no machine code at all. A function that only got hot on those
threads then ran in `vm.rs` for the whole comprehension: `bench/parallel/mandel.py` went from
53 ms to 1,140 ms, `primes.py` from 615 ms to 3,026 ms. The threads ask for machine code again
as they did before; what this note measured stays (`objects.py` four threads 55 ms), since the
waiting came from the shared shape count and from the count written with machine code off.
`v109_tests::functions_hot_on_threads_get_machine_code` keeps it so. The survey of the 374
bench programs, before this note against the corrected build: no output changed, only
`objects.py` (137 to 57 ms) and `records.py` (32 to 26 ms) moved.

A run that keeps the errors a `try` took (`ahsare run --caught`) now stays on one thread, as
a traced run does: the threads of a parallel loop do not listen for those errors, so the ones
a loop worked out ahead on them were lost. The library test that counts them failed whenever
a test that sends every loop to threads ran beside it;
`v109_tests::errors_a_try_took_are_kept_with_threads_on` keeps it so.
