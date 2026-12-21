# Ahsare 0.4: `heapq` in native code

> **Türkçe özet:** `.py` dosyalarındaki `heapq.heappush` ve `heapq.heappop` artık Ahsare ile yazılmış yardımcı işlevler değil, listeyi yerinde değiştiren yerel yöntemler (yorumlayıcıda Rust, `ahsare build` ile derlenince C). Yapay zekânın yazdığı türden bir Dijkstra programı 340 ms yerine 117 ms sürüyor (Python 50). 300 rastgele yığın programı eskisiyle birebir aynı çıktıyı veriyor. Boş yığından alma hatası artık `except IndexError` ile yakalanıyor (önceden yakalanmıyordu). Sınır: program hâlâ Python'dan iki kat yavaş; kalan süre yığında değil, demet oluşturma ve döngüde.

Not released yet: in `main` after 0.4.0-alpha.9.

## Why

Dijkstra's shortest paths with `heapq` is among the programs models write most often. A sweep program of that kind (20,000 nodes, 60,000 edges) took 340 ms in Ahsare and 50 ms in Python. `heappush` and `heappop` were helpers in Ahsare's Python prelude: each comparison of two tuples called `__py_lt`, itself a loop of interpreted calls.

## What

- Two internal list methods, `__heappush(v)` and `__heappop()`, changing the list in place like `push` and `pop` (`stdlib.rs`, `heap_step`, for the interpreter, the VM and its machine code; `aot_runtime.c`, `ahs_mm_heappush` / `ahs_mm_heappop`, for `ahsare build`). They take the same steps as the prelude did (sift up; sift down taking the smaller child, the left one on a tie), compare as Python does (lists and tuples element by element, then by length; anything else by `<`), and stop on an empty heap with ``heapq.heappop` from an empty list``, which `except IndexError` (and `LookupError`) now takes; the prelude's message (`heappop: the heap is empty (IndexError)`) was taken by no `except` but a bare one.
- The prelude's `__py_heappush(h, v)` and `__py_heappop(h)` now call them; `heapify` and the rest are unchanged.
- The checker knows their argument counts, and the multicore pass (`par.rs`) counts every list method that changes its list as a change: before this, a comprehension that popped a heap (`[heappop(h) for _ in range(5)]`) could have been run in parallel on copies.

## Measured

Python 3.13, median of 3, ms: Dijkstra over 20,000 nodes, interpreter 340 → 117 (Python 50).

## Checked

- 300 random heap programs (numbers, `[number, text]` pairs, mixed Int/Float, short lists of different lengths, `heapify`, pops on empty heaps): output and error reports the same as before; every program that ends without an error prints what Python prints.
- A program calling the methods directly prints the same built with `ahsare build` as interpreted.
- `bench/habits`: 191 of 192 the same as Python, as before; library tests of ahsare-lang pass, new tests in `v61_tests.rs`.
