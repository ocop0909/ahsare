# Ahsare 0.4: math functions with the same bits on every platform

> **Türkçe özet:** `sin`, `cos`, `tan`, `asin`, `acos`, `atan`, `atan2`, `exp`, `log`, `log2`, `log10` ve `hypot` artık dilde var; `.py` dosyalarında `math.sin(x)` gibi yazımlar da çalışıyor (önce `math.sin` bilinmeyen ad hatası veriyordu).
> - **Farkı.** Python ve C programları bu işlevleri işletim sisteminin kütüphanesinden alır; sonuç Linux'ta, macOS'ta ve Windows'ta son basamakta farklı çıkabilir. Ahsare'de her işlev yalnızca her yerde aynı yuvarlanan işlemlerle (toplama, çarpma, bölme, karekök) yaklaşık 106 bitle hesaplanıyor ve bir kez yuvarlanıyor: her platformda, yorumlayıcıda da derlenmiş programda da aynı bitler.
> - **Doğruluk.** 24.000 rastgele denemede Ahsare'nin hepsi en doğru yuvarlanmış sonuçla aynı; Python'un kullandığı sistem kütüphanesi (glibc) 22'sinde son bitte yanılıyor. `sin(1e22)` gibi büyük sayılar için π'nin 1.400 biti kullanılıyor.
> - **Hız.** Önce hızlı bir yol, yalnızca sonucun yuvarlanması belirsiz kalırsa tam hesap: 1 milyon `sin` çağrısı yorumlayıcıda 168 ms, derlenince 105 ms (Python 87); `exp` derlenince 64 ms (Python 75). Mevcut `x ** 1.7` de aynı yoldan hızlandı: 810 → 289 ms, sonuçlar eskisiyle birebir.
> - **Sınır.** Yorumlayıcıda Python'dan yaklaşık 2 kat yavaş; `math.factorial`, `math.comb` gibi tam sayı işlevleri henüz yok.

Not released yet: in `main` after 0.4.0-alpha.9.

## Why

A sweep of ten Python programs of the kind a model writes found `math.sin(x)` stopping with `unknown symbol math`: only `sqrt`, `floor`, `ceil`, `pow` and `gcd` of the math module were known. Trigonometry, `exp` and `log` are in a large share of the numeric programs models write.

Adding them as calls to the platform's `sin` or `log` would break a property Ahsare already keeps for `**` (stdlib.rs, `float_power`): a program prints the same digits on every platform and in every engine. The platform libraries do not agree in the last bit (glibc, Apple's libm and Microsoft's UCRT each round some arguments differently), and a printed Float shows every bit.

## What

`det_math.rs` (interpreter) and the `ahs_dm_*` block of `aot_runtime.c` (`ahsare build`) run the same steps, using only `+ - * /`, `sqrt` and `floor`, every rounding kept apart (`volatile` in C, so no compiler fuses a multiply and an add):

- **Argument reduction** for `sin`, `cos`, `tan`: `x mod pi/2` with `pi/2` in four Floats (212 bits) below `2^52`; above it the Payne-Hanek method with 1,408 bits of `2/pi`, done in 32-bit limbs.
- **Kernels** in double-double (about 106 bits): Taylor series of `sin` and `cos`; `atan` from a table of `atan(j/8)` and a short series; `asin` and `acos` through `atan` of `x / sqrt(1 - x^2)` and its inverse (no cancellation near 1); `exp` and `log` from the double-double steps `**` already used; `log2`, `log10` and `log(x, base)` divide by a double-double logarithm; `hypot` takes exact squares and a double-double square root, scaled by a power of two.
- **Two speeds** (Ziv's method): a quick form carries the large terms in double-double and the small ones as Floats, good to about 2^-69. When no Float halfway point lies within 2^-66 of its result, that result is the correctly rounded one and is returned. Otherwise (about one call in ten thousand) the careful form, every term in double-double, decides. `**` with a Float exponent takes the same quick form first.
- `math.sin`, `math.cos`, ..., `math.tau` in a `.py` file name these built-ins. A wrong argument stops the program as Python's `ValueError` does: `log(0)`, `asin(2)`, `sin(inf)`, `exp(1000)` (Python's `OverflowError`).

## Measured

Correctness, against a 300-bit computation (mpmath), random arguments over small, moderate, large and huge ranges, 2,000 per function:

| | wrong in the last bit |
| --- | --- |
| Ahsare, interpreter | 0 of 24,000 |
| Ahsare, `ahsare build` | 0 (bit for bit the interpreter's) |
| glibc 2.39 (what Python uses on Linux) | 22 of 24,000 |

The careful form alone, forced for every call: 0 of 1,800 wrong, built and interpreted the same. `**` with a Float exponent, 6,000 random pairs: the same bits as before this change, 0 wrong (Python 3).

Speed, 1,000,000 calls in a loop, median of 3, ms (the loop alone, with `sqrt`, takes 45):

| | interpreter, careful form only | interpreter, quick form | `ahsare build` | Python 3.13 |
| --- | --- | --- | --- | --- |
| `sin` | 893 | 168 | 105 | 87 |
| `atan` | 408 | 162 | | 85 |
| `exp` | 327 | 118 | 64 | 75 |
| `log` | 394 | 171 | 92 | 86 |
| `x ** 1.7` | 810 | 289 | | 90 |

In the C runtime the steps are kept apart by `#pragma STDC FP_CONTRACT OFF` rather than by `volatile` (which the older power code uses): with `volatile` the built program took 463 ms for the `sin` loop.

## Checked

- 24,000 random calls: interpreter and built program bit for bit the same, all correctly rounded.
- 399 programs in the repository: the same output as before; `scripts/native_equivalence.py` and `bench/habits` (191 of 192) as before.
- The careful form forced on (both engines): the same and correctly rounded.
- 6,000 random Float powers: the same bits as the build before this change, interpreted and built.
- Library tests of ahsare-lang pass, new tests in `v60_tests.rs`.
