# Python-style programs

Three loops written the way Python programmers write them, each a `.py` file that `ahsare run`
and `python3` both run and that print the same line (twenty-ninth round, docs/DESIGN_V29.md):

| Program | What it does |
| :--- | :--- |
| `classloop.py` | calls a method of a `class` object a million times |
| `funcval.py` | calls lambdas kept in a map, `ops[names[i % 3]](s, i % 5)`, a million times |
| `dictc.py` | counts `str(i % 100)` keys with `d[k] = d.get(k, 0) + 1`, 500,000 times |

    for f in bench/pyspeed/*.py; do AHSARE_NATIVE=0 target/release/ahsare run $f; python3 $f; done

`pyspeed.json` holds the times of the round (median of 15 interleaved runs, ms, the build of
`main` before the round, the round's build and Python 3.13).

## Maps made in one step

Three more (docs/DESIGN_V107.md), with their times in `dictmake.json`:

| Program | What it does |
| :--- | :--- |
| `dict_comp.py` | `{i: str(i) for i in range(500000)}` |
| `dict_items.py` | 300,000 keys made, then `{k: v * 2 for k, v in d.items() if ...}` |
| `dict_zip.py` | `dict(zip(keys, values))` of two lists, then `dict([(v, k) for k, v in d.items() if ...])` |

## Sorting and picking by a key

`keys.py` (docs/DESIGN_V108.md): `sorted(data, key=...)`, `sum` of a generator and
`max(data, key=...)` over 300,000 numbers. Its times are in `dictmake.json` beside the maps'.

## Objects

`objects.py` (docs/DESIGN_V109.md): 200,000 objects of a class made in a comprehension, then a
method of each summed. Its times are in `dictmake.json`.

## Counting words

`bench/parallel/wc.py` (docs/DESIGN_V110.md): 6,000,000 words in 200 files counted with
`d[w] = d.get(w, 0) + 1`. Its times are in `dictmake.json`.

## Small items on every core

`bench/parallel/small_items.py` (docs/DESIGN_V111.md): three million elements whose item is a
small sum, in a parallel comprehension. Its times are in `dictmake.json`.

## Small tuples

Three programs (docs/DESIGN_V113.md), with their times in `dictmake.json` beside
`group_rows.py`, which moved with them:

| Program | What it does |
| :--- | :--- |
| `perms.py` | the 40,320 orders of `itertools.permutations(range(8))`, each tested |
| `tuple_sort.py` | 100,000 points sorted by `key=lambda p: (p[1], -p[0])` |
| `pairs.py` | 300,000 tuples made in a comprehension, then `sum(a * b for a, b in pairs)` |

## Letters and whole-number keys

Two programs (docs/DESIGN_V114.md), with their times in `dictmake.json`:

| Program | What it does |
| :--- | :--- |
| `letters.py` | the letters of a 880,000-character text counted with `ch.isalpha()` and `cnt.get(ch, 0) + 1` |
| `int_keys.py` | a `defaultdict(list)` of 1,000 whole-number keys, then a memo read with `k in memo` |

## Permutations and combinations made by the library

`perms.py` (above) and `combs.py` (docs/DESIGN_V115.md): `itertools.permutations` and
`itertools.combinations` are made by the library itself. `perms`' "before" in `dictmake.json`
is from before DESIGN_V113.

| Program | What it does |
| :--- | :--- |
| `combs.py` | the 42,504 choices of `itertools.combinations(range(24), 5)`, each tested |

## Functions that hold a value

`closures.py` (docs/DESIGN_V118.md): 500,000 calls of functions that another function made,
each holding one value, and `try_loop.py`: a loop whose `try` takes a raised error every
tenth pass. Their times are in `dictmake.json`; `dict_comp`'s "after" there is now
from this round (its "before" is from before DESIGN_V107).

## Sets of whole numbers, clear(), and keys worked out once

Three programs (docs/DESIGN_V119.md), with their times in `dictmake.json`; `int_keys`'s
"after" there is now from this round (its "before" is from before DESIGN_V114):

| Program | What it does |
| :--- | :--- |
| `sets.py` | two sets of 300,000 and 200,000 whole numbers made with `set(range(...))`, then `&`, `\|`, `-` and `^` of them, `sorted`, `max` and `min` |
| `memo_clear.py` | a memo emptied with `clear()` before each of 3,000 rounds of a recursion that fills it |
| `append_by_number.py` | 300,000 numbers grouped by `d[i % 1000].append(i)` into a `defaultdict(list)` |

## Whole-number keys hashed as numbers

No new program (docs/DESIGN_V130.md): the "after" of `memo_clear`, `dict_comp`, `int_keys`,
`append_by_number` and `sets` in `dictmake.json` is now from this round.

## An `except` line that names a kind, in one step

No new program (docs/DESIGN_V131.md): the "after" of `try_loop` in `dictmake.json` is now
from this round.

## Sets built in one pass

No new program (docs/DESIGN_V134.md): the "after" of `sets` in `dictmake.json` is now from
this round.

## Queues taken from the front

`queue_topo.py` (docs/DESIGN_V170.md): a topological order of 50,000 nodes by Kahn's walk,
its queue a `deque` taken from with `popleft()`. `queue_long.py`: a `deque` of 50,000
items taken one by one from the front while some come back at the end.

## Grid and graph walks

Two walks written the way Python programmers write them (docs/DESIGN_V158.md):

| Program | What it does |
| :--- | :--- |
| `grid_bfs.py` | a breadth-first walk of a 400 by 400 grid: `for dx, dy in ((1, 0), (-1, 0), (0, 1), (0, -1)):` and distances under `(x, y)` keys |
| `neighbours.py` | a breadth-first walk of a graph whose steps from a node are written out: `for w in (a, b, c):` |

## Log lines cut apart

`log_parse.py` (docs/DESIGN_V185.md): 80,000 log lines cut with `partition`,
`rsplit("/", 1)`, `replace("-", " ", 2)`, `find(x, start)`, `divmod` and `bisect_right`.

## Names in title case, codes and columns padded

`name_report.py` (docs/DESIGN_V181.md): 60,000 report lines made with `name.title()`,
`.ljust(18)`, `str(code).zfill(6)`, `.capitalize().center(12, ".")` and now and then
`.swapcase()`.

## Texts cut with strip

`word_strip.py` (docs/DESIGN_V178.md): a text of 40,000 records split into words, each
cut with `raw.strip(".,")`, keys and values split at `=`, counts kept in a map.

## Tuple keys asked with no tuple made

`flood_seen.py` (docs/DESIGN_V177.md): a recursive flood fill of a 30 by 30 grid, run 30
times, with `(r, c) in seen` and `seen.add((r, c))` on a set handed down the calls. `pair_counts.py`:
`counts[(a, b)] = counts.get((a, b), 0) + 1` and a map filled under `(column, row)` keys.

## A numbered loop at the top of a script

`enum_script.py` (docs/DESIGN_V173.md): `for i, x in enumerate(nums):` at the top of a script
whose index is set before the loop, 200,000 numbers checked against a map of seen values. `enum_start.py` (docs/DESIGN_V180.md): `for n, row in enumerate(rows, 1):`, 300,000 rows.

## Classes that take operators

`ops_beside.py` (docs/DESIGN_V174.md): a class with `__add__` beside a loop of a million
sums of plain numbers. `vec_ops.py`: 200 bodies moved 500 times by vectors with `__add__`
and `__mul__`.

## Pairs from `zip` in a comprehension

`matmul_zip.py` (docs/DESIGN_V162.md): 90 by 90 matrices multiplied with
`sum(x * y for x, y in zip(row, col))`.

## Lists built by joining and cutting

`perms_built.py` (docs/DESIGN_V175.md): the 40,320 orders of eight numbers built by a
recursive function out of `[x] + rest` and `xs[:i] + xs[i + 1:]`.

## An endless generator handed to a function

`gen_take.py` (docs/DESIGN_V165.md): `take(primes(), 3000)` with `primes` a `while True:`
generator and `take` a function that walks its parameter with `for` and `break`.

## Objects made by their own methods

`made_objects.py` (docs/DESIGN_V168.md): a `plus` method that returns a new object, and a
method that sets a field to a new object, each run 200,000 times.

## `@lru_cache` of two whole numbers

`cache_ways.py` (docs/DESIGN_V171.md): the partitions of 300 counted by a function of two
arguments under `@lru_cache(maxsize=None)`, about 90,000 kept results.
