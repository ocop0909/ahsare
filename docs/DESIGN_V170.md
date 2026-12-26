# DESIGN V170: a list used as a queue takes its first item in constant time

A breadth-first walk, a topological order and a job queue are written with
`collections.deque`:

    q = deque([start])
    while q:
        u = q.popleft()
        ...
        q.append(v)

A `deque` here is a list, and `popleft()` is `pop(0)`, which moved every other item one
place down. A queue of `n` items cost `n` moves per pop, so the whole walk cost `n²`. A
`deque` of 50,000 items taken from the front (`bench/pyspeed/queue_long.py`) took 3.96 s,
against Python's 20 ms. Kahn's topological order of 50,000 nodes
(`bench/pyspeed/queue_topo.py`) took 1.35 s, against 56 ms.

## What changed

`desugar.rs` `queues`, a pass after `zip_comprehensions`. A name qualifies as a queue when
every use of it in a function's body (or in the script, when no function names it) is one
of these:

- a value given with `let` or `=` that does not read the name;
- `q.append(v)`;
- `q.pop(0)`, as a whole statement (`x = q.pop(0)`, `x, y = q.pop(0)` or `q.pop(0)`);
- `len(q)` or `q[0]`;
- `q` or `not q` as the whole test of an `if` or a `while`.

No loop or `except` may name it, and it may not be a parameter. Such a name gets a hidden
`__queue_head_N`, the place of its first item, set to 0 wherever the name is given a value:

- `x = q.pop(0)` becomes: the error `pop(0)` of an empty list gives when
  `head >= len(q)`, then `x = q[head]` and `head = head + 1`. Once 64 items or more were
  taken and they are more than half of the list, `q = q[head:]` and `head = 0`, so the list
  keeps at most twice what it holds.
- `len(q)` is `len(q) - head`, `q[0]` is `q[head]`, the test `q` is `len(q) > head` and
  `not q` is `len(q) <= head`.

Any other use (`for x in q`, `q[-1]`, `appendleft`, `q` handed to a function, `print(q)`)
leaves the name as it was.

## Measured

- `bench/pyspeed/queue_long.py`: 3,955 / 6.9 ms (main / new; Python 20).
- `bench/pyspeed/queue_topo.py`: 1,348 / 58 ms (Python 55).
- A `deque` of 40,000 pairs taken with `x, y = q.popleft()`: 8,591 / 17 ms (Python 24).
- `bench/pyspeed/grid_bfs.py`, whose queue stays short: no change (185 / 188 ms).

## Checked

- 800 generated programs with a `deque` or a list taken from with `popleft()` / `pop(0)`
  in a `while` loop, in the script or in a function called twice. Each loop also does
  some of these: `append` under a condition, `len(q)`, `q[0]`, `if not q`, a new
  `deque` given to the name, `appendleft`/`insert(0, ..)`, `sum(q)`, `q[-1]`, appends in a
  loop, `break`, a `while len(q) > 20` that drops items, `clear()`, `[*q]`, and an empty
  pop caught as `IndexError`. 250 more take pairs (`a, b = q.popleft()`). All give what
  the build before gave, except two that grow their queue exponentially: Python and the
  build before ran past the time limit there, and this build finished or reached its limit
  of 10,000,000 items in a list.
- 400 general generated programs: no difference. Survey of the bench programs: same output.
- Library tests, with `v170_tests.rs`; clippy.

## Limits

- A queue read any other way (`for x in q`, `q[-1]`, `q[i]`) keeps `pop(0)`'s cost.
- The list keeps up to as many taken items as it holds, so a queue of more than 5,000,000
  items can reach the limit of 10,000,000 items in a list sooner.
