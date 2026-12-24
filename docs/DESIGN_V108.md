# Ahsare 0.4: sorting and picking by a key without pairs, and `print` as instructions

> **Türkçe özet:** `sorted(xs, key=f)`, `max(xs, key=f)` ve `min(xs, key=f)` artık her eleman için bir `[anahtar, eleman]` çifti kurmuyor.
> - Anahtarlar ve elemanlar iki ayrı listede toplanıyor; `max` ve `min` sıralamadan tek geçişte en büyüğü ya da en küçüğü buluyor. 300.000 elemanda `sorted(key=...)` 110 ms'den 61 ms'ye (Python 66), `max(key=...)` 106 ms'den 35 ms'ye indi (Python 38).
> - `max` ve `min` anahtarı Python'daki sırayla hesaplıyor: hata veren ilk eleman Python'daki gibi aynı eleman; boş listede artık Python gibi `ValueError` çıkıyor (önceden `IndexError`).
> - `print(...)` artık ağaç yorumlayıcısına düşmüyor: içindeki ifadeler komutlarla çalışıyor. `print(max(xs, key=f))` 117 ms'den 37 ms'ye indi.
> - Başka hiçbir çıktı değişmedi: 1.400 rastgele Python programı ve 700 rastgele `.ahs` programı tam hata raporlarıyla öncekiyle aynı.

Not released yet: in `main` after 0.4.0-alpha.13.

## Why

A survey of eight patterns models write often found two far behind Python. `max(data,
key=lambda x: x % 1000)` over 300,000 numbers took 106 ms (Python 13 ms of work in 38), and
`sorted(data, key=lambda x: -x)` 110 ms (Python 66). The translation wrote both through `__by`,
the sort behind `xs by key`: a comprehension made a two-item list `[f(x), x]` for every element,
`__by` read them back and sorted, and `max` sorted a reversed copy of the list to take the last
element. Most of the time went to making and freeing the pairs, the rest to a sort `max` never
needed. A statement `print(...)` ran entirely on the tree walker, so the same call inside a
`print` took 117 ms.

## What changed

- **`max(xs, key=f)` and `min(xs, key=f)`** are written as two new built-ins, `__maxby` and
  `__minby`, given the same pairs `__by` is given. They make the checks `__by` makes (the same
  errors for keys that cannot be ordered) and then take the first element with the largest or
  the smallest key in one pass. An empty list is ``` `max` of an empty list ```, which a program
  read by Python's rules catches as `ValueError: max() iterable argument is empty`, as Python
  does; before it was an `IndexError` from reading the last item of an empty list. The key is now
  worked out for the elements in their order, not in reverse, so the first element whose key
  fails is the one Python names. Both built-ins have C twins for built programs.
- **The pairs are never made.** A call of `__by`, `__maxby` or `__minby` of a comprehension whose
  item is a pair compiles to the comprehension's own instructions with `CompPrep { by }`: a new
  `CompKey { base, t, x }` puts the key on a list of keys and the element on a list of elements,
  and a new `CompByEnd { base, dst, x, by }` makes the sorted list, or the first best element,
  from the two (`stdlib::by_sorted`, `stdlib::by_best`, the code `__by` itself now uses). Errors
  come where they came: after every element is gathered, as `__by` made them.
- **`print` as instructions.** `print(a, b)` compiles each argument into a temporary followed by
  `Show { t }`, which turns it into the text `print` writes (the error for a secret comes right
  after its own value, as before), and `PrintLine { base, n, dst }` writes the line, closing a
  line left open by `print(.., end="")` as the tree walker did.

## Numbers

Release build, cloud machine, median of 15 interleaved runs, ms:

| program | before | after | Python 3.13 |
|---|---|---|---|
| `bench/pyspeed/keys.py`: a sort by a key, a sum of a generator, `max` by a key | 225.0 | 100.2 | 86.8 |
| `sorted(data, key=lambda x: -x)[:5]` over 300,000 numbers | 109.5 | 60.5 | 66.4 |
| `print(max(data, key=lambda x: x % 1000))` | 116.8 | 37.1 | 38.0 |
| `m = max(data, key=lambda x: x % 1000)` | 106.1 | 35.4 | 38.2 |

The 369 `.py` programs under `bench/` print the same; none moved by more than 8%.

## Checked

- 1,400 random Python programs (the comprehensions, `dict(...)` and `zip` of DESIGN_V107, printed
  in many ways) and 700 random `.ahs` programs (`xs by key`, `print` of several values with calls
  that print): the same output, exit code and full error report as the build before, also with
  machine code asked for at every first pass.
- 700 random Python programs of `sorted`, `max` and `min` with keys of every kind (lambdas, `len`,
  `str`, `abs`, `d.get`, keys that fail, mixed kinds, empty lists), printed, assigned, in
  functions, loops and `try`. The same output as before but where `max` and `min` changed as
  above: 69 empty lists now stop on `` `max` of an empty list `` (or are caught as `ValueError`),
  and in 18 the first key to fail, or the kinds an error names, follow the elements' order;
  in each of these Python fails the same way the new build does.
- The `ahsare-lang` library tests, four new ones in `v108_tests.rs`, and clippy.
