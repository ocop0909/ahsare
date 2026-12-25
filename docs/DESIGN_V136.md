# DESIGN V136: sets changed in place, as Python changes them

Python programs change a set itself in eight ways: `s.pop()`, `s |= t`, `s ^= t`,
`s -= t`, `s.update(t)` and the three `*_update` methods. Before this note three of
the methods were missing (`difference_update`, `intersection_update`,
`symmetric_difference_update` stopped the program, and `s.pop()` stopped with "needs a
List"), and `|=`, `^=` and `-=` built a new set and bound the name to it. Another name
for the same set then kept the old members, and the order the set is walked in (which
CPython fixes for whole numbers) came out different.

## What each form does now

All of them follow CPython 3.13's `setobject.c`, on the table this map already works out
for a set of whole numbers (DESIGN_V134, DESIGN_V135).

- `s.pop()` takes the member at the first taken place from where the last `pop` stopped
  (CPython's `finger`) and moves the finger past it. The finger is kept through `clear`,
  `intersection_update`, a table that grows or is made again, and `s -= t`; a copy
  (`s.copy()`, `set(s)`, `s | t`) starts at 0. An empty set gives
  `KeyError: pop from an empty set`.
- The table `pop` worked from is kept with the set (`Dict::pops`) together with the size,
  the count of members taken out and the next arrival number. The next `pop` uses it as
  long as nothing else changed the set, so popping a set empty is one table, not one per
  member: 15,000 pops of a set of 15,000 numbers took 6,273 ms and take 8 ms (Python 20).
- `s |= t` and `s.update(t)` of two sets are `set_merge`: a set merged into itself or an
  empty one changes nothing; into an empty set with no member ever taken out, a copy of
  `t`; otherwise room for all members first, then each member of `t` the set has not, in
  the order `t` is walked (`Dict::merge_set`, stdlib `__merge`).
- `s ^= t` of two sets is `set_symmetric_difference_update`: each member of `t`, in its
  walk order, taken out when `s` has it, else added; `s ^= s` empties `s`
  (`Dict::symmetric_difference_update`, pyrt `__py_ixor`; an `^=` of numbers stays `^`
  and is as fast as before).
- `s -= t` of two sets is `set_difference_update`: each member of `t` taken out, then a
  new table when more than a quarter of the places are left by members taken out;
  `s -= s` empties `s` (`Dict::difference_update`, in `eval::op_to`).
- `difference_update`, `intersection_update` and `symmetric_difference_update` take any
  iterable. `intersection_update` is CPython's: the intersection is made, then its body
  swapped into `s` (stdlib `__assign`, `Dict::take_body`, which keeps `s`'s finger).
- `union` and `intersection` of a set with itself are a copy, as in CPython.

Built programs get `__merge` and `__assign` through `ahs_mm_merge`.

## Measured

- 1,500 random programs that use these forms (`pop` in loops, the three methods, the
  in-place operators): output different from Python's in 1,062 before, 10 now. 2,000
  programs of the earlier generator without them: 259 before, 2 now. None that matched
  before differs now. The ones left are Python's own string-hash order and rare cases of
  the table worked out by replay.
- The same programs with machine code from the first pass (`AHSARE_JIT_AT=1`) print
  what the interpreter prints. Built programs print what Python prints on 39 of 40.
- Survey of the 392 bench programs: same output, total 6,561 ms before, 6,497 now.

## Left

A loop that keeps changing one set (`|=`, `-=`, `&` and pops each round) is still about
three times Python: the table of a set that members were taken out of is worked out
again from its history each time it is needed. The next step is to keep the table with
the set and change it in place.
