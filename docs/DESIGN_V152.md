# DESIGN V152: Python's `%`, `//` and `divmod` of a `Float`, in one step each

A program read by Python's rules wrote `a % b` as `((a % b) + b) % b` and `a // k` as
`(a - a % k) / k`, less one where the remainder's sign was not the divisor's. Both are
exact for whole numbers and lose the low digits of a `Float`: `1e-7 % 3` printed
`9.999999983634211e-08` where Python prints `1e-07`, `1e16 // 3` printed
`3333333333333333.5`, `divmod(1e16, 3)` gave a remainder of `0.0`, and `-0.5 // -3` gave
`-0.0`. A generator of short programs mixing numbers, texts and lists found 151 of 600
programs printing something other than Python, most of them from these.

## What changed

- `a % b` keeps its shape `((a % b) + b) % b`, and every engine now reads it as Python's
  remainder:
  - with a literal divisor from 1 to 2^30, the instruction list's one step `ModK`, whose
    `Float` case is now `fmod` with the divisor added back where the signs differ;
  - with any other divisor (a name, a negative or a `Float` literal), a new instruction
    `ModFix`: `a % b` is worked out once, and `ModFix` adds `b` back where the signs
    differ, `0.0` signed as `b`. One division where there were two. The machine code
    compiles `ModFix` for whole numbers.
  - The tree walker (`eval.rs`) reads the same two shapes the same way; the C backend reads
    the shape with a `Float` through `ahs_d_floormod` and a value of unknown kind through
    `ahs_f___py_mod`.
- `a // k` with a literal `k` from 1 to 2^30 is written `(a - ((a % k) + k) % k) / k`, and
  read by a new instruction `DivK`: `div_euclid` for a whole number (machine code: one
  `sdiv` and a correction), CPython's float floor division for a `Float`
  (`pyrt::float_floor_div`, which rounds the quotient to a whole number and gives a zero
  the sign of `a / b`). The C backend has `ahs_i_floordivk`, `ahs_d_floordiv` and
  `ahs_py_floordivk`. Any other `//` takes `__py_floordiv`, whose `Float` case is now the
  native `__py_fdiv`.
- `divmod(a, b)` is `(a // b, a % b)` with Python's remainder (`__py_mod`), not
  `a - q * b`.
- `sum` of numbers with a `Float` among them adds as CPython 3.12 does: the whole numbers
  before the first `Float` exactly, then Neumaier's compensation (`sum([0.1] * 10)` is
  `1.0`), in the interpreter and in built programs.
- `abs(True)` is `1`; `min("hello")` and `max("hello")` take the characters;
  `s.rsplit(None, n)`, `s.rsplit()` and `s.rsplit(None)` split at runs of white space from
  the right.
- An error of the form "`f` expects X, found Y" or "Expected X ..., found Y" is a
  `TypeError` for `except` and `type(e).__name__`, as Python's would be.

## Measured

- Cpu time, median of 9 (main / new / Python 3.13): `s += i // 3` over 30,000,000 numbers
  19.3 / 14.3 ms; `s += (i * 31 + 7) % m` with `m` a parameter 56.9 / 30.4 ms; three
  remainders and a quotient per pass 39.5 / 33.4 ms. Instructions with the machine code
  compiled in place: the `//` loop 118.7M / 78.7M, the `% m` loop 138.6M / 122.9M.
- Survey of the 393 bench programs: same output; total 6,634 / 6,153 ms; collatz.py
  47.0 / 34.7, primes.py 517 / 305, primes_loop.py 610 / 402.
- 600 generated mixed programs: 151 / 8 printing something other than Python. The eight
  left all use `key=str.lower` on whole numbers, where Python stops with a `TypeError`
  and Ahsare with an `AttributeError`.
- 110 generated programs of `%`, `//` and `divmod` over edge values (signed zeros, 1e16,
  2^60, 1e-7, negative and `Float` divisors, names and literals): interpreter and machine
  code from the first pass print what Python prints; built programs of 22 of them too.
  The build before printed 12 differences in the first 5.
- 400 general generated programs (old build, new build, machine code from the first pass,
  Python): no difference. `scripts/native_equivalence.py`: no mismatch. Library tests
  pass.

## Limits

- `str.lower` given as a function and called on a whole number names the wrong error kind
  (`AttributeError`, Python's `TypeError`).
- A literal divisor past 2^30 or below 1 in `a // k` takes the general call, as a name does.
