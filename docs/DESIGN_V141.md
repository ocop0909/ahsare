# DESIGN V141: `next(iter(x))` without a list of everything

`next(iter(s))` is how Python code takes "any member" of a set, or the first key of a
map. Ahsare turned `iter(x)` into a list of all the items and `next` into taking the first
off that list, so each call cost the whole collection. A loop that takes a member and
discards it until the set is empty was quadratic: 1,500 rounds of a set of about 1,500
took 1,650 ms (Python 50).

## What it does now

- `next(iter(x))` and `next(iter(x), default)` (Python's own `iter`, one plain argument)
  become `__py_first(x)` and `__py_first_or(x, default)` (habit_prelude.txt). For a map or
  a set they ask `__py_first_key` (pyrt) for the first key alone; anything else goes the
  old way, through the list. `next` of an iterator kept in a name is unchanged.
- `Dict::first_walked` gives the first key in walk order. For a set of whole numbers it
  reads the first taken place of the CPython table the set keeps (DESIGN_V139), with no
  walk made, and makes that table when there is none, so the members a loop takes out
  next keep it up to date.
- The kept table (`Dict::tab`) is now a `OnceLock`, so a read can make it; a change made
  through a path that does not keep it drops it as before.
- Built programs take the list of keys (`ahs_m_keys`) and its first item: same answer.

## Measured

- The take-and-discard loop: 1,650 ms → 84 ms (Python 50).
- 500 new random programs that mix `next(iter(s))` and discards into long runs of set
  steps: same output as Python, as before; with machine code from the first pass the
  same. Earlier set fuzzers: no newly different program. A built program prints what the
  interpreter prints.
- Survey of the 392 bench programs: same output, total 6,479 → 6,454 ms.
