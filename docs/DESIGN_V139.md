# DESIGN V139: a set's table kept with it

DESIGN_V134 to V136 give a set of whole numbers CPython's order by working out CPython's
hash table from what the set went through: which members came in, in what order, and
which went (the "ghosts" of DESIGN_V135). That table was worked out again each time it was
needed, from the whole history, and a loop that keeps changing one set needed it on every
step: `s -= t` to see whether CPython would make a new table, `pop` to find the next
member, `|=` to see how full the table is, and every walk.

## The table kept

Once a set operation needs the table (`pop`, `|=` and `update` of sets, `-=`, `^=`,
`difference_update`, `symmetric_difference_update`), the set keeps it (`Dict::tab`,
`SetTab`): the entry at each place, the place of each entry, and how many places are
taken (CPython's `fill`). From then on it is changed in place, as CPython changes its own:

- a member that comes in is placed by `set_add_entry`, in the last place a member left
  on its way or else the empty place that ends the search, and the table grows by
  `set_table_resize` when three fifths of it are taken;
- a member that goes leaves its place taken by nothing (`dummy`).

The table is tied to the set's size, count of members taken out and next arrival number
(`stamp`). Every member that comes or goes moves them on, so a table whose stamp is not the
set's is never used: a change made by a path that does not keep the table (building a
map in one pass, reordering its entries) drops it, and it is worked out again the next
time. Only the paths sets change through keep it: one key added, one taken out, many
added at once.

## Order fixes found on the way

A new generator of long programs (2,000 to 6,000 random steps of `add`, `discard`, `pop`,
`|=`, `-=`, `^=`, `&=`, `intersection_update` and `difference_update`, printing the set as
it goes) found four places where Ahsare's order was not CPython's:

- `s &= t` made a new set and bound `s` to it, so another name kept the old members.
  Now it is `set_intersection_update` in place (pyrt `__py_iand`; `&=` of numbers stays
  `&` and as fast).
- `s.intersection(xs)` of a list walked the set; CPython takes the items of `xs` in their
  order and keeps those `s` has.
- `s.difference(xs)` of a list built a set of `xs` first; CPython copies `s` and takes
  the items out, then makes a new table when more than a quarter of it is places left.
- `s |= t` into a set that is empty but had members taken out, when the table has to grow:
  CPython makes a new table and, when it is the size of `t`'s, copies `t`'s table as it is.

## Measured

- Long random set programs: of 1,000, 943 printed differently from Python before, none now.
  The earlier generators: 1,500 programs 10 → 9, 1,500 pop loops 9 → 8, 2,000 programs
  2 → 0; none newly different. With machine code from the first pass the same output.
- A loop that changes one set 300 times (`|=`, `-=`, `^=`, `difference_update`,
  `intersection_update`): 160 ms → 91 ms (Python 42), instructions 1,671M → 940M.
- Survey of the 392 bench programs: same output, total 6,501 → 6,441 ms; a word count
  that builds a large map runs the same instructions (509.3M both).

## Left

Each whole number is still kept as an 18-byte text key: building `set(range(n))` costs
about 140 instructions a member, most of what is left between that loop and Python.
`next(iter(s))` builds the list of all members first, so taking members out one by one
that way is far slower than Python.
