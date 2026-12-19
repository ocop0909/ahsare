# Ahsare Quick Reference

Everything an agent needs to write a first correct Ahsare program, on one page. `ahsare guide` prints this file. The program below is run by the test suite and prints exactly the lines listed under `# output:`. The full rules are in [SPECIFICATION.md](SPECIFICATION.md); the workflow is in [AGENT_GUIDE.md](AGENT_GUIDE.md).

```ahsare
# Blocks are indented after `:` as in Python. `#` starts a comment.
# A line that is only a value prints it; print(a, b) prints too.
n = 17                          # assigning declares; names are block-scoped
n / 5                           # Int / Int truncates toward zero
float(n) / 5
n % 5 == 2 and not n > 20       # and / or / not, true / false
2 ** 10
"n is {n}, twice is {n * 2}"    # strings interpolate, with no prefix
"{3.14159:.2f}|{n:>5}|{n:05}|{"ab":<4}|"  # formats: decimal places, width and side, zeros

half(x) = x / 2                 # one-line function
fn sign(x):                     # a block function returns with `return`
    if x < 0:
        return -1
    elif x == 0:
        return 0
    return 1
"{half(9)} {sign(-3)} {9.half}"  # f(x) can be written x.f

xs = [5, 3, 8]
xs.push(1)                      # also insert(i, v), remove(v), pop(), pop(i), sort(), reverse()
"{xs} {xs.len} {xs[0]} {xs[-1]} {xs[1..3]} {xs.sorted} {xs.sum} {max(xs)} {3 in xs}"
[x * x for x in xs if x > 2]
xs where it > 4                 # `it` is the element
xs by -it                       # sorted by a key; two keys: `ps by [it.score, it.name]`
fn push_twice(list, v):         # a function changes the list, map or record it is given
    list.push(v)
    list.push(v)
push_twice(xs, 0)
xs.len

m = {"a": 1}                    # map keys are strings
m["b"] = 2
"{m} {m.keys} {m["z"] else 0} {m.contains("a")}"
for key, value in m: "{key}={value}"

total = 0
for i in 0..10:                 # 0..10 excludes 10; `1 to 10` and 0..=10 include it
    if i == 7: break
    if i.odd: continue
    total += i
while total > 20: total -= 9
if total > 10:                  # a name set on both ways of if / else lives on after it
    size = "big"
else:
    size = "small"
"{total} {size}"

s = " Ada,Lovelace "
"{s.trim.split(",")} {s.trim.upper} {s.contains("Love")} {"a-b".replace("-", "+")} {"abc"[0..2]}"
"{int("42") + 1} {str(4) + "2"} {round(3.14159, 2)} {round(2.5)} {sqrt(16.0)} {abs(-3)}"

"{10 / 0 else "no result"}"       # `a else b`: b when a fails
try:
    raise "bad input"           # an error is a message
except e:
    "caught: {e}"

fn clamp(x: Int, lo: Int, hi: Int) -> Int:
    requires lo <= hi           # the caller's duty; a call that breaks it stops the program
    ensures result >= lo and result <= hi   # this function's duty, checked on every return
    example clamp(9, 0, 5) == 5 # run by `ahsare test`, which also hunts for an input that breaks `ensures`
    return min(max(x, lo), hi)
clamp(-3, 0, 5)

model Point(x, y)               # a record
p = Point(3, 4)
p.x = 10
"{p.x + p.y} {type(p)} {type(1.5)} {type("a")}"

