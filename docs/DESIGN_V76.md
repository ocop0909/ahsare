# Ahsare 0.4: Python's format language in built programs

> **Türkçe özet:** `f"{x:,.2f}"`, `f"{pay:.1%}"`, `f"{n:#x}"`, `format(x, spec)` ve `"%+.1f" % x` gibi Python biçimleri artık makine koduna çevriliyor; önceden bunları kullanan her program yorumlayıcıda kalıyordu. Aynı turda base64, URL kodlaması ve bir metnin bayt uzunluğu da derleniyor.
> - 300.000 satırlık bir rapor (`bench/pyspeed/format_report.py`): yorumlayıcı 586 ms, derlenmiş program 118 ms, `ahsare run` 142 ms; Python 275 ms.
> - Ondalık yuvarlama tam değere göre yapılıyor (yarıda kalanlar çift komşuya): 60.000 rastgele sayıda yorumlayıcı ve Python'la aynı.
> - **Sınır:** metin olarak tutulan tarihlerin biçimi (`f"{d:%d.%m.%Y}"`) yine yorumlayıcıda.

Not released yet: in `main` after 0.4.0-alpha.10.

## Why

A model that writes a report formats its numbers the way Python people do: `{total:,.2f}`, `{share:.1%}`, `{n:>8,}`, `"%-10s %6.2f" % (name, x)`. These go to `__py_lib("fmt", ...)` and `__py_lib("percent", ...)`, which only the interpreter had, so `ahsare build` refused such a program and `ahsare run` never handed it to machine code. Of the 247 habit and everyday programs, these formats were the reason for three refusals, and base64, `quote` and byte lengths for two more.

## What

- The native runtime has Python's format language (`ahs_py_fmt` in aot_runtime.c), written from pyfmt.rs: fill and alignment, a sign, `#`, `0`, a width, `,` or `_` between groups, places, and the kinds `b c d e E f F g G n o s x X %`, with the interpreter's errors (`Unknown format code`, `Precision not allowed`, `Invalid format specifier`).
- `"..." % args` with a sign, `e`, `g`, `o` or `#x` (`ahs_py_percent`) turns each `%` format into one of the format language, as `percent` in pyfmt.rs does.
- `format(x, spec)` and `%` with a written-out format call the runtime straight, without a list of their two arguments.
- Every error is found before anything is built, so a `try` that takes one holds no memory.
- `{x:.2f}` of a Float: when the digits fit in 52 bits, `x * 10^p` is worked out exactly as the sum of two Floats, and which side of the halfway point it lies on is the sign of one more correctly rounded addition: ties go to the even neighbour, as `%.*f` writes them, without the multiprecision arithmetic of `printf`. Other values use `printf`.
- Each step writes into buffers on the stack; one formatted value costs one allocation, the text it gives.
- `base64.b64encode`, `urlsafe_b64encode`, `urllib.parse.quote` / `unquote` and `len(text.encode())` are built too.

Still interpreter only: a text given a date format (`strftime`); `build` names it. `b64decode`, `hashlib`, `re`, and what reaches outside the program (`__py_sys`).

## Measured

`bench/pyspeed/format_report.py` (300,000 lines with `{i:>7,} {amount:>14,.2f} {share:6.1%} {i:#x}`), median of 7, ms: Python 3.13 275; interpreter 586; built binary 118; `ahsare run` once the build is kept 142. The first version of the runtime, with `printf` and a few allocations per value, took 290 ms built.

Habit and everyday programs that build: 216 of 247 (212 before; the next refusals are `__py_sys`, `moment_text` and `re`).

## Checked

- 15,000 random format specs over Ints, Floats, Bools, texts, lists and None, interpreter against built program: the same text or the same error (apart from a date format on a text, which the built program refuses in words of its own).
- 2,400 random `%` formats with one to three values, too few or too many: the same.
- 60,000 Floats near decimal halfway points, exact binary ties, random sizes and random bits, `.Nf`, `.N%` and `,.Nf` for N from 0 to 17: the same as the interpreter and as Python.
- The fuzz programs under AddressSanitizer and UndefinedBehaviorSanitizer with leak checks, errors taken by `try` included: clean.
- `v76_tests.rs`; the crate's tests, clippy, `scripts/native_equivalence.py`.

## A later fix: a plain `f"{x:.2f}"`

A format with no group and no sign (`f"{x:.2f}"`, `"%.1f" % x`, `"{:.2f}".format(x)`) does not go to `fmt`: it takes Ahsare's own interpolation (`__fmt`), which rounds `x * 10^p` half away from zero, as Ahsare's `round` does. For a Float whose exact value lies just below a decimal halfway point that gave the digit above: `f"{2.675:.2f}"` printed 2.68 and `f"{2.55:.1f}"` 2.6, where Python prints 2.67 and 2.5. Under Python's rules both engines now write the exact value rounded half to even (the interpreter with Rust's `{:.N}`, the runtime with `py_fmt_fixed` above). An Ahsare program keeps its own rule.

Found by timing every program that builds against Python and comparing their output (`bench/habits/programs/percent_format.py`). Checked: 28,800 formatted Floats (decimal near-ties, binary ties, random bits, sizes from 1e-300 to 1e300, widths, fills and zero padding), Python, the interpreter and the built program the same.

The same comparison found `2 ** -1` stopping both engines with Ahsare's error, where Python gives 0.5. Under Python's rules two Ints with a negative exponent now take the Float power (`(-2) ** -3` is -0.125), and `0 ** -1` stops with Python's `ZeroDivisionError: 0.0 cannot be raised to a negative power`; Ahsare programs keep their error. Whole numbers past 64 bits (`2 ** 100`) still overflow.
