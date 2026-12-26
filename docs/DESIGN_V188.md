# DESIGN V188: an operator of an object calls its class's method directly

## What was slow

Python code that does arithmetic on objects (`self.p + self.v * dt` with a vector class)
went through three calls for every operator. Since DESIGN_V174 `a * b` is one instruction,
`OCall`, that answers two plain numbers itself and otherwise calls the operator's function
`__py_o_mul`. That function asks `type(a)`, compares the name with each class that has
`__mul__`, and only then calls `__py_c_Vec___mul__`. On `bench/pyspeed/vec_ops.py`
(200 bodies, 500 steps) Ahsare took 76 ms against Python's 40 ms.

A second cost came from machine code. `Body.step` holds nothing but operators on objects
and field reads of objects, so its machine code handed every one of its instructions back
to the instruction list, one by one. The program ran 25% slower with machine code than
without it (54 ms against 44 ms after the first change).

## What changed

1. `OCall` with an object on the left looks up the class's own method for the operator,
   `__py_c_<class>___<op>__`, and calls it in place of the operator's function. The lookup
   is done once for each program, operator function and record shape and kept in a short
   list on the interpreter (`ocall_cache`, at most 64 entries, cleared when a new program
   is installed). Shapes are interned and never freed, so the shape's address names the
   class. Only methods of exactly two parameters are taken: a method with defaults keeps
   going through the operator's function, which passes them (`habit_ops::cases`), and so
   do `==`, classes of the library (names starting with `__`) and an object whose class
   inherits the method without defining it.
2. `vmjit_cg::bans` weighs a whole function body, not only its loops. When what the
   machine code gains falls short of its hand-overs by more than one hand-over (`HAND_OVER`,
   the cost that a call to the function from machine code then pays instead), the function
   is left to the instruction list: `vmjit.rs` marks it `NEVER`, clears its `call0` and, if
   it had machine code from an earlier guess, marks that stale, so it is asked no more.
   A first try that declined any function whose sum was below zero cost
   `bench/pyspeed/made_objects.py` 27% more instructions: its four-instruction
   `__py_new_Vec2` was declined, and every call to it from machine code was handed over.

What the program does is unchanged: `__py_o_mul` called the same method with the same two
values, without looking at `NotImplemented` or at the right operand first.

## Numbers

`bench/pyspeed/vec_ops.py`, fastest of 15 runs, wall ms, `AHSARE_NATIVE=0 AHSARE_PYTHON=0`:

| build | with machine code | without |
|---|---|---|
| main before | 76 | 66 |
| step 1 only | 54 | 44 |
| both steps | 47.5 | 44 |

Python 3: 40 ms. Instructions (callgrind, `AHSARE_JIT_BG=0`): 812M → 540M.

## Checked

- 600 random programs of classes with `+ - * < <= > >=` (methods with defaults, `*args`,
  `NotImplemented`, subclasses that inherit or override, numbers mixed in, `sorted`):
  output and errors the same as main in the interpreter, with machine code from the first
  pass and with the default thresholds.
- The full bench survey, `bench/parallel` included (422 programs): same output; only
  `vec_ops.py` moved beyond noise; `made_objects.py` has the same instruction count.

## Left

An operator method declared with `*args` is handed the right operand itself, not a tuple
of it, by the operator's function too (older than this change).
