# Ahsare 0.4, twenty-seventh round: texts and maps

> **Türkçe özet:** Sayı döngüleri Python'un 5 ile 80 katı hızına çıkmıştı, ama metin ve sözlük işleyen programlar aynı yerde kalmıştı: `strings` ve `wordcount` Python'un sürelerinin 0,7'sindeydi, uzun bir metni harf harf okuyup `s[i..j]` ile kesen bir program ise her kesişte metnin tamamını kopyaladığı için dakikalar sürüyordu.
> - **Metin.** 30 bayta kadar bir metin artık değerin kendi içinde duruyor: yapmak, kopyalamak, atmak bellek ayırmıyor (modern çalışma ortamlarının küçük metin düzeni). Daha uzun metin karakter sayısını bir kez sayıp hatırlıyor; bütün karakterleri ASCII olan uzun metinde `len(s)`, `s[i]`, `s[i..j]` her konumda aynı süre. Metin birleştirme (`"{i},{j}"`) metni yerinde büyütüyor.
> - **Sözlük.** Sözlük artık eklenme sırasındaki bir girdi dizisi, üstünde bir karma dizin ve yalnızca gezilirken bir kez kurulan anahtar sırası. Program sözlüğü yine anahtar sırasıyla geziyor; anahtar aramak ağaçta 10 karşılaştırma yerine bir karma ve bir karşılaştırma.
> - **Komutlar.** `gruplar[anahtar].push(v)` tek komut oldu; `s.split(",")`, `m.contains(k)`, `s.trim`, ASCII metinde `upper`/`lower` ve kısa metinde `replace` genel yöntem tablosuna girmeden çalışıyor. İki ve daha çok argümanlı yöntem çağrısı (`metin.slice(a, b)`, yani `metin[a..b]`) metni artık kopyalamıyor.
> - **Ölçülen** (15 çalıştırmanın ortancası, ms, eski / yeni / Python): uzun metni harf harf kesme 121.032 / 171 / 169; wordcount 95 / 48 / 129; strings 87 / 75 / 127; sözlükte listeler 175 / 72 / 102; kelime sıklığı 122 / 77 / 93; 200.000 anahtarlı sözlük 606 / 381 / 585; diğer dokuz döngü programı değişmedi.
> - **Sınır.** Satır temizleyip bölen `joinsplit` ve `tokens` Python'la aynı sürede; metin işleri henüz kendi makine kodumuza çevrilmiyor. Bellek bitince yazılan hata satırındaki bayt sayısı değişebilir.

Not released yet: in `main` after 0.4.0-alpha.9.

## Why

After the machine-code rounds (DESIGN_V18, V19) number loops ran 5 to 80 times faster than Python, but the two loop programs that work texts and maps had not moved: `strings` at 0.65 of Python's time and `wordcount` at 0.73. Measured with callgrind, a `wordcount` pass spent a third of its instructions comparing keys (a `BTreeMap` search is about ten text comparisons for 997 keys) and much of the rest on `malloc` and `free` for texts of four bytes. `strings` spent a quarter on the heap and a quarter on `s.split(",")`, which went through the general method table and the general text searcher.

A program written the way models write parsers was worse. `text[i]` asked the whole text whether it was ASCII on every call, `text[a..b]` collected every character of the text into a vector on every call, and the method call behind `text[a..b]` copied the text because it has two arguments. A loop that reads a 800,000-character text character by character and cuts it into 150,000 words took two minutes (Python: 0.17 s).

## What changed

### Texts kept inside the value (`text.rs`)

`Value::Str` holds a `Text` instead of a `String` (a public Rust change: `Text` derefs to `str`, converts from and into `String`, and compares with `str` and `String`). A `Text` is 32 bytes, so `Value` stays 40:

- up to 30 bytes, the text lives in the value itself (`Inline`): no heap memory to make, copy or drop it;
- a longer text is a heap `String` plus the number of its characters, counted the first time something asks and forgotten on every change made through `&mut`.

With the count kept, `len(s)` of a long text is answered at once, and on a text whose characters are all ASCII `s[i]` and `s[i..j]` go straight to the byte (`char_len`, `char_at`, `char_slice`). A text with other characters is still walked from the start, but only to the position asked for, never collected into a vector.

One lesson cost a day of measurements in an earlier round and showed up again here: fewer instructions did not give less time at first. Building `"{i},{i * 2},{i % 7}"` took the text out of its slot, wrote the digits into its inline bytes and moved the 40-byte value back; the processor then waits for the byte writes before it can read the value as a whole. `StrNew` and `StrAdd` now make the text where it stays and write into it there (`str_add_in_place`). That took the string-building loop from 70 ms back below the old build's 54 ms (to 46 ms), and `strings` from 94 to 75 ms.

### Maps with a hash index (`dict.rs`)

