# Ahsare 0.4, fifty-third round: case mapping of ASCII texts, and quoted texts written as the interpreter writes them

> **Türkçe özet:** `ahsare build` ile derlenmiş programda `upper()` ve `lower()` her harfi büyük Unicode tablolarında arıyordu: 100.000 satırı büyük harfe çevirmek 38 ms sürüyordu, yorumlayıcıdan (22 ms) yavaştı. Artık yalnız ASCII olan metin bayt bayt çevriliyor: 15 ms (Python 42 ms). Aynı turda eski bir fark da kapandı: bir listedeki metin birleşik aksan ya da görünmez karakter taşıyorsa (`"i̇"`, sıfır genişlikli boşluk), derlenmiş program onu ham yazıyor, yorumlayıcı `\u{307}` diye yazıyordu. `ahsare run` bazen derlenmiş programın çıktısını gösterdiği için aynı program iki farklı çıktı verebiliyordu. Artık ikisi aynı.

Not released yet: in `main` after 0.4.0-alpha.9.

## Case mapping

`ahs_case_map` decoded every character and looked it up in the full Unicode case tables. Now a text of ASCII bytes alone is copied and its A-Z or a-z bytes changed in place (the tables map nothing else among ASCII bytes, and nothing outside ASCII to it), and in a mixed text every ASCII byte takes the same short way while the other characters keep the table lookup and the final-sigma rule, which still reads its neighbours in the original text.

## Quoted texts

A text inside a list or a map is printed quoted, as Rust's `{:?}` writes it. The C runtime escaped control characters only; `{:?}` also writes as `\u{..}` every character that is not printable or extends a grapheme: combining marks, zero-width and other invisible characters, unassigned code points, private use. The table of those characters now comes from the standard library the `ahsare` binary itself was built with (`char::escape_debug`, scanned once per process, 906 ranges with today's toolchain), so the built program escapes exactly what the interpreter in the same binary does, whatever Unicode version that toolchain has.

## Numbers

Release build, cloud machine, median of three:

| program | before | after | `ahsare run` | Python 3.13 |
|---|---|---|---|---|
| `upper()` of 100,000 lines of 20 ASCII characters | 38 ms | 15 ms | 22 ms | 42 ms |

## Checked

- `upper()` and `lower()` of every printable ASCII character and of 300 random texts mixing ASCII with Σ, σ, ς, ß, ﬁ, İ, ı, Ä, é, ǅ, Ⅻ, ŉ and emoji: built and interpreted output the same.
- 200 texts made of combining marks, zero-width joiners, the byte order mark, line and paragraph separators, private-use, unassigned and the last code points, printed in a list and as map keys: the same output (before this change they differed).
- The 150 random character programs of round fifty-two: the same output.
- Both test programs built with ASan and UBSan: clean.
- A new program in `aot_dyn_fast_tests.rs` covers both changes; the `aot` and `case_map` lang tests and `scripts/native_equivalence.py`.
