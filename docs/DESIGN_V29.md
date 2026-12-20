# Ahsare 0.4, twenty-ninth round: number and tuple keys, `defaultdict` and `Counter`

> **Türkçe özet:** Ahsare'de sözlük anahtarı yalnızca metin olabiliyordu: `d[3] = "x"` ya da `seen[(x, y)] = 1` programı "Map key must be a string" diyerek durduruyordu; `defaultdict` ve `Counter` bilinmeyen isimdi. Modellerin yazdığı programlarda bu, en sık rastlanan duruş sebeplerinden biriydi (oda, labirent, ızgara, sayım).
> - **Yapılan.** Anahtar artık bir sayı, `Float`, `Bool`, `()` ya da bunların listesi (Python'daki demet) olabilir; `for k in d`, `d.keys()`, `d.items()` ve yazdırma anahtarı kendi değeriyle verir, sayı anahtarları sayı sırasıyla gezilir. `defaultdict(int)`, `defaultdict(list)`, `defaultdict(set)`, `defaultdict(lambda: ...)` ve `Counter(...)` düz sözlük olarak çalışır: `d[k] += 1`, `d[k].append(x)` eksik anahtarı varsayılan değerle başlatır; `Counter`da `most_common`, `update`, `subtract`, `total`, `elements` var.
> - **Her motorda.** Yorumlayıcı, makine kodu, `ahsare build` ile derlenen C programı ve tarayıcı aynı anahtarları aynı biçimde tutar; derlenmiş program yorumlayıcıyla aynı çıktıyı verir.
> - **Kural.** Bunlar önceden hata veren programlardı, bu yüzden `.ahs` dosyalarında da geçerli. Bir kayıt (`model`) ya da sözlük anahtar olamaz.
> - **Ölçülen.** 184 alışkanlık programında Python'la aynı çıktı 170'ten 177'ye çıktı; modellerin yazdığı 30 tam programdan değişmeden çalışan 17'den 19'a çıktı (oda ve labirent programları).
> - **Sınır.** Demet hâlâ liste gibi yazılır (`(1, 2)` yerine `[1, 2]`); sözlük, Python'daki gibi eklenme sırasıyla değil anahtar sırasıyla gezilir.

Not released yet: in `main` after 0.4.0-alpha.9.

## Why

After the twenty-eighth round, 13 of the 30 whole programs sessions wrote still did not pass. Two of them (`rep-w-rooms`, a reservation system keyed by room number, and `wish-1-maze`, a breadth-first search keyed by `(row, col)`) stopped on their first map write with `Map key must be a string, found Int`; four habit programs stopped the same way or at `defaultdict` / `Counter`. A model that writes Python reaches for these without a second thought: a grid keyed by coordinates, a count per word, a list per group.

## What changes

| Written | Read as |
| --- | --- |
| `d[3] = "x"`, `d[-1]`, `3 in d`, `d.get(3, 0)`, `del d[3]`, `d.pop(3)` | a key that is the number `3` |
| `seen[(r, c)] = 1`, `(r, c) in seen` | a key that is the list `[r, c]` (a tuple is a list) |
| `d[1.5]`, `d[True]`, `d[None]` | a `Float` key; `True` is the key `1` and `2.0` the key `2`, as in Python; `()` |
| `for k in d`, `d.keys()`, `d.items()`, `{k: v for ..}`, `print(d)`, `json.dumps(d)` | each key as its value: `3`, `[1, 2]`; JSON writes `"3"`, as Python does |
| `defaultdict(int)`, `(list)`, `(set)`, `(str)`, `(float)`, `(dict)`, `(lambda: [0, 0])`, `(make)` | `{}`; before a line that reads or changes `d[k]` (`d[k] += 1`, `d[k].append(x)`, `print(d[k])`), the default is put in when `k` is missing, as Python does; a key worked out by a call is worked out once before the line; a key a comprehension or a `while` condition works out only gets the default |
| `Counter(xs)`, `Counter("text")`, `Counter()` | a map of counts; a read of a missing key is `0` and puts nothing in; `c[k] += 1` starts at `0` |
| `c.most_common(n)`, `c.update(xs)`, `c.subtract(xs)`, `c.total()`, `c.elements()` | helpers of the language; `most_common` orders by count, largest first |

A key that is a record, a map or a quantity stops the program: `Map key must be a string, a number, a Bool or a list of these, found P`, with a repair line that suggests keying by one of its fields. A missing number key reads `Key 99 not found in map`; caught as a `KeyError`, its text is `99`, as in Python.

A program's own class or function called `Counter` or `defaultdict` stays its own.

## How

A map keeps its keys as texts, and that stays so (`dict.rs`, `AMap` in the C runtime). A key that is no text is kept as a text that begins with the character 0, which no ordinary key does (`map_keys.rs`, `ahs_key_enc` in `aot_runtime.c`, the same bytes on both sides):

- a whole number: `i` and 16 hex digits of the number with its sign bit flipped, so the texts sort as the numbers and a map with number keys is walked in the order of the numbers;
- a `Float`: `f` and 16 hex digits of its bits, made to sort as the numbers; a whole `Float` is the whole number;
- `()`: `n`; a list: `l`, then each item's own key with the characters 1 and 2 escaped and a 1 after it;
- a text that itself begins with the character 0: `s` and the text.

Every place where a value becomes a key goes through one function, and every place where a key becomes a value (a `for` loop over a map, `keys`, `items`, the pairs of `for k, v in m`, printing, JSON, the message of a missing key) through the other. The fast paths of the interpreter and the C runtime take text keys only and leave every other key to the general path, so programs with text keys do exactly what they did.

`defaultdict` and `Counter` are a pass before any engine runs (`habit_dict.rs`): it notes the names and fields given one, turns the call into a map (`Counter(xs)` into `__py_counter(xs)`), puts `if not d.contains(k): d[k] = default` before each line that reaches for an element (a key worked out by a call goes into a name first), turns a read inside a comprehension or a `while` condition into `d.get(k, default)`, and the methods of a `Counter` into helpers.

## What does not change

- A program whose keys are all texts: the comparers below show no difference, natively and in the built program.
- A tuple prints as a list, and a map is walked in key order (Python: insertion order); the order is the next piece.
- A `defaultdict` handed to a function under another name gets no default there (`def add(counts, w): counts[w] += 1` stops at a missing key); a nested `defaultdict(lambda: defaultdict(int))` gives a default only at the outer level.

## Measured

- Habit programs (`bench/habits`): three new ones (`grid_tuple_keys`, `counter_methods`, `defaultdict_groups`), 184 in all. `main` before this round (28087f5): 170 the same as Python, 1 printing something else, 13 stopping. Now: 177, 1 (`{:.1f}` at a half), 6 (`*args` twice, `|` on sets and maps, `re`, `nonlocal`).
- 30 whole Python programs sessions wrote, unchanged, against their hidden cases: 17 → 19 (`rep-w-rooms` and `wish-1-maze` pass every case).
- Old build (`main` 28087f5) against new: 104 programs of the repository, 0 different; 2000 random programs, 0 different apart from two that end out of memory in both; 14,928 programs at the limits, 0 different; 3708 programs for the new paths of earlier rounds, 26 different, every one a program that stopped at `Map key must be a string, found Int` and now runs on (or stops at the missing key it reaches next).
- Language tests 436 passed (the native tests compare built programs with the interpreter on number keys too), the browser build's 153 checks, `scripts/native_equivalence.py` 0 mismatched.
