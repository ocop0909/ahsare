# DESIGN V160: a tuple an `if` uses more than once is made once

DESIGN_V158 left the grid walk of `bench/pyspeed/grid_bfs.py` at 1.4 times Python's time. Each pass of its inner loop
makes the tuple `(nx, ny)` three times, as it is written:

    if 0 <= nx < W and 0 <= ny < H and not grid[ny][nx] and (nx, ny) not in dist:
        dist[(nx, ny)] = d + 1
        q.append((nx, ny))

Each tuple is a list made and, as a key, a text written. Written by hand as `p = (nx, ny)`
before the `if`, the same program runs 19% fewer instructions.

## What changed

`desugar::tuples_once` makes such a tuple once, into a hidden name set just before the `if`,
and every use of it in the condition and in both blocks reads that name. It does so only:

- for a tuple of names, used at least twice, at least once in the condition;
- when every name was set by an earlier statement of the same block, so making the tuple
  ahead of the condition reads names that are there and can neither fail nor change
  anything;
- when nothing in the `if` sets any of the names again, so every use has the same values;
- when the `if` holds no comprehension, no `lambda` and no `is`, which could see a name of
  their own or tell two equal tuples apart.

A tuple is a value that never changes, and a list that two names hold is copied before it
is changed, so the uses that keep it (a key, an item appended) keep what they kept before.

## Measured

- Instructions of the grid walk at 150 by 150: 420M / 339M. The host's wall times moved by
  up to 40% between runs of the same build during this round, so they are not given.
- Survey of the 399 bench programs: same output. Every program whose wall time moved was
  checked by its instructions: within 0.01%.
- 160 generated programs of `if`s using tuples of names in their conditions and blocks,
  with names set again in the blocks, `else` blocks and calls: the interpreter and machine
  code from the first pass print what Python prints. 400 general generated programs: no
  difference. Library tests pass, with a new one in `v160_tests.rs`.
