# Errors and what to write

The left column is the start of what `ahsare run` or `ahsare check` prints. Most messages also carry a `help:` or `fix:` line with the same advice and the values at the failing line; read that first.

## Written the way another language writes it

| Seen | Cause | Write |
| --- | --- | --- |
Python's own spellings (`def`, `True`, `None`, `range`, f-strings, `lambda`, `class`, `import math`, `assert`) run as written and give no error. These habits do not:

| Seen | Cause | Write |
| --- | --- | --- |
| ``Expected end of line, found Ident("f"). Hint: a function starts with `fn` `` | JavaScript's `function f(a) {` | `fn f(a):` or `def f(a):` |
| ``unknown symbol `null` `` | JavaScript's `null` | `None` (the empty value `()`), or `a else fallback` |
| ``Cannot access field `length` `` | `xs.length` | `len(xs)` or `xs.len` |
| ``List has no method `.size()` `` | `xs.size()` | `len(xs)` or `xs.len` |
| ``Expected `:`, found LBrace`` | braces around a block | `:` and an indented body |
| ``Unexpected token in expression: Plus. Hint: there is no `++` `` | `x++` | `x += 1` |
| ``Hint: `import` takes a file path in quotes`` | `import re`, `import numpy` | `math`, `json`, `typing`, `sys`, `os`, `time`, `heapq`, `bisect` and `collections` are known; a file of your own is `import "m"` |
| ``Expected parameter identifier, found Star`` | `*args` | one list parameter |
| `` `nonlocal` is not there`` | `nonlocal n` in an inner function | keep the value in a list or map of the outer function, or return it |

## While the program runs

| Seen | Cause | Write |
| --- | --- | --- |
| ``Cannot apply `+` to Unit and Int`` | a function reached its end without `return`; the call gave `()` | `return value` on every way out (a line that is only a value prints it) |
| ``Key `b` not found in map`` | the map has no such key | `m[k] else fallback`, or test `m.contains(k)` |
| `List index 3 out of bounds (len=3)` | indexes run from 0 to `len - 1` | `for i in 0..xs.len`; the last element is `xs[-1]` |
| `Division by zero` | the divisor is 0 for this input | test it first, or `a / d else fallback` |
| ``Cannot apply `+` to String and Int`` | text and a number | `"{text}{n}"` or `text + str(n)` |
| ``Cannot convert "x1" to Int`` | `int()` of text that is no number | clean the text, or `int(text) else fallback` |
| `Map key must be a string, a number, a Bool or a list of these, found Model` | a record as a map key | key it by a field, `m[p.id]` |
| ``Maximum call depth (1000) exceeded calling `f` `` | a recursion that never reaches its stopping case | fix the stopping case, or use a `while` loop |
| `Loop iteration limit` | a loop ran 10,000,000 passes | the condition never became false: check what changes in the body |
| ``inside a function makes a new local variable`` | `total = total + v` in a function, meaning the script's `total` | `total += v` |

## Contract and loop lines

| Seen | Cause | Write |
| --- | --- | --- |
| ``Requirement not met: `f` requires n > 0 (line 2); here n = 0`` | the call passes what `f` does not accept | fix the call, or test the value before it; no `try` takes this error |
| ``Guarantee broken: `f` ensures result >= 0 (line 2); here result = -1`` | the function returned what its own line forbids | fix the function (or the line, if the line asked too much) |
| `Invariant broken: the loop on line 3 keeps n >= 1 (line 4); here n = 0` | a pass left the loop's own line false, or the loop was reached with it false | weaken the line to what really holds at the start of every pass and at the end, or fix the body |
| `Loop does not get closer to its end` | the `decreases` amount did not get smaller, or went below zero | name an amount that shrinks on every pass (`hi - lo`, `len(xs) - i`) |
| `` `invariant` lines stand at the head of a loop body`` | the line is after the loop's first statement, or outside a loop | move it to the first lines of the loop body |
| `function  FAILED  f: counterexample f(-4)` | `ahsare prove` or `ahsare test` found and ran an input that breaks a line | paste the call, see the error, fix |
| `function  open    f` | the line is neither proved nor broken | read the `hint:` under it; see `proving.md` |
