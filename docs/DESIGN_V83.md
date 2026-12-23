# Ahsare 0.4: the interpreter's regular expressions with fewer steps of their own

> **Türkçe özet:** Yorumlayıcıda Python'dan yavaş kalan son programın farkı büyük ölçüde kapandı.
> - 200.000 satırlık kayıt ayıklama (`bench/pyspeed/logre.py`): yorumlayıcı 411 ms → 258 ms; Python 194 ms.
> - `\d+`, `\w*`, `.*` gibi tek karakterlik açgözlü döngüler tek adımda okunuyor; adım sayısı ve geri dönüş noktaları eskisiyle birebir aynı kalıyor, bu yüzden "çok uzun geri dönüyor" sınırı da aynı yerde.
> - `m.group(2)` liste kurmadan, eşleşme haritasında arama yapmadan okunuyor; eşleşme haritası tek seferde kuruluyor; geri dönüş yığını her aramada sıfırdan büyümüyor; `{x:02d}` biçimi bellek ayırmadan okunuyor.
> - Python'un `{x:,.2f}` biçimi de ondalığı biçim makinesine uğramadan yazıyor: biçimli rapor 297 ms → 278 ms (Python 274).
> - 23.000 rastgele desen satırı, hata yolları, 9.000 Ahsare biçim satırı ve 22.000 Python biçim satırı eskisiyle aynı.

First released in 0.4.0-alpha.10.

## Why

After DESIGN_V82 one program of the habit, everyday, pyspeed and loop sets was still slower on the interpreter than on Python: the log parser of DESIGN_V78, 411 ms against 194. A first run is the interpreter's, and parsing logs is a first-run job.

## What

- pyre.rs: a greedy loop over one character (`x*`, `\d+`, `[a-z]+`, `.*`, compiled as `Split(body, out); body; Jmp(split)`) reads every character it takes in one go and leaves one frame for all the branches it would have left. It adds the steps the loop would have counted (three for each character and one for the character that stops it), so the step limit stops the same patterns at the same texts as before, and the branches come back in the same order: the longest first.
- `m.group(g)` with one argument calls `__py_rx_g(m, g)` in place of `__py_rx_m(m, "group", [g])`: no list, no method name; built programs call the runtime's `ahs_f___py_rx_g`. `group` with no or several arguments and the other methods keep `__py_rx_m`, which now reads the method's name in place.
- A match's map is made in one step (`Dict::from_unique`, its four keys in the order they always had), its spans as a list of plain numbers; reading it checks the keys in their places before it searches.
- The backtracking stack of the last search is kept for the next one; texts of ASCII become characters without decoding.
- Ahsare's own format (`{x:02d}`, `stdlib::parse_format`) reads a spec of ASCII in place.
- The interpreter looks up a library built-in's arity once per call, not three times.
- Python's `{x:,.2f}` and `{x:.1%}` (pyfmt.rs `fixed`) write the exact decimal without the formatting machinery when the digits fit in 52 bits: `x * 10^p` as the exact sum of two Floats, rounded to even by the sign of one more addition, the steps the runtime's `py_fmt_fixed` runs (DESIGN_V76). The format report of DESIGN_V82 goes from 297 ms to 278 (Python 274).

## Measured

`bench/pyspeed/logre.py`, median of 5, ms: Python 3.13 194; interpreter 411 before, 258 after. Of that, building the 200,000 lines takes 90 ms against Python's 67, and the matching 158 against 114.

## Checked

- The 21 random pattern files of DESIGN_V78 (23,000 lines), the named-group program and every error case: the new interpreter the same as the old one, the built program the same as the interpreter.
- 9,000 lines of Ahsare formats with random fills, aligns, zeros, widths, places and kinds, written and refused: the same as the old interpreter.
- The 18,000 random Python format specs of DESIGN_V76 and 4,000 Floats near decimal halfway points with 0 to 17 places: the same as the old interpreter and as Python.
- `v83_tests.rs`; the crate's tests, clippy, `scripts/native_equivalence.py`.

## A later step: a whole number in a width

`f"{n:02d}"` and `fmt(n, "5")` of a whole number go to `stdlib::whole_in_width` before the long list of built-in names in `try_eval_builtin`: the digits on the stack, the zeros or spaces in front, and the text kept inside the value when it is short. Any other value or spec takes the way it took before.

- 200,000 lines of `f"{i:02d}{i:02d}"`, median of 5, ms: Python 55; interpreter 71 before, 50 after.
- The log lines of `bench/pyspeed/logre.py` with their `{i % 28 + 1:02d}`: building 200,000 of them 94 ms → 81 (Python 71); the whole program 258 ms → 249 (Python 198).
- 3,000 random `fmt(n, spec)` calls of Ahsare (widths 0 to 130, with and without `0` and `d`) the same as before, 3,000 random Python `f"{n:Wd}"` the same as Python; `v83_tests.rs` compares the new step with `format_value` for every width and number it tries.

## A third step: Python's helpers called without the search by name

A call of one of `pyrt.rs`'s helpers that needs no file access is marked when the instruction list is made (`QUICK_PY` in vm.rs): it calls the helper at once, past `vm_builtin`'s checks, `try_eval_builtin`'s long list of names and the look-up of its arity. `m.group(k)` goes straight to `pyre::match_group` (`QUICK_RXGROUP`), and anything it cannot answer takes the old way, which gives the old error. A search keeps its group places and registers for the next one, as it kept its stack.

- Median of 5, ms, before → after (Python 3.13): `logre.py` 249 → 226 (197), `format_report.py` 278 → 257 (274), `montecarlo.py` 124 → 119, `percent.py` 122 → 115; across 107 bench and habit programs 1,632 → 1,578 in all, none slower by more than run-to-run noise.
- The crate's tests; a test of `m.group` by number, by name and out of range.

## A fourth step: patterns that never go back, and matches made again in place

- A pattern made only of characters, classes, greedy loops over one of them (`\d+`, `\w*`, `x{2,3}`), groups and assertions, in which every loop is followed by what its own character cannot be (`(\d+)-(\d+) (\w+) user=(\w+)`), has one way to match at a place: the first the backtracker would find. Such a pattern is kept as a list of steps (`linear`, `Step` in pyre.rs) and matched in one pass, with no stack of choices and no step count; characters one after the other are one step. Any other pattern, and any pattern with case ignored, takes the old way.
- A match is a map. The last two made are kept, and one that no name holds any more is filled with the next match in place (`reuse_match`): a loop over lines makes no new map, list and keys for each. A match that a name still holds, or one a program changed, is never touched.
- `m.group(k)` reads the group's places from the list where they are.
- Median of 7, ms, before → after (Python 3.13): `logre.py` 231 → 202 (201); the other regex programs of bench/ unchanged (`13_logparse.py` 3.3, `14_edit.py` 2.7, `34_replace.py` 5.8, `re_findall.py` 2.3, `re_tokens.py` 2.3; Python 16 to 22). Instructions of the match loop alone (100,000 matches): 937 → 725 million.
- Checked: 40,000 random patterns and texts (`match`, `search`, `fullmatch`, `findall`, `sub`, `finditer`, groups and spans, with `re.M`, `re.S` and inline `(?i)` `(?s)` `(?m)` `(?x)`) print the same before and after; the crate's tests, with a test of patterns that go back and ones that do not, and one of matches held and let go.

