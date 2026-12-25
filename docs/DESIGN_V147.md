# DESIGN V147: `lambda` with a default

`lambda x, i=i: x + i` is how Python code makes functions in a loop that each keep their
own `i`: a default is worked out once, where the lambda is written. Ahsare stopped on it
("Expected parameter identifier, found Eq"), so `ahsare run` handed the whole program to
python3.

Now a `lambda` parameter may have a default (`parse_lambda`; also inside a call, as in
`out.append(lambda k=k: k * k)`). Such a lambda is made a function of the program, as a
lambda no built-in takes already is (`habit_lift::lift_lambdas`), and each parameter with a
default is carried like a value the lambda captures: its default is worked out where the
lambda is written and kept with the function value. So
`[lambda x, i=i: x + i for i in range(3)]` gives three functions that add 0, 1 and 2, and
`add = lambda x, n=n: x + n` keeps the `n` of that moment. A built-in that takes a lambda
(`sorted(key=...)`) gets the function value.

A call that passes a value for a parameter with a default is not taken: the parameter
always has its default.

## Measured

- The forms above print what Python prints in the interpreter, with machine code from the
  first pass and in a built program. Before, every such program was handed to python3.
- 600 random closure programs and 1,400 general ones: no newly different output.
