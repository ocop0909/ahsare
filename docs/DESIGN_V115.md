# Ahsare 0.4: permutations and combinations made by the library

> **Türkçe özet:** `itertools.permutations` ve `itertools.combinations` artık kütüphanenin kendisi tarafından üretiliyor (yorumlayıcıda Rust, derlenmiş programlarda C).
> - Sekiz sayının bütün sıralamaları 28 ms'den 12 ms'ye indi (Python 13). 24 sayıdan beşli seçimler 21 ms'den 10 ms'ye indi (Python 14). İkisi de artık Python'dan hızlı.
> - Negatif `r` için `ValueError`, sayı olmayan `r` için `TypeError` veriliyor, Python'daki gibi. `r=True` gibi değerler Python'daki gibi çalışıyor.
> - 500 rastgele programın çıktısı Python'unkiyle aynı; derlenmiş programlar yorumlayıcıyla aynı.

Not released yet: in `main` after 0.4.0-alpha.13.

## Why

After DESIGN_V113 rewrote `itertools.permutations` in Python's steps in pylib.py, the
interpreter still ran those steps as instructions: 28 ms for the 40,320 orders of eight numbers,
twice Python's 13 ms, and the slowest of the 381 bench programs against Python. Combinations
were the same (21 ms against 14).

## What changed

- `__pl_itertools_permutations` and `__pl_itertools_combinations` (pylib.py) are one call of
  the library each: `__py_lib("perm", [list(iterable), r])` and `__py_lib("comb", ...)`.
- `pysys.rs` makes the tuples in Rust with Python's algorithms (a row of positions and a count
  per place for permutations; the rightmost position that can move for combinations).
- `aot_runtime.c` makes them the same way for built programs (`ahs_py_perm`, `ahs_py_comb`);
  `perm` and `comb` are among the library operations built programs have.
- `r` follows Python: a negative `r` is `ValueError: r must be non-negative`, an `r` that is no
  whole number is a `TypeError`, a Bool counts as a number. The helpers in pylib.py had given
  `[()]` for a negative `r` and stopped with a range error for `r=True`.
- A result past the limit on list length stops with the message a list that grows past it
  gives.

## Numbers

Release build, cloud machine, median of 15 runs, ms (`bench/pyspeed`, times in
`dictmake.json`):

| program | before | after | Python 3.13 |
|---|---|---|---|
| `perms.py` | 27.7 | 12.0 | 13.2 |
| `combs.py` | 21.0 | 9.9 | 13.7 |

All 381 bench programs, fastest of 3 each: 6435 ms before, 6414 ms after; only `perms.py`
moved by more than 8%.

## Checked

- 500 random programs of `permutations` and `combinations` over ranges, texts, lists of mixed
  values, maps, tuples, sets and empty pools, with `r` from `None`, 0, 1, 2, 3, 5, -1, `True`,
  `2.0` and `"1"`, listed, counted and filtered, errors caught: the same output as Python 3.13
  for every one; one in ten built, the same output as the interpreter.
- The 381 bench programs, before against after: no output changed.
- The library tests, among them three new ones in `v115_tests.rs` and the permutation tests of
  `v113_tests.rs`.
