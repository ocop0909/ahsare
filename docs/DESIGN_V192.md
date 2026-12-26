# DESIGN V192: `all(..)` and `any(..)` of a generator stop at the first element that settles

## What was wrong

Python's `all(x for x in xs)` and `any(...)` walk a generator one element at a time and stop
at the first element that settles the answer: the first false one for `all`, the first true
one for `any`. Ahsare read a generator expression in an argument as a list comprehension, so
the whole list was made first and then tested. That is slower, and it is not what Python
does when an element after the settling one has an effect or raises:

```python
def check(x):
    if x == 2:
        raise ValueError("no")
    return x < 2
print(all(check(x) for x in [1, 3, 2]))   # Python: False. Ahsare raised ValueError.
```

The prime generator of `bench/pyspeed/gen_take.py` (`if all(n % p for p in found if p * p
<= n)`) worked out every remainder for every number: 1,986 ms without machine code, 213 ms
with it, against Python's 117 ms.

## What changed

1. The parser marks a call of `any` or `all` whose one argument is a generator written
   without square brackets (`ast::LAZY_CALL_LINE`, docs/DESIGN_V193.md). In a program read
   by Python's rules such a call also becomes a call of the helper `__py_allg` or
   `__py_anyg` (`parser::ALL_GEN`, `ANY_GEN`; in `habit_calls::PRELUDE`, each simply
   `all(xs)` / `any(xs)`). A program that gives `all` or `any` a meaning of its own (a
   `def`, or the name used other than in a call) keeps its calls as they are (`own_name`).
   `habit_anyall` (DESIGN_V193) still turns a marked call over a comprehension of one name
   that its statement works out first into a loop before the statement; every other marked
   call (a later argument of `print`, the right side of `or`, a generator of two names such
   as `for k, v in m.items()`) is left to the helper.
2. `vm.rs` (`comp_settle`) builds such a call as the comprehension's loop with no list: each
   element is tested by Python's truth as it comes (`jump`), the first that settles the
   answer ends the walk, and the answer is `True`/`False` as Python gives it.
3. Built programs (`aot_dyn.rs`, `comp_settle`): the comprehension's C loop gets a stop flag
   in its condition, set by the element that settles the answer, so the loop ends after that
   element's own clean-up.
4. `par.rs` (`lazy_comps`) works no element of such a generator out ahead in parallel.

Everything else that reads the helper (the tree walker, a generator whose comprehension the
VM does not take) calls `all`/`any` of the list, as before.

DESIGN_V193 came into `main` while this was open; with both, gen_take's calls are loops of
V193 and the rest is this note's.

## Numbers

`bench/pyspeed/gen_take.py`, fastest of 3 runs in the bench survey, wall ms: 240 → 74
(Python 138). Its prime generator alone: 213 → 47 ms with machine code, 1,986 → 229 ms
without (Python 117). Built: 15 ms.

## Checked

- 400 random programs of `all`/`any` over generators of lists, ranges, texts, maps, sets,
  tuples, `.items()`, `enumerate`, `zip` and endless generators, with conditions, functions
  that record each element and raise at one of them, and a program's own `all`: programs
  whose output differs from Python's went from 88 to 9 (the 9 are a program's own `all`
  handed a generator, older than this change), the same in the interpreter, with machine
  code from the first pass and by default; none that matched Python before differs now.
  150 of them built: one differs from Python, none differs where main's built program did
  not.
- The full bench survey, 422 programs with `bench/parallel`: same output; `gen_take.py`
  240 → 74 ms, nothing slower beyond noise.
- `cargo test -p ahsare-lang`: all pass (new v192_tests.rs).

## Left

- A range of more than 10,000,000 numbers is refused before the walk starts
  (`Range size exceeds limit`), as for any comprehension, even where the answer would be
  settled early.
- A program's own function that is handed a generator still gets the whole list (older
  than this change).
