# DESIGN V168: an object whose `__init__` only sets fields is made in one step

A class whose `__init__` sets its fields from its arguments is the most common class a
model writes:

    class Vec:
        def __init__(self, x, y):
            self.x = x
            self.y = y
        def plus(self, o):
            return Vec(self.x + o.x, self.y + o.y)

`Vec(a, b)` was a call of `__py_new_Vec`. That made a record with every field at its first
value, called `__init__` with it, set `x` and then `y` on it, and gave it back: two calls
and two field writes per object. A loop of 200,000 `v = v.plus(w)` took 54 ms, against
Python's 38.

## What changed

- `habit_lift.rs` `fields_set_at_once`: an `__init__` qualifies when its body is only
  `self.f = value` lines. A text of its own may stand first. Each field must be set once,
  and no value may name `self`. Then `__py_new_Vec(x, y)` is
  `return Vec(x: x, y: y)`: the record made with those fields, in the order `__init__` sets
  them. Fields that other methods set keep their first value, as before. `__init__` stays
  a function of its own, for `super().__init__` of a subclass. Any other `__init__` (a
  `super()` call, a `print`, a value that reads `self.x`, a field set twice) is called as
  before.
- `vm.rs`: making a record counts as an instruction of the list's own. A function whose
  body only makes a record (`return P(x: a, y: b)`) had no other instruction, so it was
  left to the tree walker. Now it gets its instruction list, and machine code with it.

## Measured

- The `plus` loop: 54 / 39 ms (main / new; Python 38). Instructions for 50,000 calls:
  171M / 121M.
- `bench/pyspeed/made_objects.py` (that loop, then 200,000 field writes of a new object):
  122 / 98 ms, Python 63. `bench/pyspeed/objects.py` (200,000 objects made in a
  comprehension): 31 / 27 ms, Python 99.
- `classes2` of this round (bodies moved by vectors with `__add__` and `__mul__`): 120 /
  110 ms, Python 44. What is left is the cost of operators, which every `+` and `*` of a
  program with such a class pays (next).

## Checked

- 200 generated programs with 1 to 4 classes. Their `__init__` has 0 to 3 parameters, a
  default, a docstring, `super().__init__`, values that are lists, texts, tuples and sums of
  arguments, a value that reads `self`, a field set twice, a field set by another method, a
  `print`. The 117 that Python runs give Python's output, as before.
- 400 general generated programs: no difference. Survey of 403 bench programs: same output;
  of the two whose wall time moved, `objects.py` is this change and `small_items.py` has the
  same instruction count.
- Library tests, with `v168_tests.rs`; clippy.
