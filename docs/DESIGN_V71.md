# Ahsare 0.4: tuples and sets of their own

> **Türkçe özet:** Bir `.py` dosyasında demetler ve kümeler artık kendi türleridir. Önceden ikisi de listeydi: `print((1, 2))` satırı `[1, 2]` yazıyordu ve `{1, 2} == {2, 1}` sessizce `False` veriyordu. Şimdi yazdırma, karşılaştırma, birleştirme, dilimleme, `isinstance` ve küme işlemleri Python'daki gibidir. `Counter` ve `frozenset` de öyle.
> - Kümeler artık bir karma tabloda durur: `v in s` kümenin boyundan bağımsız hızdadır.
> - Tam sayı kümeleri CPython'un gezdiği sırayla gezilir.
> - Bu turda bulunan iki ayrı sessiz ya da yanıltıcı hata: `import json; print(x)` satırının ikinci yarısı atılıyordu; `run(lambda: 3)` bir kayıt sanılıp reddediliyordu.
> - **Sonuç:** gündelik 55 programın 50'si Python'la aynı çıktıyı veriyor, farklı çıktı veren kalmadı, 5'i açık bir hatayla duruyor.

First released in 0.4.0-alpha.10.

## Why

docs/DESIGN_V69.md made objects Python's. What stayed different was quieter: tuples and sets were lists. A program that printed a pair printed brackets, and one that compared two sets compared the order their members came in. The second is a wrong answer with nothing to show for it.

## What

- **A tuple** is a list with a mark. A literal `(a, b)`, `return a, b`, `zip`, `enumerate`, `items`, `divmod`, `partition`, a match's `groups` and a key that is a tuple make one; `+`, `*` and slices keep it; `t += (1,)` makes a new one, so another name keeps the old. A tuple and a list are never equal, and joining them is a `TypeError`.
- **A set** is a map whose keys are its members, with a mark. Equality, `<=`, `|`, `&`, `-`, `^` are about members. `frozenset` is one that can be a key. A `Counter` is a map that shows itself as one.
- **The order of a set.** CPython walks a set in the order of its hash table. For whole numbers that order is the same in every run, and programs print it, so it is worked out here too, from the same rules (`set_walk` in `dict.rs`, `ahs_set_walk` in `aot_runtime.c`). For texts CPython's order changes from run to run; here it is the order they came in.
- `isinstance` and `type` tell the kinds apart, and a Bool is an `int`.
- `()` is the empty tuple, and `None` is not.
- `xs[a:b:-1]` with bounds works for every kind.

Programs in `.ahs` files are as they were: `(a, b)` is a list there.

## Checked

`bench/everyday/kinds_fuzz.py` makes random programs over nested tuples and sets of whole numbers: 14 statements each that compare, join, slice, combine, convert and print them.

| build | programs | not as in CPython |
| --- | ---: | ---: |
| interpreter | 400 | 10 |

All ten differ in one way: two members whose places in the hash table collide come in the other order after a union. The members are the same.

`bench/everyday/run.py`: 50 of 55 programs as in CPython (47 before), none that prints something else (3 before), 5 that stop with an error.

## Left

- Changing a tuple in place (`t[0] = 1`) is not refused.
- `d.items()`, `d.keys()` and `d.values()` are lists and print as lists.
- The printed order of a set of widely spread whole numbers can differ after `|` and `^`.
