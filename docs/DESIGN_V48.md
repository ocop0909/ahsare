# Ahsare 0.4, forty-eighth round: built programs write a Float without `printf`

> **Türkçe özet:** `ahsare build` ile derlenmiş programda her ondalık sayı yazımı (`print(x)`, `str(x)`, `"{x:.2f}"`) en kısa basamakları bulmak için `printf` ve `strtod` ile 17 kereye kadar deneme yapıyordu. 200.000 sayıyı `"{x:.2f}"` ile yazan program 307 ms sürüyordu; yorumlayıcı 75 ms, Python 58 ms. Artık sayıların çoğu `printf`'e hiç gitmiyor: aynı program 28 ms. Çıktı bir bayt bile değişmedi.

Not released yet: in `main` after 0.4.0-alpha.9.

## What was slow

The interpreter prints a Float as Rust's `Display` does: the shortest digits that read back to the same number, never in exponent form. The C runtime of built programs matched that with a loop in `sb_put_float`: print with `%.*e` at precision 0, 1, 2 and so on, read each back with `strtod`, stop at the first that gives the same double, then check with one or two more `printf` calls whether the value sat exactly halfway (where `printf` and Rust round differently). A value like `4567.89` costs seven `printf`/`strtod` pairs. Profiling the formatting program showed `printf_fp` and `strtod` taking most of the time.

## What changed

`sb_put_float_short` runs first. For `k = 0, 1, 2, ...` digits after the point it takes `m = round(|x| * 10^k)` and checks `m / 10^k == |x|`. The first `k` that passes gives the digits of `m`, written with the point `k` places from the right.

Why this is the same answer, as long as `m` stays below 10^15 and `k` at most 22:

- `m` and `10^k` are exact doubles, so `m / 10^k` is the correctly rounded value of the decimal `m · 10^-k`, the same rounding `strtod` does. A pass means that decimal reads back to `x`.
- Below 10^15 the interval of decimals that read back to `x` is narrower than `10^-k`, so at most one decimal with `k` digits after the point fits, and the product `|x| * 10^k` is off by far less than one half, so rounding it finds that decimal when it exists.
- Fewer digits after the point means fewer significant digits, so the first `k` gives the shortest digits, which is what Rust prints. When the interval reaches across a power of ten, that power of ten itself passes first.
- The digits are exact, so the halfway question never comes up.

A Float that needs more than 15 significant digits, or is very large or very small, finds no `k` and takes the old loop unchanged.

## Numbers

Median of three runs, cloud machine, clang 18:

| program | before | after | Python 3.13 |
|---|---|---|---|
| 200,000 × `"{x:.2f}"` | 307 ms | 28 ms | 58 ms |

## Checked

- The fast path against the old loop in a C harness: 8,000,000 doubles (random bits, short decimals, `.2f` style values, every magnitude from 1e-20 to 1e20, values one to five steps away from short decimals), 0 different; about half took the fast path.
- 150 random programs that print Floats through `print`, `str`, lists and the `.0f`, `.2f`, `.5f` formats, including 5e-324, the largest double and 0.30000000000000004: built and interpreted output the same.
- Three of them built with ASan and UBSan: clean.
- The `aot` lang tests and `scripts/native_equivalence.py`.
