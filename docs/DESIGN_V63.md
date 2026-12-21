# Ahsare 0.4: counting letters faster than Python

> **Türkçe özet:** Bir metnin harflerinde dönen döngü artık metni önce tek harflik metinlerden bir listeye kesmiyor, metni olduğu yerde harf harf geziyor. `m.get(anahtar, varsayılan)` metin anahtarla doğrudan okunuyor, eşleme anahtarının özeti kısa anahtarlarda kopyalama çağrısı yapmıyor, `.py` dosyalarındaki `Counter(xs)` tek yerel adımda sayıyor. Yapay zekânın en sık yazdığı harf sayma döngüsü 52 ms yerine 27 ms sürüyor (Python 32), `Counter(metin)` 53 yerine 13 ms (Python 20), boş bir harf döngüsü 19 yerine 9 ms (Python 15). 400 rastgele metin döngüsü programı ve depodaki 378 program eskisiyle birebir aynı çıktıyı veriyor. Sınır: `if ch in m: m[ch] += 1` biçimi hâlâ Python'a yakın (35 ms, Python 35).

Not released yet: in `main` after 0.4.0-alpha.9.

## Why

Counting the letters or words of a text is among the first programs a model writes:

```python
freq = {}
for ch in s:
    freq[ch] = freq.get(ch, 0) + 1
```

Over 300,000 letters this took 52 ms in Ahsare and 32 ms in Python. Three costs added up:

1. `for ch in s` first cut the text into a list of 300,000 one-letter texts (12 MB) and then walked that list.
2. `freq.get(ch, 0)` went through the general method table: its arguments were copied and the name compared against dozens of methods before the map's `get`.
3. The hash of a key shorter than 8 bytes copied its tail with a call to `memcpy` on every search.

`Counter(s)` was a helper written in Ahsare, a loop of three map operations per item: 53 ms against Python's 20.

## What

- `ForInPrep` keeps a text (under 10,000,000 bytes, the loop limit) in the loop's place. `ForInNext` and `ForInMore`, and their fast case for machine code, read the next character at the byte place kept beside it (`text_next` in `vm.rs`) and give the loop's name a one-character text, which needs no allocation. Other values are walked as before. The loop walks the text it was given, so a new value of the name inside the loop changes nothing, as before.
- `m.get(key, default)` with a text key reads the map in place, before the general method table (`meth_call` in `vm.rs`). Other keys go the old way.
- `hash_of` in `dict.rs` builds the tail of a key from its bytes, giving the same hash as before without the call.
- `__tally(xs)` (`stdlib.rs`, and `ahs_f___tally` in `aot_runtime.c` for `ahsare build`) counts the items of a list, the characters of a text or the keys of a map into a new map, each item its own key, in the order they first come. The prelude's `Counter(xs)` calls it for anything but a map.

## Measured

Interpreter, median of 7 interleaved runs, ms, 300,000 letters; main before / after (Python 3.13):

| program | before | after | Python |
|---|---|---|---|
| `freq[ch] = freq.get(ch, 0) + 1` | 52 | 27 | 32 |
| `Counter(s)` | 53 | 13 | 20 |
| `for ch in s: pass` | 19 | 9 | 15 |
| `if ch in freq: freq[ch] += 1` | 53 | 35 | 35 |

The eleven loop programs of `bench/loops`: wordcount 41 → 37, the rest the same.

## Checked

- 400 random programs of text loops (one-byte, two-byte and three-byte letters, texts of 10,000 letters so that machine code runs, nested loops, `break`, `continue`, a text changed inside its loop, `get` with text, number, tuple and marked keys, `Counter` of texts, lists, tuples and maps, inside and outside functions): output the same as before in all 400.
- Every `.py` and `.ahs` program of the repository (378) prints the same as before; `scripts/native_equivalence.py` matched; a program using `Counter`, text loops and `get` prints the same built with `ahsare build` as interpreted.
- `bench/habits`: 191 of 192 the same as Python, as before; library tests of ahsare-lang pass, new tests in `v63_tests.rs`.
