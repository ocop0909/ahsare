# Ahsare 0.4: Python's `%` formatting, whole and fast

> **Türkçe özet:** Python'un eski usul `%` biçimi baştan yazıldı; artık Python'la aynı yazıyor ve onun kadar hızlı.
> - `"%-10s %6d %9.2f" % (ad, n, x)` gibi 200.000 satır: yorumlayıcı 906 ms → 74 ms (Python 74 ms); derlenmiş program 189 ms → 64 ms.
> - Eski yol 6.000 rastgele biçimin 1.511'inde Python'dan farklı yazıyordu (`%.3d`, `%-05x`, `%r`, `%5.1s` gibi); yeni yol 12.000 rastgele biçimde, bayraklar, `*`, `%(ad)s` ve hata mesajları dahil, hem yorumlayıcıda hem derlenmiş programda Python'la birebir aynı.
> - Biçim bir değişkende durduğunda (`SATIR = "%-8s %5d"` sonra `SATIR % kayit`) program hiç çalışmıyordu; artık çalışıyor.
> - `format(x, "#.0e")` ve `f"{x:#g}"` Python gibi noktayı ve sıfırları koruyor.

Not released yet: in `main` after 0.4.0-alpha.10.

## Why

Models write `%` formats in Python as often as f-strings, above all in report lines and logs. Before this change a `%` format with a text written out went to a helper of the prelude that read the format one character at a time on the interpreter: 200,000 report lines took 906 ms against Python's 75. That helper knew `d s f r x` and got many of them wrong: 1,511 of 6,000 random formats printed something else than Python (`%.3d` is three digits at least, `%-05x` pads on the right, `%r` of a text quotes it, `%5.1s` cuts before it pads, `%d` of `None` is an error). A format held in a name (`ROW % rec`) did not run at all: under Python's rules `a % b` with a name on the left is read as the remainder `((a % b) + b) % b`, and a text cannot be added to a number.

## What

- pyfmt.rs `percent` is Python's `%` formatting: the flags `- 0 + space #`, widths and places (also `*`), one length mark of C's (`%ld`), `%(name)s` of a dict, the kinds `d i u o x X e E f F g G c s r a`, a tuple for several values and any other value for one, and Python's errors with Python's words (`not enough arguments for format string`, `not all arguments converted during string formatting`, `unsupported format character 'q' (0x71) at index 1`, `%d format: a real number is required, not str`, `format requires a mapping`, ...). Floats go through the format language of DESIGN_V76 with a spec made in place; whole numbers, texts and characters are written directly.
- A `%` with a text written out on the left calls the new built-in `__py_pct(format, values)`, without a list of its two arguments; built programs call the runtime's `ahs_py_percent`, rewritten with the same steps and the same errors.
- `a % b` is a format, not a remainder, when the tuple on the right is written out or the name on the left only ever holds a text written out (every assignment to it is a text or an f-string, and it is no parameter or loop name). Any other text that reaches `%` at run time formats too (value.rs, and the runtime's `ahs_arith`), so `"z" % 3` fails as Python fails it.
- `#` of Python's format language for Floats: the point stays (`format(2.0, "#.0f")` is `2.`, `"#.0e"` gives `9.e+18`), and `g` keeps its zeros (`format(5.0, "#g")` is `5.00000`); in the interpreter and in the runtime.
- The helpers `__py_percent` and `__py_conv` of the prelude are gone.

## Measured

Median of 5, ms, Python 3.13:

| program | Python | interpreter before | after | built before | after |
|---|---|---|---|---|---|
| 200,000 lines of `"%d items, %s, %.2f%%" % (...)` | 75 | 906 | 74 | 189 | 64 |
| `bench/pyspeed/percent.py` (format in a name) | 138 | did not run | 124 | did not run | 77 |

## Checked

- 40 files of 150 random formats with the flags `-` and `0` and the kinds `d s r f F x X i` over 25 kinds of values, and 40 files of 150 random formats with every flag, `*`, places with no digits, length marks, `%(name)s` with dicts, bad kinds, formats that end too early, values left over or missing, and formats held in a name: interpreter and built programs print what Python prints, errors included (kind and message), 12,000 of 12,000.
- The habit, everyday, pyspeed, loop and example programs: no output changed but `percent_format.py`, which now prints what Python prints.
- `v85_tests.rs`; two older tests now expect Python's words (`v22_tests`, `v29_tests`); the crate's tests, clippy, `scripts/native_equivalence.py`, the browser build.
