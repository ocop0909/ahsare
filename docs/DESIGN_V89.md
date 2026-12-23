# Ahsare 0.4: Python's whole numbers have no top

> **Türkçe özet:** `.py` dosyalarında tam sayıların artık üst sınırı yok, Python'daki gibi.
> - `2**64`, `math.factorial(30)`, 100. Fibonacci sayısı, `(h * 131 + ord(c)) % (2**61 - 1)` gibi karma döngüleri önceden "Integer overflow" ile duruyordu; şimdi Python'un yazdığını yazıyor.
> - Dört işlem, `//`, `%`, `**`, `/`, karşılaştırma, `abs`, `round`, `int("...")`, `float()`, bit işlemleri (`<< >> & | ^ ~`), sözlük anahtarı, sıralama, `min`/`max`/`sum`, `math.gcd`/`isqrt`/`log`, `f"{n:,}"`, `hex`, `%d`, `json` büyük sayılarla çalışıyor; kaynakta 64 biti aşan sayı da yazılabiliyor.
> - 4.000 rastgele ifadede Python'la aynı. 127 bite kadar ara sonuçlar makinenin kendi 128 bitlik adımlarıyla: karma döngüsü Python'un hızına yakın.
> - Yolda iki eski hata düzeldi: `-7 % f()` Python'daki gibi 1 (önceden -7), `f"{a // b}"` içindeki `//` artık yorum sanılmıyor.

Not released yet: in `main` after 0.4.0-alpha.10.

## Why

Programs models write in Python lean on integers without a top: hashes modulo 2^61 - 1, factorials, Fibonacci numbers, `2**64` as a bound, digit sums of large powers. Ahsare's Int has 64 bits, and every one of these stopped with `Integer overflow` (one of the everyday benchmark programs, `18_bigint.py`, did).

## What

- `bigint.rs`: `Big`, a sign and 32-bit digits; add, subtract, multiply, division with remainder (Knuth's algorithm D, cut toward zero and floored), powers, shifts, the bit operations in two's complement, decimal and power-of-two digits, comparison, the nearest Float (rounded as Python's `float(n)`), and back. A value is a `Big` only when no Int holds it: every result that fits goes back to an Int, so the two never hold the same number.
- `Value::Big` (tag 10). Under Python's rules an Int operation that overflows gives a `Big` instead of the error (`int_overflow`, kept out of line so the Int path is as before); Ahsare programs keep the error. Up to 127 bits the work is done in `i128`, with no digits kept apart: a hash loop that overflows on every step runs at 50 ms against Python's 45 (132 ms with digits).
- `/` of a `Big` by a whole number divides exactly and rounds once, as Python's `int / int`.
- The lexer reads a decimal literal past 64 bits in a Python file as `int("digits")`.
- Map keys: a `Big` (and a whole Float equal to one) is kept under its digits, so `d[2**70]` and `d[2.0**70]` meet as in Python.
- `pyrt::MOD_FN`: `a % b` with a divisor that cannot be read twice was a remainder with the sign of `a` (`-7 % f()` gave -7); it is now Python's, in one call, also in built programs (`ahs_f___py_mod`). Built programs' `ahs_i_floormod` gives Python's answers where the old sum overflowed (`1 % -2**63`, `-2**63 % -1`).
- Inside an f-string's braces a Python file's tokens are read by Python's rules: `//` is floor division there, not a comment, and `{x:{spec}}` still takes its nested spec.

## Limits

- Built programs keep 64-bit Ints: one that makes a `Big` stops with `Integer overflow`, and `ahsare run` then prints the interpreter's run, so the output is still Python's.
- An Int above 2^53 divided by `/` can differ from Python in the last digit (older than this change: the Int is made a Float first).
- `str(n)` of a very large number works digit group by digit group (quadratic); Python's 4,300-digit limit is not applied.

## Checked

- 4,000 random expressions over Ints, `Big`s and the largest and smallest Ints (`+ - * // % & | ^ << >>`, `divmod`, `abs`, `round`, comparisons, `min`/`max`/`sorted`, `/`, `float`/`int`/`str`, `math.gcd`, `pow`, `f"{n:,}"`, `f"{n:x}"`, `%d`): the interpreter prints what Python 3.13 prints, but for three `/` lines of the older 2^53 limit.
- Programs by hand (Fibonacci to 20,000, factorials, hashes, memo dicts, tuples as keys, JSON): the same as Python, also through `ahsare run` with built programs on.
- The 40 random `%` programs of DESIGN_V85 unchanged; the bench and habit programs: only `18_bigint.py`, `edge_mix.py` and the two `%` programs changed, each to Python's output; loop timings unchanged.
- `v89_tests.rs`; the crate's tests (666), clippy, the web build, `scripts/native_equivalence.py` (54 matched).
