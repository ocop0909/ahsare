# Ahsare 0.4: Python's `re` in built programs

> **Türkçe özet:** `re` kullanan Python programları artık makine koduna çevriliyor. Yorumlayıcının desen eşleştiricisi C'ye aynen aktarıldı: aynı desen dili, aynı eşleşme nesneleri, aynı hata metinleri.
> - 200.000 satırlık kayıt ayıklama (`bench/pyspeed/logre.py`): yorumlayıcı 411 ms, derlenmiş program 144 ms, `ahsare run` 162 ms; Python 188 ms. Ahsare bu işte artık Python'dan hızlı.
> - 23.000 rastgele desen ve metin satırı, hatalı desenler ve hatalı yer değiştirmeler: derlenmiş program yorumlayıcıyla birebir aynı; bellek denetleyicisi temiz.
> - 247 alışkanlık ve günlük programdan 223'ü derleniyor (219'du).
> - **Sınır:** dosya sistemi (`os`, `pathlib`) kullanan programlar hâlâ yorumlayıcıda.

Not released yet: in `main` after 0.4.0-alpha.10.

## Why

Log parsing, field extraction and clean-up are the most common thing a model writes `re` for, and every such program stayed in the interpreter: `__py_rx_*` had no native form. DESIGN_V78 halved the interpreter's cost; this round lets `ahsare build` and `ahsare run` take these programs to machine code.

## What

- The native runtime has the interpreter's matcher (pyre.rs), written again in C: the same parser (literals, `.`, classes with `\d \w \s` and their capitals, `^ $ \A \Z \b \B`, groups, named groups, back references, `|`, greedy and lazy repeats, look-ahead and look-behind, `re.I re.M re.S re.X` and `(?imsx)`), the same compiled program (splits, jumps, saves, marks and checks for loops whose body can be empty, programs of their own for look-arounds), the same backtracking with the same step limit, and the same error texts, the pattern quoted as Rust's `{:?}` quotes it.
- Word characters beyond ASCII come from a table of `char::is_alphanumeric` made by the interpreter itself (case_map.rs), and case folding from the case tables the runtime already had, so both engines agree on every character.
- `search`, `match`, `fullmatch`, `findall`, `finditer`, `sub` (with a text or the texts a function gave), `subn`, `split`, `compile`, `escape` and a match's `group`, `groups`, `groupdict`, `start`, `end`, `span`, `m[1]` and `m["name"]` give the same values and the same maps (`__re_match__`, `string`, `spans`, `names`, as in DESIGN_V78).
- A search on a short text allocates nothing of its own: its characters, groups, registers and first backtracking stack live on the stack. The last 64 patterns are kept compiled.
- Every error a pattern or a replacement can give is found before anything is built, so a `try` that takes one holds no memory.

## Measured

`bench/pyspeed/logre.py` (200,000 `pat.match` calls with four `group` calls each, then one `findall` over 20,000 lines), median of 5, ms: Python 3.13 188; interpreter 411; built binary 144; `ahsare run` once the build is kept 162.

Habit and everyday programs that build: 223 of 247.

## Checked

- 21 files of random patterns over ten texts, ASCII and not, through every operation above: 23,000 lines, the built program the same as the interpreter.
- Bad patterns (28 kinds), bad replacements (`\9`, `\g<nope>`, `\g<1`, `\q`, `\g`, `\g<+1>`), missing groups, a method a match lacks, a pattern that backtracks without end: the same errors, taken by `try`.
- The same programs under AddressSanitizer and UndefinedBehaviorSanitizer with leak checks: clean.
- `v79_tests.rs`; the crate's tests, clippy, `scripts/native_equivalence.py`.
