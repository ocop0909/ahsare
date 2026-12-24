# Ahsare 0.4: letters and whole-number keys

> **Türkçe özet:** Metin sınamaları ve sayı anahtarlı sözlükler hızlandı.
> - `ch.isalpha()`, `isdigit`, `isalnum`, `isspace`, `isupper`, `islower` ASCII metinde çağrı yapılmadan yerinde cevaplanıyor. Uzun bir metnin harflerini sayan program 217 ms'den 49 ms'ye indi (Python 82).
> - Sayı anahtarlı sözlükte `m[k]`, `k in m`, `m.get(k, d)` ve `d[k].append(v)` anahtar için metin üretmeden arıyor; aynı yer bir kez aranıyor. Sayı anahtarlı ölçüm programı 114 ms'den 88 ms'ye indi (Python 82).
> - ASCII olmayan metinler ve öteki değerler eskisi gibi kütüphanenin yardımcısına gidiyor; cevaplar değişmedi.

Not released yet: in `main` after 0.4.0-alpha.13.

## Why

Twenty everyday idioms written the way models write them, timed against Python, left eight
behind. The two largest were counting letters (`if ch.isalpha(): cnt[ch] = cnt.get(ch, 0) +
1`, 2.7 times Python's time) and maps with whole-number keys (a memo, a `defaultdict(list)`
by `i % n`, 1.7 to 2.4 times).

- A program read by Python's rules turns `s.isalpha()` into a call of the library's helper
  `__py_isalpha(s)` (habit_prelude.txt), which walks the text and compares `c.lower()` with
  `c.upper()` for every character: a call, a loop and two methods per character.
- A map keeps a whole-number key as an 18-byte text (DESIGN_V30). Reading `m[k]`, `k in m` or
  `m.get(k, d)` wrote that text into a new heap string first; `k in m` and `m.get(k, d)` went
  through the general method table; `d[k].append(v)` searched the map for the key twice, and
  18-byte keys were compared through `memcmp`.

## What changed

- **Text tests in place.** A call of `__py_isdigit`, `__py_isalpha`, `__py_isalnum`,
  `__py_isspace`, `__py_isupper` or `__py_islower` with one argument compiles to `SdPush`
  (DESIGN_V112) with a test kind, then the call. When the argument is an ASCII text, the
  answer is put where the call puts it and the call is jumped over; any other value goes to
  the helper as before. The answers are the helper's for every ASCII text: `isdigit` holds
  only `0` to `9`, `isspace` only space, tab, newline and return, a letter is what has two
  cases. Machine code takes the same fast case.
- **Whole-number keys on the stack.** `map_keys::IntKey` writes the key into an 18-byte array;
  `m[k]` (`eval_index`), `k in m` and `m.get(k, d)` (`meth_call`) search with it and make no
  text. `walk_place` (the place `m[k].append(v)` and `m[k] += 1` change) searches once and
  changes the entry at the position found. `same_key` compares keys of 17 to 32 bytes with
  four overlapping 8-byte loads. A key's text is read back into a number by hand rather than
  by `u64::from_str_radix`.

## Numbers

Release build, cloud machine, median of 15 runs, ms (`bench/pyspeed`, times in
`dictmake.json`):

| program | before | after | Python 3.13 |
|---|---|---|---|
| `letters.py` | 217.0 | 48.5 | 82.2 |
| `int_keys.py` | 113.6 | 88.4 | 82.4 |

All 379 bench programs, fastest of 3 each: 6334 ms before, 6278 ms after; none moved by more
than 8%.

## Left as it is

- Non-ASCII texts keep the helper's answers, which differ from Python's for some characters
  (`"日本".isalpha()` and `"١٢٣".isdigit()` are `False`, `"\x0b".isspace()` is `False`). Built
  programs give the same answers; changing both is a separate step.
- A key's text still has to be made when a key is new, and a map still keeps the first key's
  value only as text: `{False: 1}` printed after `d[0] = 2` shows `0`, where Python shows
  `False`.

## Checked

- The 379 bench programs, before against after: no output changed.
- 800 random programs of maps with whole-number, negative, large, Bool, Float, text and tuple
  keys (`m[k]`, `k in m`, `m.get`, `defaultdict(list)`, `defaultdict(int)`, a missing key) and
  of the eight text tests on ASCII, non-ASCII and empty texts: the same output and error
  reports as before, also with machine code at every first pass.
- 3,276 programs, also with machine code at every first pass: no crash. 1,400 random Python
  programs: the same as before.
- The library tests and four new ones in `v114_tests.rs`, among them built programs against
  the interpreter.