`Value::Map` holds an `Arc<Dict>` instead of an `Arc<BTreeMap<String, Value>>` (public Rust change; `Dict` has the `BTreeMap` methods the crates used: `get`, `get_mut`, `insert`, `remove`, `contains_key`, `iter`, `keys`, `values`, `values_mut`, `len`, and builds from a `BTreeMap`, a vector of pairs or any iterator of pairs). Inside:

- the entries in the order they were added (`Vec<(Text, Value)>`) with the hash of each key beside it;
- an open-addressing index over them (linear probing, at most half full, backward-shift deletion), left out for maps of eight entries or fewer, where a scan is faster;
- the order of the entries by key, made the first time the map is walked after its set of keys changed, kept until the next change. While keys arrive in increasing order, the entry array itself is in key order and no order is ever made.

A program cannot tell: maps are still walked, printed, encoded and compared in key order. The difference is the cost. A lookup is one hash of the key (8 bytes at a time, folded multiplications) and in nearly every case one comparison; keys are inline texts, so making one costs no heap memory.

### Instructions and method calls

- `name[key].push(v)` is one instruction (`Op::PushAt`): the value, then the key, as the tree walker works them out, then a list kept in the map under that key is added to where it is. Anything else (a list of lists, a missing key, a value that is no list) goes the general way with the two values already worked out, so the errors are the old ones.
- `s.split(sep)`, `m.contains(k)`, `s.trim`, `upper`/`lower` of an ASCII text and `replace` on a text of at most 256 bytes are answered before the general method table. Splitting at one ASCII byte, and splitting or replacing in a short text, scan the bytes instead of building the general searcher.
- A method call with two to four stored arguments reads its target where it is, as calls with none or one already did (`text[a..b]` is `text.slice(a, b)`).
- `int("123")` reads plain digits without the general parser; a whole number is written two digits at a time.

## Measurements

One 4-core x86-64 cloud machine, Python 3.13.18, release builds, interpreter (`AHSARE_NATIVE=0`), median of 15 runs taken in turn (old, new, Python), ms. Old is `main` before this round.

| Program | Old | New | Python | Speed-up | New / Python |
| :--- | ---: | ---: | ---: | ---: | ---: |
| `tokens` (800,000 characters read one by one, 150,000 words cut with slices) | 121,032 | 171 | 169 | 709x | 1.01 |
| `wordcount` (500,000 keys built and counted) | 95 | 48 | 129 | 1.98x | 0.37 |
| `strings` (200,000 lines built, split, read) | 87 | 75 | 127 | 1.16x | 0.59 |
| `groups` (300,000 numbers into a map of lists) | 175 | 72 | 102 | 2.42x | 0.71 |
| `wordfreq` (word counts of a 220,000-word text, top ten) | 122 | 77 | 93 | 1.58x | 0.83 |
| `mapbuild` (200,000 keys added, read, changed, walked, half taken out) | 606 | 381 | 585 | 1.59x | 0.65 |
| `joinsplit` (100,000 lines joined, split, trimmed, replaced, compared) | 144 | 110 | 106 | 1.31x | 1.04 |
| `concat` (a text grown 400,000 times with `+=`) | 41 | 35 | 4,003 | 1.19x | 0.01 |

`tokens` was run once on the old build. `concat`'s Python twin grows a module-level string, which CPython copies on every `+=`; inside a function it is far faster, so that row says little about Python. The programs and their Python twins are in `bench/textmap/`; the times are in `bench/textmap/textmap.json`.

Instructions (callgrind) of the eleven loop programs, old to new: `strings` 0.736, `wordcount` 0.553, the other nine 0.986 to 1.000.

## What was checked

- Old (`main`) against new, interpreter, plain error reports: the repository's programs, 3,708 edge programs, 14,928 limit programs and 2,000 random programs: no difference but the byte count in three "memory allocation of N bytes failed" lines (texts now grow their heap room differently).
- A new generator of random text and map programs (texts across the 30-byte line, characters of two to four bytes, slices and indexes in and out of range, keys added in and out of order, taken out, walked, printed, copied before a change, encoded and decoded, `m[k].push`, errors caught and printed): 5,000 programs, each run on the old build and three ways on the new one (as it is, machine code from the first pass, no machine code), 0 different.
- The 174 habit programs give the same results as before; `scripts/native_equivalence.py` matches as before; the browser build passes its 153 checks; lang tests, including `v27_tests.rs` and the unit tests of `text.rs` and `dict.rs`.

## What it does not do

- Text work is not machine code yet: a loop that touches a text hands each such instruction back to the interpreter.
- A long text with characters outside ASCII is still walked to the position asked for (an index of character positions every few hundred characters would fix it).
- Lists made by `split` still cost two heap blocks each (the item vector and the shared list).
- `ahsare build` and its C runtime are not touched.
