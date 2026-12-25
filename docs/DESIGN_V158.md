# DESIGN V158: loops over written-out tuples, and tuple keys of whole numbers

Of the 336 bench programs that run under both, only two were still slower than Python
(`pyspeed/sets.py` 1.7x, `pyspeed/dict_comp.py` 1.09x), so this round wrote six short
programs in the shape models write Python in: a breadth-first walk of a grid, Dijkstra with
`heapq`, a class-based simulation, word counts, a table of the longest common subsequence,
and a graph walk. Two of them were slower than Python: the grid walk 2.7x
(458 ms, Python 165) and the graph walk 1.2x. Both loop over a tuple written out in the
loop's own line:

    for dx, dy in ((1, 0), (-1, 0), (0, 1), (0, -1)):
    for w in (v * 2 % n, (v + 7) % n, (v * 3 + 1) % n):

and the grid walk keeps its distances under `(x, y)` keys.

## What changed

- A `for` over a written-out tuple or list of one to eight items walks a counter from 0,
  and each pass reads its item by comparing the counter (`desugar::count_in_loops`): no list
  is made per pass, and the loop is the counted loop machine code runs. Items that are not
  literals are worked out before the loop into hidden names, in the order Python works them
  out, so a call in an item runs once, before the loop, as in Python.
- `for a, b in ((..), (..))` over written-out pairs is no longer asked at run time whether
  its iterable is a map: it takes the same counter, and `a` and `b` are read the same way,
  with no `__unpack` call per pass.
- A tuple key is checked for a `True`, `False` or whole `Float` (DESIGN_V145) by stepping
  over its whole numbers 19 bytes at a time, and two tuple keys are compared through
  `canonical` only when one holds such a part. This was a cost DESIGN_V145 added to every
  tuple key: 14% of the grid walk.
- A tuple of whole numbers is written as a key in one pass, each number and the end of its
  part at once (`map_keys::encode`).

## Measured

Cpu time, median of 9 (main / new / Python 3.13):

| Program | main | new | Python |
| :--- | ---: | ---: | ---: |
| `pyspeed/grid_bfs.py` | 458 | 236 | 165 |
| `pyspeed/neighbours.py` | 269 | 180 | 233 |

Instructions of the grid walk at 150 by 150: 831M / 420M.

- Survey of the 395 bench programs: same output; total 6,656 / 6,598 ms, nothing slower.
- 400 general generated programs (old build, new build, machine code from the first pass,
  Python): no difference. 120 generated programs of loops over written-out tuples and lists
  (pairs and single items, literals and calls, `break`, `continue`, `else`, nested, tuple
  keys): the interpreter and machine code from the first pass print what Python prints.
- Library tests pass, with two new ones in `v158_tests.rs`.

## Limits

- The grid walk is still 1.4x Python: each `(nx, ny)` is still made as a list and written
  as a key text for each of its three uses.
- Built programs print a `-0.0` dict key as `0`, as they did before this round.
