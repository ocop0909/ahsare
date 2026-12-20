# Ahsare 0.4, fifty-sixth round: `for a, b in zip(xs, ys)` without a list of pairs

> **Türkçe özet:** `for a, b in zip(xs, ys):` önce bütün bir çift listesi kuruyor, sonra her turda çifti açıyordu. 200.000 öğede bu döngü yorumlayıcıda 82 ms sürüyordu (Python 51 ms). Artık iki tarafın öğeleri birer düz listeye alınıyor ve döngü konumla ilerliyor: 25 ms. Çıktı ve hata raporları aynı.

Not released yet: in `main` after 0.4.0-alpha.9.

## What changed

Round fifty-five (`docs/DESIGN_V55.md`) took the pairs out of `enumerate` loops. The same pass, `count_in_loops` in `desugar.rs`, now also writes the parser's form of `for a, b in zip(xs, ys):` as:

```text
__zip_left_1 = [__zip_item_1 for __zip_item_1 in xs]
__zip_right_1 = [__zip_item_1 for __zip_item_1 in ys]
for __for_item_1 in 0..min(len(__zip_left_1), len(__zip_right_1)):
    a = __zip_left_1[__for_item_1]
    b = __zip_right_1[__for_item_1]
    ...
```

The two comprehensions read exactly what `zip` reads (`iteration_items` of each side: list items, characters, map keys), the left side first, so the same error comes first and is reported on the same line; the loop stops at the shorter side as `zip` does. Each side is copied once into a list, which costs far less than one two-item list per turn. The hidden names are left out of error reports, so a report lists what it listed before. A program with a function of its own named `zip`, `len` or `min` keeps its loops as written (and one named `enumerate` keeps its `enumerate` loops).

## Numbers

Release build, cloud machine, median of three, `AHSARE_NATIVE=0`:

| program | before | after | Python 3.13 |
|---|---|---|---|
| `for a, b in zip(xs, ys)` over 200,000 Ints | 82 ms | 25 ms | 51 ms |

## Checked

- 300 random programs with `zip` loops over lists, texts, maps, empty values, nested lists, an Int or a Float on either side (the error), sides of different lengths, names changed in the body, `continue`, `break`, nested `zip` and `enumerate` loops, loops in functions and under `try`, and changes to a side inside the loop: the same output and the same full error reports as the interpreter before this change (145 of them end in an uncaught error).
- The ones that end without an error, built: the same output as the interpreter.
- The `ahsare-lang` library tests.
