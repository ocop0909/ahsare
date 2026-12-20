# Ahsare 0.4, fifty-second round: one ASCII character, one text, in built programs

> **Türkçe özet:** `ahsare build` ile derlenmiş programda `for ch in metin` her harf için bellekte yeni bir metin açıyordu; `metin[i]` de öyle. 640.000 harflik bir metnin harflerini saymak 66 ms sürüyordu, yani yorumlayıcıdan (56 ms) ve Python'dan (62 ms) yavaştı. Artık tek baytlık (ASCII) her harf, programın başından sonuna tek bir paylaşılan metin: aynı program 26 ms.

Not released yet: in `main` after 0.4.0-alpha.9.

## What changed

`ahs_iter` (what a `for` loop walks) made a new text for every character of a text, and `ahs_index` did the same for `t[i]`. Each was an allocation and, at the end of its life, a free; in a loop that counts characters into a map those two took more time than the counting.

Now both go through `ahs_str_char`. A character of one byte (ASCII) gives the same text every time: the first use makes it as a literal (immortal, in the literal pool), and every later use shares it. Longer characters (é, ğ, emoji) are made as before.

Sharing is safe because no built program changes a text in place unless it is the text's only owner (round forty-five, `docs/DESIGN_V45.md`); an immortal text has no single owner, so `ch += "!"` makes a new text as it always did. The lazily kept character count of a text is the same value whoever computes it.

## Numbers

Release build, cloud machine, median of three:

| program | before | after | `ahsare run` | Python 3.13 |
|---|---|---|---|---|
| count the characters of a 640,000-character text into a map | 66 ms | 26 ms | 56 ms | 62 ms |

## Checked

- 150 random programs that walk texts of 0 to 700 characters (ASCII, é, ğ, newlines, tabs) with `for ch in t`, count characters into a map, append characters to texts (`acc += ch`, then `+= "!"` on the character itself), index them with `t[i]` and `t[-1]`, build lists of characters and change an item, and join them: built and interpreted output the same.
- 160 random programs of the earlier text rounds (indexing and slicing long texts, appending in place): the same output apart from the known difference that built programs print only the `error:` line of an uncaught error.
- 25 of the new programs built with ASan, UBSan and leak detection: clean.
- The `aot` lang tests and `scripts/native_equivalence.py`.
