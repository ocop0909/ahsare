# Ahsare 0.4: unpacking a pair without the function tables

> **Türkçe özet:** `a, b = çift` ve `for a, b in liste` satırlarının içteki yardımcı çağrıları artık yorumlayıcının uzun işlev tablolarından geçmeden, ilk adımda yanıtlanıyor; liste kopyalanmadan yerinden taşınıyor. Kuyrukla ızgarada genişlik araması yapan program 148 ms yerine 119 ms sürüyor (Python 108), Dijkstra programı da birkaç ms kazanıyor. 1.800 rastgele program ve depodaki 378 program eskisiyle birebir aynı çıktıyı veriyor; yanlış uzunluktaki çiftin hata mesajı değişmedi.

Not released yet: in `main` after 0.4.0-alpha.10.

## Why

`a, b = pair` is read as `__unpack(pair, 2)` followed by two element reads, and `for a, b in xs` walks `__pairs(xs)`. These two helpers are among the most frequent calls in programs that models write: a breadth-first search over a grid calls them five times per cell. Each call went first through the interpreter's table of named functions, then through a scan of the standard library's list of names, then through a `match` over about a hundred names before it reached its own arm, the last one. On the way the pair was copied. A grid search of 300 × 300 cells took 148 ms, against Python's 108.

## What

`vm_builtin` in `vm.rs` answers the two helpers before any table:

- `__unpack(xs, n)` with a list of length `n` gives back that list, moved out of the argument's place.
- `__pairs(xs)` with a list gives back the list, moved.

Anything else (a list of another length, a map, a text, a secret) goes the old way, with the old messages.

## Measured

Interpreter, median of 7 interleaved runs, ms; main before / after (Python 3.13): grid search with a deque 148 → 119 (108); Dijkstra 114 → 108 (56).

## Checked

- 1,800 random programs from earlier rounds (tuple keys, `zip` loops, alias programs, loop names, text loops) print the same as before. So do pairs of the wrong length, a number unpacked, a map walked by key and value, and `.ahs` programs with pair loops.
- Every `.py` and `.ahs` program of the repository (378) prints the same as before.
- `bench/habits`: 191 of 192 the same as Python, as before; library tests of ahsare-lang pass, new tests in `v65_tests.rs`.
