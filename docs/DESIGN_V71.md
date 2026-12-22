# Ahsare 0.4: a square in one multiplication

> **Türkçe özet:** `x ** 2` artık iki motorda da tek bir çarpma: sonuç zaten doğru yuvarlanmış olduğu için geniş aritmetiğe gerek yok, değer bit bit aynı kalıyor. Bir milyon kare toplayan döngü yorumlayıcıda 99 ms yerine 93 ms (Python 127), varyans hesaplayan derlenmiş program 52 ms yerine 46 ms.

Not released yet: in `main` after 0.4.0-alpha.10.

## Why

Since DESIGN_V60 a Float raised to a whole power is correctly rounded on every platform: the power is worked out in double-double arithmetic and rounded once. For `x ** 2`, the most common power in programs (variance, distance, error terms), that cost about thirty multiply-and-add steps, where one multiplication gives the same bits: the product of two doubles rounded once is already the correctly rounded square. The same holds for `x ** 1`.

## What

`whole_power` in `stdlib.rs` and `ahs_whole_power` in `aot_runtime.c` answer exponents 1 and 2 (not negative) with `x` and `x * x`. Every other exponent goes the old way.

## Measured

Median of 5 to 9 runs, ms. Interpreter, a loop that adds a million squares: 99 → 93 (Python 127). Built, mean and variance of 300,000 sines: 52 → 46 (Python 53).

## Checked

- 100,000 random Floats from 1e-100 to 1e100: `x ** 2`, `x ** 2.0`, `(-x) ** 1`, `x ** 3` and `x ** -2` print the same bits as before in the interpreter, and the built program prints the same as the interpreter. (Python's `x ** 2` goes through the C library's `pow`, which is off by one unit in the last place for about one value in forty here; Ahsare was correctly rounded before and still is.)
- New tests in `v70_tests.rs`; library tests pass.
