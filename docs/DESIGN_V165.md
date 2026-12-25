# DESIGN V165: a generator that never ends, handed to a function

A model writing Python hands a generator to a helper as often as it walks one where it is
made:

    def take(g, k):
        out = []
        for x in g:
            out.append(x)
            if len(out) == k:
                break
        return out

    ps = take(primes(), 3000)   # primes() is a `while True:` generator

Since DESIGN_V91, a generator that never ends works where its caller walks it: `for` with
`break`, `islice`, `next`, `zip`, and a name that keeps one. Handed to a function, it still
stopped the program: "This generator never ends, and this use of it would take all its
values". `bench/pyspeed/gen_take.py` stopped there. So did 202 of 257 generated programs
that hand such generators to functions, which Python runs.

## What changed

`pylib.rs` `endless_params`, run before the caller rewrite of DESIGN_V91:

- A function of the program qualifies when it has plain parameters (a default ends them,
  `*` leaves the function out) and is not itself a generator. A parameter qualifies when
  every use of it in the body is one of these:
  - `for target in p:` whose block leaves the loop (`break` or `return`), names `p` no more,
    holds no `def` or `lambda`, and has no `else`;
  - `next(p)` or `next(p, default)`.

  A use inside the block of another walk leaves that parameter out. So does a function
  defined twice.
- At a call of such a function, an argument that calls a generator that never ends is handed
  as a generator kept as a value: the map of DESIGN_V91 (`make`, the values worked out so far,
  where the reader stands). A name that keeps one (`h = g()`) is handed as it is.
- In such a function, each walk of a parameter that receives one becomes two ways:

      if __pl_is_gen(p):
          __py_gp1 = p
          for target in __py_gp1:   # walked by next, as for a kept name
              ...
      else:
          for target in p:          # as it was, for a list, a text, a range
              ...

  `next(p, ..)` becomes `__pl_gen_or_next(p, .., has_default)`, which steps a kept generator
  and calls `next` on anything else. Both are new in `pylib.py`.
- A kept generator now works its arguments out once, where it is made:
  `lambda __py_a0=x: g(__py_a0)` in place of `lambda: g(x)`. Python binds a generator's
  arguments when it is made. The old form failed for a generator made in a comprehension
  (`[take(count(i), 2) for i in range(3)]`): the comprehension's `i` is gone when the
  `lambda` runs.

## Measured

- `bench/pyspeed/gen_take.py`: stopped before; now gives Python's output in 305 ms
  (Python 232 on this host). That is one and a third times Python's time: taking `n` values
  of a generator worked out again costs up to twice the work of `n` (see DESIGN_V91).
- Generated programs: 330 programs of 2 to 5 generators that never end, 1 to 3 functions
  taking them (loops with `break` and `continue`, `return` from the loop, two loops over one
  parameter, `next` with and without a default), each function also called with lists,
  texts and ranges, and kept names handed on. Of the 257 that Python runs, 55 gave Python's
  output before and all 257 do now. The 200 programs of DESIGN_V91's generator: still all
  Python's output. 33 of the new programs built to machine code: 32 the same; one stops
  where numbers pass 64 bits, and `ahsare run` gives the interpreter's answer there.
- Survey of 402 bench programs: same output; the programs whose wall time moved have the
  same instruction counts. 400 general generated programs: no difference.

## Limits

- A function that does anything else with the parameter (`len(g)`, `list(g)`, hands it on,
  walks it with `enumerate`) keeps the old error.
- A generator that walks a parameter (`def evens(g): for x in g: ...yield x`) is left out.
