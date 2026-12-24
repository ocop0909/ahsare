# Ahsare 0.4: Python's format language and text methods with Python's rules

> **Türkçe özet:** `.py` dosyalarında `format(x, spec)` ve `f"{x:spec}"` artık Python'un kurallarıyla çalışıyor, yanlış biçimler de Python'un hatasını veriyor.
> - `format(True, "5")` `'    1'`, `format(True, ".2f")` `'1.00'`, `format(-42, "<08")` `'-4200000'`, `format("ab", "08")` `'ab000000'`, `format(0.0, ".1")` `'0e+00'`, `z` bayrağı (`format(-0.0001, "z.2f")` `'0.00'`) Python'daki gibi.
> - `{n:,x}`, `{c:+c}`, `{"a":=5}`, `{None:5}` gibi Python'un reddettiği biçimler artık aynı hata türü ve metniyle duruyor.
> - 56.000 rastgele biçimde Python'dan farklı satır 12.136'dan 0'a indi; derlenmiş programlar da aynı (64 biti aşan sayılar hariç, bilinen sınır).
> - Yolda: `for f in ["%g", "%.1f"]: print(f % x)` artık çalışıyor.
> - Metin yöntemleri: 28.000 rastgele çağrıda Python'dan farklı sonuç 201'den 0'a indi (`split("")` ve `partition("")` Python'un hatasını veriyor, `replace("", "-")` `'-a-b-c-'`, `"ΣΑΣ".title()` `'Σας'`, `count(x, başlangıç, bitiş)`, `expandtabs(0)`, derlenmiş programda `startswith(("a", "b"))`).

Not released yet: in `main` after 0.4.0-alpha.11.

## Why

A random sweep of 56,000 formats (every fill, alignment, sign, `z`, `#`, `0`, width, separator, places and kind, on Ints, Floats, Bools, texts, `None`, lists and numbers past 64 bits, by `format()` and in f-strings) printed something other than Python in 12,136 lines: `True` with a width or a Float kind, `0` before the width with an alignment, a text's `0`, zero in the general format, `c` aligned left, the `z` flag, and two dozen errors Python gives that Ahsare did not (or gave with other words).

## What

- The spec is read as CPython reads it: `[[fill]align][sign][z][#][0][width][grouping][.places][kind]`. `0` is the fill when none is written, and with no alignment a number's zeros go after its sign (a text's after the text). Any one character is a kind; whether the value takes it is asked afterwards.
- `format` in pyfmt.rs checks in Python's order: a spec for `None`, a list, a tuple or a set (`TypeError: unsupported format string passed to NoneType.__format__`), both `,` and `_`, a separator the kind does not take (`Cannot specify ',' with 'x'.`), then by the value's kind: an unknown kind, places, `z`, and a sign or `#` with `c` for whole numbers; an unknown kind, a sign, a space, `z`, `#` and `=` for texts. `True` and `False` with a spec are `1` and `0`, also with a Float kind. An invalid spec names the value's kind, as Python 3.13 does.
- The general format writes zero as it writes any other number (exponent 0): `{0.0:.1}` is `0e+00`, `{0.0:#.1}` `0.e+00`.
- `z`: a Float that rounds to zero is written without its minus.
- Under Python's rules the language's own `{x:.2f}` formats go to the same code (`format_value` in stdlib.rs, `ahs_f_fmt` in the C runtime), so every format of a Python file follows one set of rules. Ahsare's own programs are unchanged.
- The C runtime (`py_spec_read`, `py_fmt_check`, `py_fmt_general`) follows the same rules, so a built program refuses and writes what the interpreter does.
- habit_py.rs: a loop over written-out texts gives its name only texts, so `f % x` in `for f in ["%g", "%.1f"]` formats instead of taking a remainder.

- A Float in a `%` format is written straight into the text being made (`number_into`), not into a string of its own first: `bench/pyspeed/percent.py` 114 → 108 ms (Python 135).

## Text methods

A second sweep, 28,000 random calls of text methods (`split`, `rsplit`, `partition`, `replace`, `title`, `swapcase`, `count`, `find`, `expandtabs`, `startswith` and forty more, on plain, accented, Greek and empty texts), found 201 lines unlike Python, now none:

- `split("")`, `rsplit("", n)`, `partition("")` and `rpartition("")` stop with Python's `ValueError: empty separator` (Ahsare's own `split("")` still splits at white space).
- `replace("", to[, count])` puts `to` before every character and at the end, as Python does.
- `title` and `swapcase` write a capital sigma at the end of a word as `ς`.
- `text.count(part, start[, end])` counts in that slice; before, the reader refused the program.
- `expandtabs(0)` takes the tabs out instead of dividing by zero.
- Built programs take a tuple in `startswith` and `endswith`, as the interpreter does.

## Checked

- The 56,000 random formats and 28,000 random text-method calls: the interpreter prints what Python prints in every line. Built, 3,200 of the calls print it too, and 4,800 of the formats, apart from the lines with a number past 64 bits, which built programs do not hold (`ahsare run` then reruns the interpreter).
- The crate's tests, with `v95_tests.rs` (interpreter against Python, built program against the interpreter); two expectations of `v76_tests.rs` and `v82_tests.rs` now hold Python's own error texts.
- Every bench, habit and everyday `.py` program prints what it printed before; no interpreter timing moved beyond noise.

## Limits

- `format(float("inf"), "x")` still writes `inf` where Python refuses the kind.
- `f % 2.5` with `f` a text held by a name the reader cannot tell is a text (a function's parameter, say) and a written-out number on the right is still taken as a remainder.

## A later step: f-string holes written in place

Not released yet: in `main` after 0.4.0-alpha.13.

> **Türkçe özet:** `.py` dosyasında `f"{x}"` deliği artık ara bir metin yapılmadan, Python'un yazışıyla doğrudan metne ekleniyor. 200.000 satırlık bir f-string listesi 77 → 67 ms (Python 66), günlük ayrıştırıcı 202 → 187 ms (Python 196). Derlenmiş programlarda `float("inf")`, `float("nan")` ve `float("1e400")` artık Python'daki gibi okunuyor.

In a program read by Python's rules every hole of an f-string is `__py_str(x)`: the interpreter made a text for `x`, then copied it into the f-string's text. `StrAdd` now has a flag `py`, set when the hole is that call: the value goes straight into the text, a whole number or a text in place, anything else as `python_text` writes it, a secret refused as `__py_str` refuses it. `f"{n:02d}"` (`__py_str(format(n, "02d"))`) loses the second call too.

A program that builds 200,000 lines with four holes each, median of 5, ms: 77 → 67 (Python 3.13: 66). The log parser of `bench/pyspeed/logre.py`: 202 → 187 (Python 196), the last program of `bench/pyspeed` that was not ahead of Python.

Found on the way: built programs refused `float("inf")`, `float("-Infinity")`, `float("nan")` and `float("1e400")`, which Python reads (`ahs_endless_word` in aot_runtime.c, under Python's rules only).

Checked: 120 random files of about 60 f-strings each (numbers, Bools, `None`, texts, lists, maps, sets, a class with `__str__` and `__repr__`, `!r`): the same as Python and as before, interpreted, with machine code at every pass (`AHSARE_JIT_AT=1`), and built (40 files; tuples, which this note's Limits list, and numbers past 64 bits, which built programs refuse, left out).
