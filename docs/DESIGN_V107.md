# Ahsare 0.4: maps made in one step

> **Türkçe özet:** `.py` dosyalarında sözlük kurmanın en sık üç yolu artık ara liste kurmadan doğrudan sözlüğe yazıyor.
> - `{k: v for x in ...}` önce bir `[k, v]` çiftleri listesi kurup sonra onu sözlüğe çeviriyordu; şimdi her çift doğrudan sözlüğe giriyor. 500.000 elemanlı üretim 284 ms'den 80 ms'ye indi (Python 72).
> - İki değişkenli üretim (`{k: v * 2 for k, v in d.items()}`, `[... for k, v in çiftler]`) artık ağaç yorumlayıcısında değil komutlarla çalışıyor ve `d.items()` için çiftler hiç kurulmuyor: anahtarlar ve değerler sözlükten olduğu gibi okunuyor.
> - `dict(çiftler)` ve `dict(zip(anahtarlar, değerler))` tek adımda kuruluyor, derlenmiş programlarda da. `dict(zip(range(300000), range(300000)))` 136 ms'den 44 ms'ye indi.
> - Sözlük büyürken anahtarların özeti yeniden hesaplanmıyor; iki metnin toplanması (`"item" + str(i)`) yerinde yapılıyor.
> - Çıktılar ve hata raporları değişmedi: 1.400 rastgele programda (5.600 ifade) eski sürümle, makine koduyla ve derlenmiş programla aynı.

Not released yet: in `main` after 0.4.0-alpha.13.

## Why

A survey of the patterns models write most in Python found one where the interpreter was far
behind Python: building a dict. `{i: str(i) for i in range(500000)}` took 271 ms against
Python's 71. The parser writes a dict comprehension as `__py_dict([[k, v] for ...])`, so each
element made a two-item list, and the prelude's `__py_dict` then walked that list and stored
each pair with `m[p[0]] = p[1]`. Comprehensions with two names (`for k, v in d.items()`) were
worse: they ran on the tree walker, which unpacks every element through a call, and
`d.items()` made a list of pairs first.

## What changed

- **Dict comprehensions as instructions.** `__py_dict` of a comprehension whose item is a pair
  compiles to the comprehension's own instructions with `CompPrep { map: true }`, which starts
  a map instead of a list, and a new `CompPut { base, t }`, which stores the value in `t + 1`
  under the key in `t` as `m[k] = v` stores it (the key's error, a secret, comes before anything
  is changed). No pair is made.
- **Two names.** A comprehension over anything but a range with two names now compiles too. Each
  element comes into a temporary and a new `CompSplit { t, a, b }` splits it: a list of two as
  it is, anything else as `a, b = v` splits it, with the same errors. `__pairs(m)` (what the
  parser writes for `for k, v in m`) and `m.items()` as the source take the map itself: its keys
  are walked and its values wait beside them, so no pairs are made. Anything but a map gets
  exactly what `__pairs` or `.items()` gave before.
- **`dict(pairs)`.** The prelude's `__py_dict` first asks a new built-in, `__py_dictof`, which
  makes the map in one step when every element is a list of two or more whose first item can be
  a key; anything else (`false`) takes the loop as written, with its errors.
- **`dict(zip(keys, values))`** becomes `__py_dictzip(keys, values)`, whose built-in
  `__py_zipdict` makes the map from two lists with no pairs between them, and otherwise calls
  `__py_dict(zip(keys, values))` as before. A program with its own `zip` keeps its call. Both
  built-ins have their C twins, so built programs take them too.
- **Smaller costs on the way.** A map that grows builds its larger table from the hashes it
  already holds, not by hashing every key again. A whole-number key is written straight into its
  text (`map_keys::key_text`). Two whole numbers made into a pair are kept plain from the start.
  `a + b` of two texts makes the joined text from where they are.

## Numbers

Release build, cloud machine, median of 15 interleaved runs, ms (`bench/pyspeed`):

| program | before | after | Python 3.13 |
|---|---|---|---|
| `dict_comp.py`: `{i: str(i) for i in range(500000)}` | 284.5 | 79.9 | 72.0 |
| `dict_items.py`: 300,000 keys made, then `{k: v * 2 for k, v in d.items() if ...}` | 310.7 | 118.9 | 125.7 |
| `dict_zip.py`: two lists, `dict(zip(...))`, then `dict([(v, k) for k, v in d.items() if ...])` | 245.8 | 102.2 | 95.3 |
| `dict(zip(range(300000), range(300000)))` | 136 | 44 | 31 |

Built programs: `dict_zip.py` 137 → 105 ms. Built dict comprehensions still took the prelude's
loop after this step (see the later step below).

The 369 `.py` programs under `bench/` print the same and take 5437 ms before, 4862 after (the
three new ones included); no other program moved by more than 8%.

## Checked

- 1,400 random programs of four statements each: dict comprehensions with one and two names over
  ranges, lists, texts, maps, `d.items()`, `zip`, `enumerate`, lists of pairs, lists of three,
  texts that cannot be split and values that cannot be walked, with and without conditions, in
  functions and loops; `dict(...)` of pairs, maps, sets and odd values; `dict(zip(...))` of
  unequal lengths. Against the build before: the same output, exit code and full error report in
  all 1,400 (with the hand-over to Python off). The same with machine code asked for at every
  first pass. 225 of them built print what the interpreter prints. Where Python differs, the
  build before differed the same way (Bool and whole Float keys shown as numbers, texts of two
  characters not split).
- 1,600 random `.ahs` programs adding texts (globals, functions, loops, map keys, errors): the
  same output and reports as before, also with machine code.
- The `ahsare-lang` library tests, four new ones in `v107_tests.rs` (Python's output, machine
  code at the first pass, the errors of pairs that cannot be split, built programs) and clippy.

## A later step: built programs

`ahsare build` now writes `__py_dict` of a comprehension whose item is a pair as the
comprehension's own loop over a new map: each pair is stored with `ahs_map_insert`, as a map
literal stores it, and no list of pairs is made (`Emitter::comp_into_map`, `emit_comp_item`).
Two costs that every built program paid go too:

- `str(n)` of a whole number writes its digits and makes the text in one step, and a whole
  number used as a map key gets its key text in one step: before, each went through a growing
  buffer that was then copied and freed.
- At the end of the program the script's names are no longer taken apart value by value: the
  process ends right after, and a leak checker still reaches every value through them. A map of
  500,000 entries cost about a quarter of `dict_comp.py`'s time in being freed.

Built, median of 11 runs, ms:

| program | before | after |
|---|---|---|
| `dict_comp.py` | 240.7 | 130.8 |
| `dict_items.py` | 202.2 | 128.4 |
| `dict_zip.py` | 102.6 | 93.2 |

Built `dict_comp.py` is still slower than the interpreter (80 ms): each text and each key is a
separate allocation in the C runtime, where the interpreter keeps short texts inline.

Checked: 400 of the random programs above built with this step and with the step before give the
same output, exit code and error line (93 of them end in an error), and 307 print what the
interpreter prints; `scripts/native_equivalence.py` matches all 54 programs it can build; 79 of
the `.py` programs under `bench/` built print the same as before (629 → 535 ms in all); the
`ahsare-lang` library tests.
