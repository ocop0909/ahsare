# DESIGN V180: `enumerate(xs, start)` walks a counter; the start is read once

`for n, row in enumerate(rows, 1):` is how reports number their lines. At the top of a
script the loop went through `__py_enumerate(xs, 1)`, a prelude function that builds the
whole list of `(n, row)` tuples first, and the loop then took each tuple apart. Only
`enumerate(xs)` with no start walked a counter (`count_in_loops`, DESIGN_V173).

`bench/pyspeed/enum_start.py` (new: 300,000 rows numbered from 1, each number weighed into a
total) took 109 ms in `ahsare run`, Python 59 ms.

## A fault on the way

In a function, `habit_lift` already wrote `enumerate(xs, s)` as a loop over the places of
`xs`, with `i = k + s`. It read `s` on every pass, so a body that changed `s` moved the
numbers:

    def f(s):
        for i, x in enumerate("ab", start=s):
            s += 100        # Python: i is s, then s + 1; Ahsare gave s, then s + 101

Python reads the start once, when `enumerate` is called. A start held in a name is now held
in a hidden name `__en_b` before the loop. The multicore pass takes that hidden name as it
took the start's own name.

## What changed

- `count_in_loops` takes `__py_enumerate(xs, start)` when the start is a number or a name:
  the counter starts at it, set once before the loop, and goes up by one each pass, as for
  `enumerate(xs)`.
- `habit_lift`'s loop for functions holds a start that is a name before the loop.

## Measured

`enum_start.py`, fastest of several runs on this host: 109 ms before, 8.1 ms after; Python
59 ms. Instructions (callgrind, `AHSARE_JIT_BG=0`): 1,055M before, 73M after. The bench
survey (418 programs incl. `bench/parallel`) prints the same output before and after; the
other programs whose wall time moved have the same instruction counts.

## Checked

- 300 random scripts with `enumerate(xs, start)` over lists, texts, maps, tuples, ranges and
  empty lists, a start that is a number, a negative number, a number past 64 bits, `True` or a
  name the body changes, `break`, `continue`, the loop names changed in the body, at the top
  and in a function; interpreter and `AHSARE_JIT_AT=1`: every run prints what Python prints
  but those whose loop names were never set (a loop over an empty list, then the names read:
  `None` where Python raises `NameError`, an older difference). The old build differed on
  the start a body changes.
- The random scripts of DESIGN_V173: same output as before.
- 400 random general programs: same output as before, machine code as the interpreter.
- `cargo test -p ahsare-lang`.
