# Ahsare 0.4: Python's `round`

> **Türkçe özet:** Python programlarında `round` artık Python gibi yuvarlıyor.
> - Yarımlar çift komşuya gidiyor: `round(2.5)` 2, `round(3.5)` 4, `round(-0.5)` 0 (önceden 3, 4, -1).
> - Ondalık basamakla yuvarlama sayının gerçek değerine bakıyor: `round(2.675, 2)` 2.67, çünkü 2.675 bellekte 2.67499999... (önceden 2.68).
> - Eksi basamak da var: `round(1250, -2)` 1200, `round(1234.5, -1)` 1230.0; 15'ten fazla basamak da kabul ediliyor.
> - 4.000 rastgele çağrıda yorumlayıcı ve derlenmiş program Python'la aynı; fark yalnızca sonucu Int'e sığmayan dev sayılarda (Ahsare'de büyük tam sayı yok).
> - Ahsare'nin kendi `round`'u (.ahs dosyaları) değişmedi.

Not released yet: in `main` after 0.4.0-alpha.10.

## Why

Python's `round` takes a half to the even neighbour and rounds a Float by its exact value. Ahsare's own `round` takes a half away from zero and scales by a power of ten, and Python programs got it too: `round(2.5)` printed 3 where Python prints 2, `round(-0.5)` printed -1, `round(2.675, 2)` printed 2.68 where Python prints 2.67, so a sum rounded to cents could differ from Python by a cent. Places below 0 or above 15 stopped the program.

## What

- stdlib.rs `python_round`, under Python's rules: `round(x)` of a Float is the nearest Int with a half to even (`round_ties_even`; NaN and infinity raise Python's errors); `round(x, n)` of a Float writes the exact decimal with `n` places, a half to even, and reads it back (`round_float_places`), with `n` below 0 rounding the exact whole digits at the place `-n` before the point; `round(i, n)` of an Int is `i` for `n` of 0 or more and the nearest multiple of `10^-n`, a half to even, below 0. `round(x, None)` is `round(x)`; places that are no whole number raise Python's TypeError.
- The runtime of built programs takes the same steps (`ahs_f_whole`, `ahs_f_round_places`, `ahs_py_round_float`) when the program runs under Python's rules.
- Ahsare programs keep their own `round`.

## Checked

- 10 files of 400 random calls (halves, quarters, eighths, cents, large and tiny Floats, whole numbers up to 10^18, Bools, places from -18 to 20, `None`, errors): interpreter and built programs print what Python 3.13 prints, but for the 21 results that do not fit in an Int, where Python prints a large whole number and Ahsare says so.
- `v86_tests.rs`, also that an Ahsare program rounds as before; the crate's tests, clippy, `scripts/native_equivalence.py`.
