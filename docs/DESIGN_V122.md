# Ahsare 0.4: a comprehension's items go in, and pairs come apart, in machine code

> **Türkçe özet:** Makine koduna geçen bir kavrayış artık her elemanı listeye kendisi
> ekliyor ve `for a, b in pairs` gibi sayı çiftlerini kendisi ayırıyor; `sum()` tam sayı
> listesini tek geçişte topluyor.
> - `pyspeed/pairs` 66 → 47 ms (Python 67), talimat sayısı yarıya indi (476M → 238M).
> - `parallel/small_items` 183 → 123 ms.
> - Çıktılar değişmedi; dolan liste, başka türden eleman ve çift olmayan değer eskisi gibi
>   talimat listesine gidiyor.

Not released yet: in `main` after 0.4.0-alpha.13.

## Why

Since DESIGN_V121 a comprehension becomes machine code and steps over a range in registers,
but each item still went into the list through the instruction list's own step (`fast`),
and `for a, b in pairs` split every pair there too. `sum` of a list added its items one
`Value` at a time.

## What changed

- **`CompPush` as `push`.** The machine code that `push` has (DESIGN_V46: a number or Bool
  of the list's own kind into room the list has, or a value a temporary holds moved into a
  list of whole values) is now a function, `push_to`, and `CompPush` uses it with the
  comprehension's list (`base + 2`). A list that is full, shared, empty or of another kind
  goes to the instruction list (an empty one by `fast`, as before).
- **`CompSplit` of a pair of numbers.** When the element is a list of two plain items of one
  kind (as `(i, i % 7)` makes) and no map values wait beside it, the two are read into
  registers. The pair stays in its temporary until the next element takes its place (the
  instruction list empties it at once); nothing a program sees depends on that. Anything
  else is `fast`.
- **`sum` of whole numbers.** A list that keeps whole numbers as such (`Items::Int`) is
  added up in one pass with a check for overflow; on overflow the usual path decides (an
  error in an `.ahs` program, a big number by Python's rules).

## Measured

Instructions (callgrind, compiling in place), main / new: `pyspeed/pairs` 476.6M / 237.6M.
Wall time, interleaved, median of 11 to 15: `pairs` 66.5 → 47.0 ms (Python 67),
`parallel/small_items` 182.6 → 123.0. The whole survey (302 programs incl. bench/parallel,
interleaved, median of 3): 9,263 → 9,022 ms, same outputs; the programs that came out slower
were measured again and were noise.

## Checked

With every compilation on the compiling thread (`AHSARE_JIT_BG=1`): 3,000 `comp_gen`
programs, 600 method and 600 text/map programs against main in three modes, `jitcmp.py` on
3,708 edge and 1,000 generated programs. Two differences, both the byte count in an
out-of-memory report (known). `vmjit_tests.rs`: `comprehension_pushes_and_pairs_in_machine_code`.
