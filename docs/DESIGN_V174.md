# DESIGN V174: two numbers beside a class that takes `+` pay nothing for it

Since DESIGN_V64, an operator that one of the program's classes takes (`__add__`,
`__mul__`, `__lt__`, ...) is a call of a function written for the program, at every place
the operator stands:

    a + b   →   __py_o_add(a, b)

    fn __py_o_add(a, b):
        if type(a) == "Vec":
            return __py_c_Vec___add__(a, b)
        return a + b

That keeps Python's meaning for objects, but every `+` of the program pays a call, a `type`
and a comparison of texts. That includes the `+` of two plain numbers in a loop that
never sees an object. One class with `__add__` made a loop of a million `s = s + i * 3`
(`bench/pyspeed/ops_beside.py`) 20 times slower: 53 ms, against 2.5 ms without the class
and 74 ms in Python.

## What changed

- `vm.rs`: a call of such a function for `+`, `-`, `*`, `<`, `<=`, `>`, `>=` or `==` with two
  arguments is the new instruction `OCall`. It works its two arguments out into the places a
  call takes them from. Two numbers there are answered as `Bin` answers them (the same
  `number_plain`), with no call. Anything else, or two numbers whose answer `Bin` would not
  give either (a whole number past 64 bits), is the call of the function as before.
  `/`, `//` and `%` keep the call: Python's meaning of these on numbers is not that of
  `Bin`.
- `vmjit_cg.rs`: machine code reads `OCall` as it reads `Bin` (two numbers of known kinds in
  registers, anything else a step of the instruction list), and counts it with the calls
  when it works out what an instruction may change.

## Measured

- `bench/pyspeed/ops_beside.py`: 53 / 7.2 ms (main / new; Python 74). Instructions 131M /
  19M (200,000 passes).
- `bench/pyspeed/vec_ops.py` (bodies moved by vectors with `__add__` and `__mul__`): 109 /
  90 ms, Python 45 to 52. Objects stay behind Python here: every step makes two objects
  and calls three functions (DESIGN_V168 made the objects cheaper).

## Checked

- 150 generated programs with a class that takes one to five of `+`, `+` from the right,
  `-`, `*`, `*` from the right, `<`, `<=`, `>`, `==`. Each applies every operator to objects,
  whole numbers, floats, `True`, `2**63 - 1`, `2**70`, texts, lists and names, inside a
  loop and beside sums of plain numbers. Output as with the build before (145 the same as
  Python, the same 5 different).
- 400 general generated programs: no difference. Survey of the bench programs: same output.
- Library tests, with `v169_tests.rs`; clippy.
