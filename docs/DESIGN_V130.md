# Ahsare 0.4: a whole-number key hashes as its number

> **Türkçe özet:** Sözlük ve kümelerde sayı anahtarının karması artık sayının kendisinden hesaplanıyor ve geri çevrilebiliyor.
> - Bir sayıyla arama yapılırken anahtar metni yazılmıyor; kümenin sırası bulunurken ya da `sorted`, `min`, `max` çalışırken rakam okunmuyor, sayı karmadan geri alınıyor.
> - `memo_clear` 41 ms'den 22 ms'ye indi (Python 32), `dict_comp` 69 ms'den 49 ms'ye (Python 61), `int_keys` 53 ms'den 33 ms'ye (Python 80), `append_by_number` 26 ms'den 16 ms'ye (Python 42). Kümeler 201 ms'den 181 ms'ye indi; Python 84, yani hâlâ iki katı.
> - Bir programın gördüğü hiçbir şey değişmedi: 800 rastgele sayı anahtarlı sözlük programı, 2.000 küme programı ve 1.400 genel program eski sürümle aynı çıktıyı veriyor.

Not released yet: in `main` after 0.4.0-alpha.13.

## Why

A map keeps its keys as texts (DESIGN_V30); a whole number is the 18-byte text `"\0i"` and
sixteen hex digits (DESIGN_V114 writes it on the stack). Every search with a number wrote that
text, hashed its 18 bytes and compared 18 bytes; every walk of a set of numbers (CPython's
order, DESIGN_V71) and every `sorted`, `min` or `max` of one read the digits back. Memos,
`{i: ..}` comprehensions and sets of numbers were the programs of `bench/pyspeed` still behind
Python.

## What changed

- `dict.rs`: the hash of a whole-number key is `int_hash(n)`, the last steps of splitmix64.
  Each step can be undone, so no two numbers share a hash and `int_of_hash` gives the number
  back. `hash_of` of a text that is a whole-number key decodes it (eight digits at a time) and
  hashes the number; any other text hashes as before.
- `Dict::find_int(n)` probes with `int_hash(n)`: an entry whose hash is that and whose key is
  shaped as a number is the one, since the hash settles the number. No key is written.
  `get_int`, `get_int_mut` and `put_int` (which writes the key only when it is new) stand on it.
- `Dict::int_at(at)` reads the number of entry `at` from its hash where the map keeps hashes.
  `set_walk` and `int_keys_kept` (`sorted`, `min`, `max`, `sum`) use it.
- The places that searched with a whole number now call these: `m[k]` (interpreter.rs),
  `k in m` and `m.get(k, d)` (vm.rs), `m[k] = v` in the instruction list and in machine code,
  `m[k].append(v)` (both), the place walk of `m[k] op= v` (eval.rs), `{k: v for ..}` and
  `set(items)`.

Where entries sit in the table changes; the order a program sees does not hang on hashes
(insertion order for Python, key order for Ahsare, CPython's own hash for a set's walk).

## Numbers

Release build, cloud machine, median of 9 runs (Python of 15), ms (`bench/pyspeed`, times in
`dictmake.json`):

| program | before | after | Python 3.13 |
|---|---|---|---|
| `memo_clear.py` | 40.8 | 22.0 | 32.4 |
| `dict_comp.py` | 68.8 | 49.3 | 61.2 |
| `int_keys.py` | 52.6 | 33.2 | 79.9 |
| `append_by_number.py` | 26.3 | 16.0 | 42.0 |
| `sets.py` | 201.1 | 180.6 | 84.4 |

The 390 programs of `bench/` print the same; six moved more than 8%, all faster (`keys.py`
59.6 to 52.7 besides the five above).

## What is left

Sets stay about twice Python's time: each member is still a text of 18 bytes and a value
beside it, and its place in CPython's order is worked out by placing the members in a table.

## Checks

- 800 random programs of maps with whole-number keys (negative, past 2^62, next to `True`,
  `1.0`, texts and tuples; `get`, `pop`, `del`, `setdefault`, `update`, comprehensions): the
  same output and errors as before, as instructions and with machine code from the first pass.
- 2,000 random programs of sets, 600 of `defaultdict` and `Counter`, 500 of `clear`, 1,400
  others: the same output as before.
- `dict.rs`: numbers come back from their hashes and are found by them in small and large maps.
- `v130_tests.rs`, and the library tests.
