# DESIGN V186: a division by zero says what Python says; `a // b` in Rust

A Python program that divides by zero stops, or goes into its `except ZeroDivisionError`,
with Python's words in `str(e)`. Ahsare said `division by zero` for nearly every case:

| Python | Before | Python's words |
| :--- | :--- | :--- |
| `1 // 0` | division by zero | integer division or modulo by zero |
| `1.0 / 0` | division by zero | float division by zero |
| `1.0 // 0`, `5 // 0.0` | division by zero | float floor division by zero |
| `1.0 % 0`, `7 % 0.0` | integer modulo by zero | float modulo by zero |
| `(10**20) // 0` | division by zero | integer division or modulo by zero |

`a // b` of a divisor held in a name also ran a prelude function written in Ahsare, which
divided with the program's `/` and fixed the quotient afterwards: a loop of 300,000 such
divisions took 67 ms, Python 48.

## What changed

- `__py_floordiv` is a function of `pyrt.rs` (and of `aot_fast.c` in built programs):
  whole numbers divide with the quotient rounded down in one step, a Float on a side takes
  CPython's float floor division, `None`, texts, lists and maps stop with Python's
  `TypeError: unsupported operand type(s) for //`, and anything else (a class of the
  library) divides as before. An Ahsare program's `//` keeps Ahsare's words.
- A Float divided by zero, or a remainder of a Float by zero, says `float division by zero`
  or `float modulo by zero` under Python's rules (`value::eval_float_arith`, `ahs_d_div`,
  `ahs_d_rem`, `ahs_arith`).
- A `.py` program's `/` makes its right side a Float, so `1 / 0` reaches the division as
  `1 / 0.0`. A whole number on the left keeps `division by zero`, Python's words of
  `1 / 0`; `1 / 0.0` therefore says `division by zero` where Python says `float division
  by zero`, the one case left.
- `a % b` of two values Python cannot take a remainder of (`[1] % None`) stops with
  Python's `TypeError: unsupported operand type(s) for %`.

## Measured

The loop above: 67 ms before, 22 after (Python 48).

## Checked

- 300 random scripts dividing, floor dividing and taking remainders of whole numbers, Bools,
  Floats, `0.0`, whole numbers past 64 bits, `1e300`, texts, `None` and lists, written out
  and held in names, in functions and in loops that catch the error, in the interpreter and
  with `AHSARE_JIT_AT=1`: the lines that differ from Python went from 4,032 to 453. What is
  left: `1 / 0.0` above; a written-out divisor folded before the program runs
  (`[1] % True` names an `int`); the `TypeError` of `"a" / 2`, which names a `float`; and
  a Float's remainder by a whole number past 2^53, which was wrong before too.
- The same scripts built with `ahsare build`.
- 400 random general programs: the same output as before.
- The bench survey (incl. `bench/parallel`): the same output as before.
- `cargo test -p ahsare-lang`: two tests that looked for `Division by zero` in a Python
  program's `//` now look for Python's words.