d = json_decode('{"id": 7, "tags": ["a", "b"], "gone": null}')  # '...' has no {..} and no escapes
"{d["id"] + 1} {d["tags"].len} {d["gone"] == ()} {json_encode(d["tags"])}"  # JSON null is ()
# output:
# 3
# 3.4
# true
# 1024
# n is 17, twice is 34
# 3.14|   17|00017|ab  |
# 4 -1 4
# [5, 3, 8, 1] 4 5 1 [3, 8] [1, 3, 5, 8] 17 8 true
# [25, 9, 64]
# [5, 8]
# [8, 5, 3, 1]
# 6
# {"a": 1, "b": 2} ["a", "b"] 0 true
# a=1
# b=2
# 12 big
# ["Ada", "Lovelace"] ADA,LOVELACE true a+b ab
# 43 42 3.14 3 4 3
# no result
# caught: bad input
# 0
# 14 Point Float String
# 8 2 true ["a","b"]
```

## Coming from Python

| Python | Ahsare |
| --- | --- |
| `def f(x):` | `fn f(x):`, or `f(x) = ...` on one line |
| `True`, `False`, `None` | `true`, `false`; a missing value is an error, handled with `else` |
| `f"{x}"`, `f"{x:.2f}"`, `f"{s:>8}"`, `f"{s:>{w}}"` | the same without the `f`: `"{x}"`, `"{x:.2f}"`, `"{s:>8}"`, `"{s:>{w}}"`; also `fmt(x, ".2f")` |
| `7 // 2` | `7 / 2` (Int / Int truncates); `//` starts a comment, like `#` |
| `len(xs)`, `xs.append(v)` | `xs.len`, `xs.push(v)` |
| `range(n)`, `range(a, b)` | `0..n`, `a..b` |
| `d.get(k, default)` | `d[k] else default` |
| `x if c else y` | the same |
| `lambda x: x * 2`, `map`, `filter` | `[x * 2 for x in xs]`, `xs where it > 0` |
| `sorted(ps, key=lambda p: p.score)` | `ps by it.score`; largest first `ps by -it.score`; `reversed(ps by it.name)` |
| `", ".join(names)` | `names.join(", ")` |
| `class P:` with fields | `model P(x, y)` and plain functions that take a `P` |
| `try` / `except E as e` | `try:` / `except e:` (one kind of error, `e` is its message), or `value else fallback` |
| `x: int = 3` | `let x: Int = 3` (`Int`, `Float`, `Bool`, `String`) |
| `global count` | not needed: `count += 1` in a function updates the script's `count` |
| `import m` | `import "m"` (a file path; see the specification) |

Functions have no default arguments and are not values. A function that changes a list, map or record it was given (`xs.push(v)`, `m[k] = v`, `p.x = v`) changes the caller's; `b = a` and the loop variable of `for row in grid:` are values of their own, so change an element as `grid[i][j] = v`. A loop stops with an error after 10000000 iterations, and calls nest 1000 deep. Every keyword also has a Turkish spelling (`fn`/`işlev`, `if`/`eğer`, `break`/`kır`): see the specification.

## Files and JSON

- `file_read("name")` gives a file's text and `file_write("name", text)` writes one. `text.lines` gives the lines; `line.split` splits on whitespace and `line.split(",")` on a separator; `word.chars` gives the characters as a list, `word[i]` one of them and `word[a..b]` a part (both ends are written: `word[3..word.len]`).
- A function that reads or writes a file says so, and so does every function that calls it: `fn load(name) uses FS:`. Code outside functions needs nothing.
- A missing file is caught by `try:` / `except e:`, not by `else`.
- `json_decode(text)` gives lists, maps, Int, Float, String and Bool; `json_encode(v)` writes JSON on one line.
- A missing map key is an error: test with `m.contains("k")` or write `m["k"] else default`.
- `print(a, b)` puts a space between values. An uncaught `raise "message"` prints `error: message` and exits with status 1.

## Tool scripts

- `tool("server.name", {"key": value})` calls a tool of an MCP server and gives its result (maps, lists, numbers, text). The run names the servers: `ahsare run --tools tools.json script.ahs`. `ahsare tools tools.json` lists the tools as one-line signatures and `ahsare tools --guide` prints one screen on writing such a script.
- Tool names and argument names that are written out are checked against the tools before anything runs. A tool that changes something is only planned (`--plan plan.json`) until a run with `--apply plan.json` carries out exactly that plan. `--sandbox` takes the file built-ins and imports away.
- A function that calls `tool` says so: `fn load(id) uses Tools:`. One failed call: `tool(..) else fallback`.

