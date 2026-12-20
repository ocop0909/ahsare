# Ahsare 0.4, fifty-fifth round: `for i, x in enumerate(xs)` without a list of pairs

> **Türkçe özet:** `for i, x in enumerate(xs):` önce `[[0, xs[0]], [1, xs[1]], ...]` diye bütün bir çift listesi kuruyor, sonra her turda o çifti açıyordu. 200.000 öğelik bir listede bu döngü yorumlayıcıda 70 ms, derlenmiş programda 26 ms sürüyordu. Artık döngü listenin kendisini yürüyor ve sırayı gizli bir sayaç veriyor: yorumlayıcıda 10 ms, derlenmiş programda 5 ms. Çıktı ve hata raporları aynı.

Not released yet: in `main` after 0.4.0-alpha.9.

## What changed

The parser turns `for a, b in pairs:` into a loop over `__pairs(pairs)` with a hidden name for each pair and two checked reads of it (`__unpack`). With `enumerate(xs)` as `pairs`, that built a two-item list for every item before the first turn, and unpacked it on every turn.

A new pass, `count_in_loops` in `desugar.rs`, finds exactly that form (the parser's own loop over `__pairs(enumerate(items))` that begins with the two reads) and writes it as:

```text
__enum_count_1 = 0
for __for_item_1 in items:
    i = __enum_count_1
    __enum_count_1 += 1
    x = __for_item_1
    ...
```

`enumerate` walks a value as `for` does (`iteration_items`: list items, characters, map keys, and the same error for anything else), so `i` and `x` take the same values in the same order, `continue` and `break` behave as before (the counter moves before the body), and an error in `items` stops the program at the same line with the same report. The loop keeps its hidden name, so an error report lists the same names as before. The pass runs after `x.enumerate` has become `enumerate(x)`, does not run for `ahsare prove` (which reads the program as written), and leaves alone a program that defines its own `enumerate`. Both engines and `ahsare build` run the rewritten loop.

## Numbers

Release build, cloud machine, median of three:

| program | interpreter before | after | built before | after | Python 3.13 |
|---|---|---|---|---|---|
| `for i, x in enumerate(xs)` over 200,000 Ints | 70 ms | 10 ms | 26 ms | 5 ms | |
| the same plus a filter and a `zip` loop | 89 ms | 30 ms | | | 60 ms |

## Checked

- 300 random programs with `enumerate` loops over lists, texts, maps, empty values, nested lists, an Int (the error), loop names changed in the body, `continue`, `break`, nested `enumerate` loops, loops inside functions and under `try`, `xs.enumerate`, and a loop that pushes onto the list it walks: the same output and the same error reports as the interpreter before this change.
- 120 of them built: the same output as the interpreter.
- The `ahsare-lang` library tests.
