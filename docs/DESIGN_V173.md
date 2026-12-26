# DESIGN V173: a Python loop of two names updates the names it shares with the function

## The fault

The parser turns `for i, x in items:` into a loop over a hidden name whose body starts with
one statement per name, `i = __unpack(item, 2)[0]` and `x = __unpack(item, 2)[1]`. Those
two statements were `let`s. A `let` inside a loop body declares a new name in that body, so
in a Python function or script a name set before the loop was hidden, not updated:

    def last():
        i = 99
        for i, x in enumerate([3, 4]):
            pass
        return i, x          # Python: (1, 4); Ahsare gave (99, 4)

The same held for pairs (`for a, b in ps`), `zip`, `d.items()` and written-out lists of
pairs, in functions and at the top of a script, in the interpreter, the machine code and
built programs alike. Inside the loop the values were right; after it the old value came
back. Of 300 random scripts with such loops (both loop names set before the loop or not,
`break`, `else`, a start for `enumerate`), 100 printed something other than Python.

## What changed

- In a Python file the parser writes the two statements as plain assignments. The pass that
  declares a name on its first assignment (`declare_on_first_assign`) then makes a `let` of
  each name that no enclosing scope has, and leaves a name set before the loop as an
  assignment, which updates it. Ahsare's own `for a, b in` keeps its `let`s.
- The loop rewrites that read those two statements take either kind and keep it in what they
  write: `enumerate` over a counter (`count_in_loops`, and `habit_lift`'s loop for functions),
  `zip` over two places, a map's keys and values, a written-out list of pairs. The
  multicore pass already took both kinds.

## A loop that numbers its items at the top of a script

`count_in_loops` turns `for i, x in enumerate(xs):` into a loop over `xs` with a counter,
with no `enumerate`, `__pairs` or `__unpack` call per item. It looked only for two `let`s,
and at the top of a script one of the names was often an assignment already (a name set
earlier, or read by a comprehension above), so the loop kept the three calls per item.
Now it takes the loop either way.

## Measured

`bench/pyspeed/enum_script.py` (new: 200,000 numbers, pairs that add up to a target found
through a map, the loop at the top of the script, its index set before it), interpreter,
fastest of several runs on this host: 84 ms before, 30 ms after; Python 60 ms. Instructions
(callgrind, `AHSARE_JIT_BG=0`): 560 million before, 189 million after.

The bench survey (406 programs incl. `bench/parallel`) prints the same output before and
after; the programs whose wall time moved have the same instruction counts.

## Checked

- 600 runs of the 300 random scripts (interpreter and `AHSARE_JIT_AT=1`): before 200 differ
  from Python, after 92, and those 92 are all one older difference: a loop over an empty list
  whose names were never set leaves them `None` where Python raises `NameError`.
- The same 300 scripts, old build against the build with only the counter change: no
  difference. 36 of them built to machine code: all print what Python prints.
- 400 random general programs: same output as before, machine code as the interpreter.
- `cargo test -p ahsare-lang`.