## Checking a program

```text
ahsare check file.ahs           # errors, then warnings for mistakes that raise no error
ahsare check file.ahs --json    # the same for tools: every error at once, with a `help` field for each
ahsare run file.ahs             # an uncaught error prints its line, the values and a `fix:` line
ahsare run --caught file.ahs    # also reports the runtime errors a `try` block took
ahsare test file.ahs            # runs `example` lines and looks for inputs that break `ensures` lines
ahsare prove file.ahs           # proves `ensures` and loop lines for every input, or prints the call that breaks one
ahsare prove file.ahs --faults  # also: which small faults in a proved function no line notices, each with a call
ahsare fmt file.ahs             # canonical layout
```

When a name or spelling from another language is used, the error says what Ahsare writes instead.

## Reading an error

```text
error: List index 3 out of bounds (len=3)
  --> main.ahs:3
   |
 3 |     return xs[i]
   | ^^^
   = here, in `pick`: xs = [1, 2, 3], i = 3
   = called from line 6: `total += pick(k)`, where k = 3
   = fix: `xs` has 3 items, so its indexes are 0 to 2 (`[-1]` is the last); `i` was 3, one past the end. ...
```

- `here` gives the value of every name on the failing line, of the loop variables around it and of the function's parameters, at the moment of the error. `called from` does the same for each call that led there. So there is no need to add `print` lines and run again: the values are in the report.
- `fix` is worked out from those values and the program text: the closest key a map does have, the fields a model does have, the function that ended without `return` when a value is `()`.
- `ahsare check` warns about four mistakes that raise no error by themselves: a function that returns a value on one path and reaches its end on another (the call gives `()`); a function whose last line is a value and has no `return` (the value is printed, not returned); `name = value` inside a function that read the script's `name` before (it makes a local, the script's variable keeps its value); and a line that is only a call of a function which returns a value and changes what it is given, such as `take(parser)` (the result is printed: write `_ = take(parser)`). Run `check` before the first `run`.
- `try:` / `except e:` takes every kind of error, also a bad index or a missing key in the code it wraps, and `e` is only the message. When the output shows such a message, `ahsare run --caught file.ahs` prints the full report (line, values, `fix`) for each of them on stderr.

## Contract lines

- At the head of a block function, before its first statement: `requires cond` (what a caller must pass), `ensures cond` (what comes back; `result` is the returned value, `old(expr)` the value on entry), `example f(1) == 2` (a known answer).
- A broken line stops the program and names the function, the line and the values: ``Requirement not met: `clamp` requires lo <= hi (line 2); here lo = 5, hi = 0``. `try` and `else` do not take it. `Requirement not met` means: fix the call. `Guarantee broken` means: fix the function.
- A call with written-out arguments that breaks a `requires` line is reported by `ahsare check` before anything runs.
- `ahsare test file.ahs` prints the input that breaks a function, as a call to paste: `median([])`. Give parameters a type (`xs: List`, `n: Int`) so it can make input up.
- `ahsare prove file.ahs` settles a line for every input, not only the ones it tried: `proved`, `FAILED` with the call that breaks it, or `open`. Type the parameters (`n: Int`, `xs: List[Int]`). A proved line is not checked again when the program runs.
- At the head of a loop body, before its first statement: `invariant cond` (holds at the start of every pass and where the loop ends) and `decreases amount` (0 or more, smaller on every pass, so the loop ends). When a line after a loop stays `open`, say what the loop keeps in an `invariant` line.
- There is no `assert`: write a `requires` or `ensures` line, or `if not ok: raise "message"` in the middle of a function.
