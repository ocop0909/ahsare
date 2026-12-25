# DESIGN V162: comprehensions over `zip` of two lists make no pairs

A matrix product written the way Python programmers write it,

    [[sum(x * y for x, y in zip(row, col)) for col in bt] for row in a]

ran 2.3 times Python's time (`bench/pyspeed/matmul_zip.py`, 90 by 90: 230 ms, Python 98).
For every row and column, `zip` made a list of pairs, and the comprehension split each pair
into its two names. Written by hand as `sum(row[i] * col[i] for i in range(...))`, the same
program ran in 62 ms.

## What changed

`desugar::zip_comprehensions` reads a comprehension `[item for x, y in zip(xs, ys) if cond]`
over two names as

    [item' for i in range(min(len(xs), len(ys))) if cond'] if type(xs) == "List" and type(ys) == "List"
    else [item for x, y in zip(xs, ys) if cond]

where `item'` and `cond'` read `xs[i]` and `ys[i]` in place of `x` and `y`. A tuple is a list
here too. Any other value (a text, a map, a range) takes the comprehension as it was written,
so `zip` walks it as before.

It applies only when the item and condition call nothing but `abs`, `min`, `max`, `len`,
`int`, `float`, `round`, `pow` and Python's arithmetic and `str`. Such calls cannot change
the lists while they are walked. The item and condition must also hold no comprehension
that binds `x` or `y` again, and no lambda. The program must have no function of its own
under one of those names, `zip` or `type`.

## Measured

- `bench/pyspeed/matmul_zip.py`: 265 / 59 ms (median of 9, cpu time, main / new; Python
  87 to 145 ms on this host during the round, whose times moved by up to 40%).
- Survey of the bench programs: same output.
- 130 generated programs of comprehensions over `zip` of lists, tuples, texts, maps,
  ranges and empty lists, with conditions, nested comprehensions and errors: no output that
  differs from both Python and the build before (21 of them checked against Python alone:
  all the same). 400 general generated programs: no difference. Library tests pass, with a
  new one in `v162_tests.rs`.

## Limits

- `[xs.pop() for x, y in zip(xs, ys)]` still prints what it printed before, not what Python
  prints: `zip` takes its pairs before the comprehension runs (a method call keeps the
  comprehension as it was written).
