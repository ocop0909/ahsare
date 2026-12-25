# Ahsare 0.4: sets built in one pass

> **Türkçe özet:** Sayı kümeleri artık tek geçişte kuruluyor.
> - `set(range(...))` gibi hep artan ya da hep azalan sayılardan küme yapılırken hiçbir üye aranmıyor, çünkü ikisi aynı olamaz.
> - `a & b`, `a | b`, `a ^ b`, `a - b` sonuçları her üyede ayrı ayrı denetim yapmadan ekleniyor, arama tablosu bir kez kuruluyor.
> - Kümenin Python sırası ve `sorted`, `min`, `max` için sayılar rakam okunmadan karmadan geri alınıyor.
> - `sets` 140 ms'den 101 ms'ye indi (Python 65); komut sayısı yüzde 20 azaldı. Hiçbir programın çıktısı değişmedi.

Not released yet: in `main` after 0.4.0-alpha.13.

## Why

After DESIGN_V130 a set of whole numbers was still built one member at a time through
`Dict::push_new_hashed`: each push checks the key order, lets go three walks, counts its
sequence and grows the table. `set(range(n))` also searched for each member before putting it.
`sets.py` (sets of 300,000 and 200,000 numbers met, joined and taken from one another) stayed
twice Python's time.

## What changed

- `Dict::extend_new_ints` (dict.rs): numbers no two of which are the same go into a map with
  no entries in one pass: keys and hashes pushed, the table built once. `__py_set` (pyrt.rs)
  takes it when the numbers only go up or only go down, as a `range` gives.
- `Dict::extend_absent`: keys known to be absent, with their hashes, in one pass. Into a map
  with no entries the table is built once at the end; into one with entries, it is grown once
  when it has to be. `&`, `|`, `^` and `-` of sets use it where they called
  `push_absent` for each member.
- `set_walk` and `int_keys_kept` read the numbers from the hashes the map keeps in one pass
  beside the entries, and `set_walk` visits only the counts at which CPython's table grows.

## Numbers

Release build, cloud machine, median of 9 runs (Python of 11), ms:

| program | before | after | Python 3.13 |
|---|---|---|---|
| `sets.py` | 139.6 | 100.9 | 64.5 |

Instructions (callgrind, `AHSARE_JIT_BG=0`): 636.1 M before, 510.8 M after. The 390 programs
of `bench/` print the same; `keys.py` and `sets.py` moved more than 8%, both faster.

## What is left

Sets stay about 1.6 times Python's time: each member is still a text of 18 bytes beside a
value, and the order CPython walks a set in is worked out when it is first asked for.

## Checks

- 1,500 random programs of sets made from ranges going up and down, reversed ranges, lists
  with numbers twice, comprehensions and literals, then met, joined and taken from one
  another, with members added and dropped, printed, sorted, summed and searched: the same
  output as before, also with machine code from the first pass.
- 2,000 random programs of sets from DESIGN_V71, 800 of maps with whole-number keys: the same
  output as before.
- The library tests.
