# DESIGN V177: tuple keys of whole numbers asked with no tuple made; `seen.add(v)` in place

Grid walks keep the cells they reached in a set or a map under `(row, col)` keys. A map keeps
such a key as the text of the tuple (DESIGN_V30), so every `(r, c) in seen` made a tuple, wrote
it out as a new text, looked the text up and threw both away; and `seen.add(v)` on a set the
program hands to a function (a parameter, whose kind the program does not settle) called the
prelude's `__py_set_add`, a whole function call for one map write.

`bench/pyspeed/flood_seen.py` (new: a recursive flood fill of a 30 by 30 grid run 30 times,
the set handed down the calls) took 42 ms in `ahsare run`, Python 25 ms. The same program with
whole-number keys (`r * 100 + c`) took 24 ms: the tuple keys were the difference.

## What changed

- `(a, b) in m` with the tuple written out (two to four items) is a new instruction,
  `Op::InTuple`: the items go to temporaries as for a tuple, and when `m` is a map and every
  item is a whole number, the key the tuple would be is written into a buffer kept for the
  purpose (`map_keys::with_int_tuple_key`) and looked up, with no tuple and no text made.
  Anything else (a list, other items) makes the tuple and asks as before.
- `x in m` and `m[x]` where `x` is a tuple of whole numbers already made (a name holding it,
  as DESIGN_V160 makes `(nx, ny)` once) look the key up from the same buffer.
- `m[x] = v`, `m[x] += 1` and `m.get(x, d)` with such a tuple look the key up the same way;
  a key that is not there yet is added with its text made once and no second search (it
  was made twice and searched for three times).
- `s.add(v)` as a statement on its own, on a name, in a program read by Python's rules
  becomes the prelude function's body where it stands: the check that `s` is a set (with
  the same `AttributeError` when it is not) and `s[v] = true`. An Ahsare program's own
  `__py_set_add` (sets kept as lists) is left alone.

The keys are the very texts `key_of` gives, so a map finds the same entries as before:
`(True, 2.0)` and `(1, 2)` are still one key.

## Measured

Fastest of several runs on this host, interpreter, before / after / Python:

| Program | Before | After | Python |
| :--- | ---: | ---: | ---: |
| `flood_seen.py` (new) | 42 ms | 28 ms | 25 ms |
| `grid_bfs.py` | 171 ms | 157 ms | 154 ms |
| `pair_counts.py` (new) | 158 ms | 145 ms | 118 ms |

Instructions (callgrind, `AHSARE_JIT_BG=0`): `flood_seen.py` 614M → 358M, `grid_bfs.py`
1,882M → 1,656M, `pair_counts.py` 1,863M → 1,629M. The bench survey (410 programs incl. `bench/parallel`) prints the same
output before and after.

## Checked

- 800 random programs of sets and maps with tuple keys (whole numbers, `True`, `2.0`, `-0.0`,
  texts, `None`, numbers past 64 bits, nested tuples; `in`, `not in`, `get`, `[]`, `[] =`,
  `+=`, `add`, a `defaultdict`, the set and map handed to a function), interpreter and
  `AHSARE_JIT_AT=1`: all 1,600 runs print what Python prints, as the old build did.
- 400 random general programs: same output as before, machine code as the interpreter.
- `cargo test -p ahsare-lang`.
