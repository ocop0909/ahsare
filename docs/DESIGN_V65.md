# Ahsare 0.4: `heapq` calls without a helper around them

> **Türkçe özet:** `.py` dosyalarında `heapq.heappush(h, v)` ve `heapq.heappop(h)` artık araya bir yardımcı fonksiyon çağrısı girmeden doğrudan listenin yerel yöntemi oluyor. Yığın içindeki sayı ve metin karşılaştırmaları kopya almadan yapılıyor. 200.000 sayılık yığın programı 244 ms yerine 91 ms sürüyor (Python 166), yani artık Python'dan hızlı. Dijkstra programı 122 ms yerine 91 ms (Python 56). 300 rastgele yığın programı eskisiyle birebir aynı. Sınır: Dijkstra'da kalan süre demet oluşturma ve döngüde.

First released in 0.4.0-alpha.10.

## Why

After docs/DESIGN_V61.md the heap steps were native, but each `heapq.heappush(h, v)` still called the prelude's `__py_heappush(h, v)`, an Ahsare function whose only line calls the method. A call costs a frame, the lending of `h` and its giving back. And every comparison of two numbers inside the heap went through `eval_cmp`, which takes both values by copy.

## What

- The rewriter of `habit_calls.rs` turns `__py_heappush(h, v)` and `__py_heappop(h)` into the method calls `h.__heappush(v)` and `h.__heappop()` when `h` is a plain name. A heap kept in a field or in a map (`heapq.heappush(hs[k], v)`) still goes through the helper, which changes it in place.
- `heap_less` in `stdlib.rs` answers two whole numbers, two Floats or two texts itself, with the same answers `eval_cmp` gives. Lists (Python's tuples) are compared element by element as before; anything else still goes to `eval_cmp`.

## Measured

Interpreter, median of 7 interleaved runs, ms; main before / after (Python 3.13):

| program | before | after | Python |
|---|---|---|---|
| 200,000 numbers pushed, then all popped | 244 | 91 | 166 |
| Dijkstra over 20,000 nodes, `(distance, node)` pairs | 122 | 91 | 56 |

## Checked

- 300 random heap programs (from docs/DESIGN_V61.md: numbers, pairs, mixed Int and Float, `heapify`, pops on empty heaps): output and error reports the same as before.
- A heap passed to a function, a heap in a map, a heap in a class's field, `heapify` then push, pushes inside a comprehension, and pops in a `while` loop print the same as before.
- Every `.py` and `.ahs` program of the repository (378) prints the same as before.
- `bench/habits`: 191 of 192 the same as Python, as before; library tests of ahsare-lang pass, new tests in `v64_tests.rs`.

## A later step: pairs compared where they lie

`heap_less` copied each item of the two tuples it compared and compared them twice (less, then the other way). Two whole numbers or two Floats (not NaN) are now read where they lie and settle the item in one comparison; equal ones go on to the next item, as before; any other pair takes the old way. Dijkstra on 20,000 nodes in the interpreter: 754 → 628 million instructions, 92 → 80 ms. The order of every queue is the same: 300 generated heap programs and a queue of mixed tuples (ties, `-0.0` and `0.0`, tuples of different lengths) print the same as before.
