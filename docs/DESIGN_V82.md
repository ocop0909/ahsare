# Ahsare 0.4: Python's format language at half the cost in the interpreter

> **Türkçe özet:** Yapay zekâ bir programı çoğu zaman bir kez çalıştırır, o da yorumlayıcıda olur. Yorumlayıcının Python'dan yavaş kaldığı üç programın en yavaşı biçimli rapordu.
> - `bench/pyspeed/format_report.py` (300.000 satır, satır başına dört biçim): yorumlayıcı 577 ms → 292 ms; Python 268 ms. Talimat sayısı yarıdan az.
> - Biçim çağrısı artık iki değerlik bir liste kurmuyor; biçim dizgesi bellek ayırmadan okunuyor; dolgu ve basamak grupları tek seferde yazılıyor.
> - Çıktılar ve hata metinleri değişmedi: 23.900 eski satırla birebir aynı.

Not released yet: in `main` after 0.4.0-alpha.10.

## Why

A model usually writes a program and runs it once, and a first run is the interpreter's: `ahsare run` builds the program beside it, but only a later run uses that build. So the interpreter's speed against Python is what a model meets most. Timing every habit, everyday, pyspeed and loop program on the interpreter against Python found three slower than Python: the format report (2.1 times Python's time), the log parser of DESIGN_V78 (2.1) and the Monte Carlo run of DESIGN_V81 (1.2).

## What

- `f"{x:,.2f}"`, `format(x, spec)`, `"{:,}".format(x)`, `hex`, `oct` and `bin` of a `.py` file call a built-in of two arguments, `__py_fmt(value, spec)`, in place of `__py_lib("fmt", [value, spec])`: no list is made and taken apart for each value, and no operation name is matched. Built programs call the runtime's `ahs_py_fmt` for it, as before.
- `Spec::read` (pyfmt.rs) reads the spec as bytes without allocating; before, it made a vector of its characters and a text for each number.
- Padding writes the sign, the body and the fill into one text of the right size; grouping writes the separators while it copies the digits, with zeros in front only where a zero fill asks for them.
- `__py_fmt` is pure, so a loop whose work formats values can be spread over the cores (DESIGN_V38); `__py_lib` counts as a call outside the program.

## Measured

`bench/pyspeed/format_report.py`, median of 5, ms: Python 3.13 268; interpreter 577 before, 292 after. Instructions for 30,000 lines (callgrind): 833 million before, 407 million after.

## Checked

- The 66 random format programs of DESIGN_V76 (15,000 specs over every kind of value, and 2,400 `%` formats): 23,890 lines, the new interpreter the same as the old one; the built program the same as the interpreter.
- `v82_tests.rs`; the crate's tests, clippy, `scripts/native_equivalence.py`, the browser build.
