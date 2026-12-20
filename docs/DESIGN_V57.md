# Ahsare 0.4, fifty-seventh round: `for k, v in m` over a map without a list of pairs

> **Türkçe özet:** Sözlükte en sık yazılan döngü `for k, v in m:` önce bütün bir `[anahtar, değer]` çift listesi kuruyor, sonra her turda çifti açıyordu. 100.000 anahtarlı bir sözlükte beş tur yorumlayıcıda 185 ms sürüyordu (Python 79 ms). Artık sözlük anahtarlarıyla yürünüyor, değer aynı sözlükten okunuyor: 89 ms. Derlenmiş programda 94 ms'den 83 ms'ye indi. Çıktı ve hata raporları aynı.

Not released yet: in `main` after 0.4.0-alpha.9.

## What changed

The parser writes `for k, v in pairs:` as a loop over `__pairs(pairs)`, which turns a map into a list of `[key, value]` lists, each unpacked on every turn. Rounds fifty-five and fifty-six took the pairs out of `enumerate` and `zip`; `count_in_loops` in `desugar.rs` now also writes the general two-name loop as:

```text
__pairs_of_1 = pairs
if type(__pairs_of_1) == "Map":
    for __for_item_1 in __pairs_of_1:
        k = __for_item_1
        v = __pairs_of_1[__for_item_1]
        ...
else:
    (the loop as the parser wrote it, over __pairs_of_1)
```

- A map is walked by its keys, in the order `__pairs` gives them, and each value is read from the same map held under a hidden name. The body's changes to the map's own name do not reach that value (maps are values), so `v` is what the list of pairs held.
- Anything else (a list of pairs, or a value that cannot be unpacked) takes the loop exactly as before, with the same errors.
- The body is written twice, so only the innermost loop over pairs is rewritten; an outer one that holds another keeps its form and no body is copied more than once.
- The hidden names are left out of error reports. A program with its own function named `type` keeps its loops as written.

## Numbers

Release build, cloud machine, median of three:

| program | interpreter before | after | built before | after | Python 3.13 |
|---|---|---|---|---|---|
| 5 × `for k, v in m` over 100,000 text keys | 185 ms | 89 ms | 94 ms | 83 ms | 79 ms |

## Checked

- 300 random programs with two-name loops over maps (text, number, Bool, Float and list keys), lists of pairs, lists that cannot be unpacked, texts and Ints, with `continue`, `break`, the map changed, a key removed and the loop names changed in the body, nested pair and `enumerate` loops, loops in functions and under `try`, and one program in ten with its own `type`: the same output and the same full error reports as the interpreter before this change (200 of them end in an uncaught error).
- 300 more over maps and lists of pairs only (none ends in an error): the same output; 100 of them built give the interpreter's output.
- The `ahsare-lang` library tests.
