# Ahsare 0.4: the interpreter's formats and random numbers past Python's speed

> **Türkçe özet:** Yapay zekâ bir programı çoğu zaman bir kez çalıştırır, o da yorumlayıcıda olur. Yorumlayıcının Python'dan yavaş kaldığı üç programın en yavaşı biçimli rapordu.
> - `bench/pyspeed/format_report.py` (300.000 satır, satır başına dört biçim): yorumlayıcı 577 ms → 292 ms; Python 268 ms. Talimat sayısı yarıdan az.
> - Biçim çağrısı artık iki değerlik bir liste kurmuyor; biçim dizgesi bellek ayırmadan okunuyor; dolgu ve basamak grupları tek seferde yazılıyor.
> - Monte Carlo denemesi (`bench/pyspeed/montecarlo.py`): yorumlayıcı 188 ms → 126 ms; Python 162 ms. `random.random()` ve `randint` da artık liste kurmadan çağrılıyor.
> - Çıktılar, çekilen sayılar ve hata metinleri değişmedi: 23.900 biçim satırı ve 25.000 rastgele sayı satırı eskisiyle birebir aynı.

First released in 0.4.0-alpha.10.

## Why

A model usually writes a program and runs it once, and a first run is the interpreter's: `ahsare run` builds the program beside it, but only a later run uses that build. So the interpreter's speed against Python is what a model meets most. Timing every habit, everyday, pyspeed and loop program on the interpreter against Python found three slower than Python: the format report (2.1 times Python's time), the log parser of DESIGN_V78 (2.1) and the Monte Carlo run of DESIGN_V81 (1.2).

## What

- `f"{x:,.2f}"`, `format(x, spec)`, `"{:,}".format(x)`, `hex`, `oct` and `bin` of a `.py` file call a built-in of two arguments, `__py_fmt(value, spec)`, in place of `__py_lib("fmt", [value, spec])`: no list is made and taken apart for each value, and no operation name is matched. Built programs call the runtime's `ahs_py_fmt` for it, as before.
- `Spec::read` (pyfmt.rs) reads the spec as bytes without allocating; before, it made a vector of its characters and a text for each number.
- Padding writes the sign, the body and the fill into one text of the right size; grouping writes the separators while it copies the digits, with zeros in front only where a zero fill asks for them.
- `__py_fmt` is pure, so a loop whose work formats values can be spread over the cores (DESIGN_V38); `__py_lib` counts as a call outside the program.
- The library's `random.random`, `uniform`, `randint`, `randrange`, `choice` and `choices` (pylib.py) call two built-ins, `__py_random()` and `__py_below(n)`, in place of `__py_lib("rnd_random", [])` and `__py_lib("rnd_below", [n])`. Both change the generator, so they count as effects: a loop or comprehension that draws is never spread over the cores, and a program that draws is never run twice to race its proof. Built programs turn them into the plain-number calls of DESIGN_V81.

## Measured

Median of 5, ms, Python 3.13 / interpreter before / after:

- `bench/pyspeed/format_report.py`: 268 / 577 / 292 (instructions for 30,000 lines: 833 million before, 407 million after).
- `bench/pyspeed/montecarlo.py`: 162 / 188 / 126.

Of the habit, everyday, pyspeed and loop programs, one is still slower on the interpreter than on Python: the log parser of DESIGN_V78 (411 ms against 196).

## Checked

- The 66 random format programs of DESIGN_V76 (15,000 specs over every kind of value, and 2,400 `%` formats): 23,890 lines, the new interpreter the same as the old one; the built program the same as the interpreter.
- The 140 random programs of seeded draws of DESIGN_V81: 25,000 lines, the new interpreter the same as the old one (one line differs: a program's first draws before it sets a seed).
- Comprehensions and loops that call a function that draws, with work spread forced on (`AHSARE_PAR_EAGER=1`): the draws in the program's order, as Python makes them.
- `v82_tests.rs`; the crate's tests, clippy, `scripts/native_equivalence.py`, the browser build.

## A later step: the text of a format made in one string

Not released yet: in `main` after 0.4.0-alpha.11.

- A whole number's digits (decimal, `x`, `X`, `o`, `b`) are worked out in a buffer of their own, and its sign, its `#` prefix, its digits with their separators and the fill are written into one string made at its final size. A Float's grouped digits, its point, its places and `%` are written the same way. Before, the digits, the sign, the grouped digits and the padded text were each a string of their own.
- The last eight format specs are kept with what they read as, so a loop does not read the same spec again.
- `bench/pyspeed/format_report.py`, 300,000 lines of four formats: 262 → 209 ms (Python 273); instructions 355 → 281 million on a tenth of it.
- Checked: 56,000 random formats (every fill, alignment, sign, `#`, `0`, width, separator, places and kind, on Ints, Floats, Bools and numbers past 64 bits, by `format()` and in f-strings) print what they printed before; the crate's tests, with one more of grouped, prefixed and padded formats.

