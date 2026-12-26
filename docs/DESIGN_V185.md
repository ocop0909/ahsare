# DESIGN V185: bisect, divmod, partition, replace(a, b, n), split/rsplit(sep, n), find/count from a place in Rust

These were prelude functions written in Ahsare: `bisect_left` and `bisect_right` walked the
list in the interpreter, `divmod` called two other helpers, `rsplit(sep, n)` split the whole
text and joined part of it back, `replace(a, b, n)` split and joined too, and
`find`/`count` with a start cut a slice first. Each call paid for a function of the prelude
on top of its work. They also differed from Python in places:

- `split(None, n)` and `rsplit(None, n)` took only ` \t\n\r` as whitespace, where Python also
  takes `\x0b`, `\x0c`, `\x1c` to `\x1f`, `\xa0`, `\u3000` and the other Unicode spaces.
- `divmod` of a Float and a whole number past 64 bits divided exactly (`divmod(-2.5,
  -(10**19))` gave `(2.5e-19, -2.5)`, Python `(0.0, -2.5)`); `divmod(1, 0)` said `division by
  zero`, Python `integer division or modulo by zero`; `divmod(1.5, 0)` Python says `float
  divmod()`; `divmod("a", 2)` gave Ahsare's own error.
- `replace(1, ...)`, `split(3, 1)`, `partition(5)`, a count that is not a whole number and a
  value that is not a text gave Ahsare's own errors.

## What changed

`pyrt.rs` answers `__py_bisect_left`, `__py_bisect_right`, `__py_divmod`, `__py_partition`,
`__py_rpartition`, `__py_replace_n`, `__py_split`, `__py_rsplit`, `__py_find_from` and
`__py_count_from`; the prelude functions are gone (`insort` and the bytes helpers call the
new ones). Built programs answer them in `aot_fast.c`.

- `divmod` and `partition` give a tuple under Python's rules and a list under Ahsare's, as
  the two preludes did.
- `bisect` searches a list of whole numbers, or of Floats with a Float, by its numbers;
  anything else compares by Python's `<` (`value::eval_cmp`), so tuples and texts work and a
  mixed list stops with Python's `TypeError`.
- `count(part, start, end)` on a list says Python's `list.count() takes exactly one argument`.

## Measured

Fastest of several runs on this host, `ahsare run`, 100,000 calls, ms (Python):

| Call | Before | After | Python |
| :--- | ---: | ---: | ---: |
| `s.replace("-", "+", 1)` | 80 | 21 | 27 |
| `bisect.bisect_left(xs, v)` | 54 | 11 | 30 |
| `s.rsplit(",", 1)` | 74 | 28 | 40 |
| `divmod(i, 7)` | 37 | 12 | 24 |
| `s.partition("=")` | 60 | 30 | 34 |
| `s.find("c", 3)` | 31 | 16 | 22 |

`bench/pyspeed/log_parse.py` (new: 80,000 log lines cut with all of them): 475 ms before,
167 after, Python 130; 6,502M instructions before, 2,272M after (callgrind,
`AHSARE_JIT_BG=0`).

## Checked

- 300 random scripts calling the ten functions on texts with ASCII, `é`, `Σ`, tabs, line
  breaks, `\x1c`, `\xa0`, `\u3000` and `\u2028`, on numbers, `None` and lists, with
  separators that are empty, `None` or numbers, counts that are negative, `True` or floats,
  places past either end, `divmod` of Ints, Floats, Bools, whole numbers past 64 bits,
  `1e300`, texts and `None`, and `bisect`/`insort` on lists of whole numbers, Floats, texts,
  tuples, lists and mixed kinds, with NaN: every line matches Python but 172 lines whose
  error names a tuple `list` (`'<' not supported between instances of 'int' and 'list'`), an
  older difference of every comparison. The build before differed on 1,134 lines.
- The same 300 scripts built with `ahsare build`: the same lines as the interpreter, but for
  28 comparisons of a list with a tuple whose error says `a list` and `a tuple`, also an
  older difference of built comparisons.
- 400 random general programs: the same output as before.
- The bench survey (incl. `bench/parallel`): the same output as before.
- `cargo test -p ahsare-lang`.
