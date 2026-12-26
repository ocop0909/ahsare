# DESIGN V178: `strip`, `lstrip` and `rstrip` answered in Rust and in built programs

`raw.strip(".,")` is in nearly every script that takes text apart. In a program read by
Python's rules it was a call of the prelude's `__py_strip`, written in Ahsare: a loop over the
characters from each end, each character read by index, asked for in the text of characters
to drop, and the text cut with a slice. `lstrip()` and `rstrip()` with no argument went the
same way, and dropped only space, tab, newline and carriage return, where Python drops all
of its whitespace (`\x0b`, `\x0c`, `\x1c` to `\x1f`, `\xa0`, `\u3000` and the others).
`strip()` with no argument was Ahsare's `trim`, which keeps `\x1c` to `\x1f`.

`bench/pyspeed/word_strip.py` (new: a text of 40,000 records split into words, punctuation
cut off with `strip`, counts kept by key) took 110 ms in `ahsare run`, Python 50 ms.

## What changed

- `__py_strip`, `__py_lstrip` and `__py_rstrip` are functions of `pyrt.rs`: the text is cut
  where it is, from the characters of the argument (an ASCII set is asked byte by byte), or
  from Python's whitespace (`python_space`: Unicode's white space and `\x1c` to `\x1f`) when
  the argument is `None`. A text with nothing to cut is handed back as it is.
- `bytes` and `bytearray` are cut the same way, by their bytes, or by Python's ASCII
  whitespace.
- Errors are Python's: `'int' object has no attribute 'strip'`, `strip arg must be None or
  str`, `a bytes-like object is required, not 'str'`.
- `s.strip()` and `map(str.strip, xs)` call the same function, so all three agree on
  whitespace.
- Built programs have the three in C (`aot_fast.c`, with the code points read from UTF-8),
  so a program that strips texts still builds, and runs faster.

The Ahsare functions are gone from the prelude.

## Measured

`word_strip.py`, fastest of several runs on this host: `ahsare run` 110 ms before, 49 ms
after; Python 50 ms. Instructions (callgrind, `AHSARE_JIT_BG=0`): 1,503M before, 663M after.
Built: 32.5 ms before, 25.4 ms after. The bench survey (415 programs incl.
`bench/parallel`) prints the same output before and after.

## Checked

- 300 random programs of `strip`, `lstrip`, `rstrip` on texts of ASCII, accented letters,
  CJK, an emoji, every kind of whitespace and separators, with no argument, `None`, `""` and
  sets of characters, and the two errors: interpreter and `AHSARE_JIT_AT=1` (600 runs), and
  built (300): all print what Python prints.
- 400 random general programs: same output as before, machine code as the interpreter.
- `cargo test -p ahsare-lang`, with the `bytes` test of DESIGN_V90.
