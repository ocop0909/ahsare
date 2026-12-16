# A small calculator

`program.txt` (in the current directory) has one statement per line. Blank lines are ignored. A statement is either

- `<name> = <expression>`, which stores the value under the name (a later statement may store a new value), or
- `print <expression>`, which prints the value on its own line.

An expression is made of integer literals (digits only), names (a letter followed by letters, digits or `_`; `print` is never used as a name), the binary operators `+`, `-` and `*`, a unary minus (which may be repeated, `--3` is 3), and parentheses. `*` binds tighter than `+` and `-`; the binary operators group from the left; unary minus binds tighter than `*`. Spaces and tabs may appear anywhere between tokens, or not at all (`a=1+2`). Parentheses may be nested up to 100 deep and an expression may have several hundred terms. All values fit in 64-bit signed integers.

Every line in the file is well formed. The only possible error is a name that has no value yet: the statement then prints `error: undefined <name>` (the first such name, reading the expression from left to right) and has no other effect.

For the file given here the output is:

```
14
-20
error: undefined y
9
```
