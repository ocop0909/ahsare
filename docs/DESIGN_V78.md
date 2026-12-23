# Ahsare 0.4: Python's `re` at half the cost in the interpreter

> **Türkçe özet:** `re` kullanan Python programları yorumlayıcıda neredeyse iki kat hızlandı: 200.000 satırlık kayıt ayıklama (`bench/pyspeed/logre.py`) 795 ms'den 411 ms'ye indi (Python 196 ms). Davranış aynı: 23.000 rastgele desen, metin ve işlem satırı eski sürümle birebir.
> - Her aramada metin iki kez kopyalanıyor, her eşleşme metni yeniden kuruyor, her `m.group()` satırın tamamını yeniden karakterlere ayırıyordu; bunlar kalktı.
> - Karakter sınıfları (`\d`, `\w`, `[a-z]`) ASCII için bir tablodan okunuyor.
> - **Sınır:** `re` kullanan programlar hâlâ makine koduna çevrilmiyor; sıradaki iş o.

Not released yet: in `main` after 0.4.0-alpha.10.

## Why

A log parser written the Python way (`pat.match(line)`, then `m.group(4)`, `m.group(5)`) ran four times slower than Python. A profile of 20,000 lines showed half the work was copying, not matching: each search turned the text into a `String` and then a `Vec<char>`; each match rebuilt the text it was found in, a list of two-element lists for its groups and a map of group names; each `m.group(n)` rebuilt the list of every group and split the whole line into characters again to cut one group out. A compiled pattern was found again by copying its source twice to build a cache key.

## What

- A search borrows the text and fills a character buffer kept between searches.
- A match keeps the text value it was found in (one reference count), its group places as one flat list of whole numbers, and the group-name map its pattern made once.
- `m.group(n)`, `start`, `end`, `span` read just the places they need and cut the group from the text by character position (`Text::char_slice`, which walks nothing for ASCII text).
- The last eight patterns are found again by comparing their text, without building a key.
- A character class holds two 128-bit tables, for ASCII with and without `re.I`, filled from the class's own rule when the pattern is compiled, so both answers are the same by construction.

## Measured

`bench/pyspeed/logre.py` (200,000 `pat.match` calls with four `group` calls each, then one `findall` over 20,000 lines), median of 3, ms: Python 3.13 196; interpreter before 795, after 411. Instructions on a tenth of it: 1,058 million before, 582 million after the copies went, less after the lazy group places.

## Checked

- 20 files of random patterns (literals, `.`, classes, `\b`, `^`, `$`, groups, named groups, alternation, look-ahead and look-behind, greedy and lazy repeats, flags `re.I`, `re.M`, `re.S`) over ten texts, ASCII and not, each with `search` and its groups and span, `findall`, `sub` with `\g<0>`, `split`, `finditer` spans, `fullmatch` and `match`: 23,000 lines, the same as the interpreter before this change.
- Named groups, `groupdict`, `m["name"]`, `m[1]`, `groups(default)`, `sub` with `\g<name>` and with a function: the same as before and as Python.
- Unit tests in pyre.rs: each class answers the same from its table and from its items for every ASCII character; a match cuts its groups from a text that is not ASCII.
