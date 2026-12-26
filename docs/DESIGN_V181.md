# DESIGN V181: title, swapcase, capitalize, istitle, zfill, center, ljust, rjust in Rust

These eight text methods were prelude functions written in Ahsare. `title` and `swapcase`
walked the text a character at a time in the interpreter, calling `upper()` and `lower()` on
each character as a text of its own: `"hello world 7".title()` 100,000 times took 479 ms,
Python 34 ms (14 times slower); `swapcase` 219 ms, Python 30. `center` and `zfill` were 1.5
times slower than Python, `capitalize` 1.3 times.

They were also wrong in places:

- `title` and `capitalize` gave a word's first letter its upper case, where Python gives its
  title case: `"ǆungla".title()` is `ǅungla`, `"ßig".capitalize()` is `Ssig`, `"ﬁnal"` is
  `Final`.
- A letter counted as cased if its upper and lower case differ, so `ʰ`, `ª`, `ĸ` and the
  combining `ͅ` (cased letters with no other case) did not make the next letter lower.
- `"Σ".swapcase()` gave `Σ`; `istitle` was `s == s.title()`, which is not Python's rule
  (`"Y Ǆ".istitle()` is true in Python).
- `center(4, "ab")` repeated `"ab"`; Python raises `TypeError: The fill character must be
  exactly one character long`. A width that is not a whole number, a fill that is not a
  text, and a value that is not a text gave Ahsare's own errors.
- On bytes and `bytearray` none of them worked but `capitalize`.

## What changed

`pyrt.rs` answers `__py_title`, `__py_swapcase`, `__py_capitalize`, `__py_istitle`,
`__py_zfill`, `__py_center`, `__py_ljust` and `__py_rjust`; the prelude functions are gone.
Built programs answer them in `aot_fast.c`, with the same tables.

- A text of ASCII bytes alone is changed byte by byte, as bytes are.
- Title case comes from a table of the 135 characters whose title case is not their upper
  case (`case_map::TITLE`, from Unicode's titlecase mappings); every other character takes
  its upper case.
- Cased, upper and lower are the standard library's (`char::is_lowercase`,
  `char::is_uppercase`, and the cased table the final-sigma rule uses); built programs get
  them as tables (`ahs_cased_all_tab`, `ahs_isupper_tab`, `ahs_islower_tab`).
- `swapcase` lowers a character that has only a lower mapping and raises one that has only an
  upper mapping; a title-case letter (`ǅ`) stays. `Σ` lowers by the final-sigma rule.
- `center(n)` with the fill left out passes `None` to the function, which fills with a space
  (or the byte `b' '`): an explicit `None` as the fill fills with a space too, where Python
  raises `TypeError`.

## Measured

Fastest of several runs on this host, `ahsare run`, ms (Python):

| Program | Before | After | Python |
| :--- | ---: | ---: | ---: |
| `title`, 100,000 texts | 479 | 20 | 34 |
| `swapcase` | 219 | 17 | 30 |
| `capitalize` | 40 | 17 | 30 |
| `center` | 37 | 15 | 24 |
| `zfill` | 32 | 14 | 23 |
| `ljust`, `rjust` | 24 | 15 | 24 |
| `bench/pyspeed/name_report.py` (new) | 391 | 90 | 65 |

`name_report.py` runs 4,621M instructions before, 1,175M after (callgrind,
`AHSARE_JIT_BG=0`).

## Checked

- 300 random scripts calling the eight methods on texts of ASCII, Greek (`Σ` at word ends),
  `ß`, `ǅ`, ligatures, `İ`, `ı`, combining marks, Roman numerals, circled letters, math
  letters, Cherokee and Georgian letters, on bytes, `bytearray`, numbers, `None` and lists,
  with widths that are negative, `True`, floats, and fills of zero, one and two characters,
  in the interpreter and with `AHSARE_JIT_AT=1`: every line Python prints. The build before
  differed from Python on 1,242 of those calls.
- The same 300 scripts without bytes, built with `ahsare build`: every line Python prints.
- 400 random general programs: the same output as before.
- The bench survey (incl. `bench/parallel`): the same output as before.
- `cargo test -p ahsare-lang`.
