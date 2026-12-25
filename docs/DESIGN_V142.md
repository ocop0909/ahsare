# DESIGN V142: `t = a, b` is a tuple

Python makes a tuple of the values after `=` when they are written with commas and no
brackets: `t = a, b`, `best = 0, 0`, `d[k] = x, y`, `one = 5,`. Ahsare took `return a, b`
and `a, b = b, a` this way, but stopped with "Expected end of line, found Comma" on a
single target, so `ahsare run` handed the whole program to python3 and none of Ahsare's
speed was used.

Now, in Python files, the values after `=` with a single target (a name, an item, a
field) are one tuple, as for `return a, b`; a trailing comma makes a tuple of one.
Augmented assignment (`x += a, b`) is left as it was.

## Measured

- A loop that keeps the best of 200,000 pairs written `p = i % 1000, i * 7 % 1013`:
  66 ms before (handed to python3), 24 ms now (Python 47).
- 300 random programs built from these forms (tuples into names, map values and list
  items, one-item tuples, unpacking them again): the 71 Python runs to the end all print
  what Python prints, with and without machine code from the first pass; before, all 71
  stopped.
- No other program changes: 2,000 earlier random programs, 1,400 general ones and the
  survey of 392 bench programs print the same.
