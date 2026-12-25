# Writing and proving Ahsare

Ahsare reads like Python with fewer marks. The differences that cost a run are few, and the language tells you each one in its error message. Run `ahsare guide` once: it prints the whole language on one page (about 3,000 tokens) and every line of it is tested. This page adds the working order and what the guide leaves you to find out.

## One-off scripts

What you would give `python3 -c` or a heredoc runs as it is, with nothing to install:

```text
ahsare py - <<'EOF'                 # Python's rules: 7 / 2 is 3.5, print writes True and ['a']
from pathlib import Path
for p in sorted(Path("src").rglob("*.py")):
    print(p, len(p.read_text().splitlines()))
EOF
ahsare -c 'for i in 1..4: i * i'    # Ahsare's own, shorter
```

`os`, `pathlib`, `glob`, `shutil`, `subprocess`, `json`, `csv`, `re`, `argparse`, `datetime`, `itertools`, `collections`, `random`, `hashlib`, `urllib.parse` and the other everyday modules are in the binary. Not there: the network, `sqlite3`, packages from PyPI, integers beyond 64 bits, a generator without an end. A name a module lacks is an error before anything runs.

## A script that failed half-way

Mend it and go on. Do not start over, and do not cut scripts into pieces for fear of this:

```text
ahsare job.py             # stops at line 40, after a clone and a build
ahsare resume job.py      # the mended program goes on: commands that finished do not run again
```

`ahsare resume py - <<'EOF'` takes the mended text as well. A last command that failed is tried again.

## A result that is wrong

Ask before you add `print` lines:

```text
ahsare why report.py                 # the lines, values and conditions behind the last line of output
ahsare why --of "total" report.py    # behind the line that holds this text; after an error, behind the error
```

It touches no file.

## Changing files without fear

```text
ahsare plan fix.py        # runs it, touches nothing, prints every file and line it would change
ahsare apply              # does exactly that plan; refuses if a file changed meanwhile
ahsare undo               # takes back what the last run did to files, removed folders included
ahsare atomic fix.py      # if it fails, its changes to files are taken back
```

Plan first whenever a script removes, moves or rewrites files you did not make, and show the plan to the person. Inside a program, `from ahsare import transaction` and `with transaction():` make a block happen whole or not at all. What other programs do (`subprocess.run(["git", ..])`) cannot be planned or undone.

## The loop

```text
ahsare check main.ahs     # before the first run: errors, and four mistakes that raise no error
ahsare run main.ahs       # an error prints the values on its line, the calls that led there and a `fix:` line
ahsare prove main.ahs     # settles `ensures` and loop lines for every input
ahsare prove main.ahs --faults   # when all is proved: do the lines say enough?
ahsare prove main.ahs --fix      # the same, and writes the missing `example` lines into the file
```

- Read the whole error. The values are already in it (`= here: xs = [1, 2, 3], i = 3`), so do not add `print` lines and run again.
- State what a function gives back before you trust it: one `ensures` line at its head. Then ask `prove`, not yourself, whether it holds.
- Type the parameters of a function you want proved: `n: Int`, `flag: Bool`, `xs: List[Int]`.

## What differs from Python

Python's spellings run as written: `def`, `True` / `False` / `None`, `range(n)`, f-strings, `lambda`, `class`, default and named arguments, `with open(..)`, `d.get(k, 0)`, `assert`, `7 // 2`. The Ahsare forms (`fn`, `a..b`, `"{x:.2f}"`, `d[k] else 0`, `xs where it > 0`) are shorter. A file named `.py` gets Python's results on the first five rows below.

| Python | Ahsare, in an `.ahs` file |
| --- | --- |
| `7 / 2` is `3.5` | `3` (Int / Int cuts toward zero); `7 / 2.0` divides |
| `-7 % 3` is `2` | `-1`: a remainder has the sign of its left side |
| `a or b` gives `a` or `b` | `true` or `false`: write `a if a else b` |
| a dict keeps the order of insertion | a map is walked in the order of its keys |
| `a = box.items[0]`, then `a.n += 1` changes the box | `a` is a copy: change it where it is, `box.items[0].n += 1` |
| `yield` without an end, printing between two `yield`s | refused: a generator is worked out to its end first |

A function changes the list, map or record it is given. `ahsare prove` reads functions written with `fn` or `def` alike.

## Contract lines and loop lines

```ahsare
fn largest(xs: List[Int]) -> Int:
    requires len(xs) > 0            # the caller's duty
    ensures result >= xs[0]         # this function's duty; `result` is what it returns
    best = xs[0]
    for i in 1..len(xs):
        invariant best >= xs[0]     # what every pass of the loop keeps true
        if xs[i] > best:
            best = xs[i]
    return best

largest([3, 9, 4])
# output:
# 9
```

- `requires` and `ensures` stand at the head of a function, before its first statement. `old(expr)` in an `ensures` line is the value on entry.
- `invariant cond` and `decreases amount` stand at the head of a loop body, before its first statement. The amount is a whole number that is 0 or more and smaller on every pass: the reason the loop ends. For `while lo < hi`, `while n >= 10`, `while b != 0` or `while len(xs) > 0` it is found for you (``the `while` loop on line 6 ends: `hi - lo` ...``); write `decreases` only when the reason is something else.
- A line that does not hold stops the program and names the line and the values. `try` and `else` do not take it: `Requirement not met` means fix the call, `Guarantee broken` and `Invariant broken` mean fix the function.

## Reading `ahsare prove`

| Seen | Means | Do |
| --- | --- | --- |
| ``function  proved  f: for every Int n that meets `requires` `` | Every line of `f` holds for every such input. The run no longer checks them. | Nothing. Move on. |
| `no such input stops it with an error` | No index, division, `pop` or call in `f` can fail. | Nothing. |
| `(unless a number leaves 64 bits)` | A sum or product might overflow. | Bound the inputs in a `requires` line if that matters. |
| `function  FAILED  f: counterexample f(-4)` | The call was run and broke the line printed under it. | Run that call, fix the function (or the line, if the line was wrong), prove again. |
| `function  open    f` with `open    ensures ...` | Neither proved nor broken; 300 test calls found nothing. | Read the `hint:` line under it. |
| ``hint: the loop on line 5 changes `total` and has no `invariant` line`` | The line after the loop needs a fact about what the loop built. | Write that fact as an `invariant` line at the head of the loop body. |
| ``hint: `prove` follows whole numbers, conditions and the lengths and indexes of lists and texts`` | The line reads what a text holds, a Float, a map or a record. | Leave it: it is tested, not proved. |
| ``but no input meets the `requires` lines together`` | The `requires` lines contradict each other, so the proof is about no call at all. | Fix the `requires` lines. |

`ahsare prove --json` gives the same as one record; the exit status is 0 exactly when nothing failed.

A line may speak of every element of a list of whole numbers, in ordinary expressions: `all([x != t for x in xs])`, `all([xs[j] < t for j in 0..lo])`, `any([x == t for x in xs])`, `xs == xs.sorted`. A `for x in xs:` search that returns or breaks on `if cond:` needs no loop line: that no element passed met `cond` is found for you. Otherwise say it of the part already passed, with a counter: `for i in 0..len(xs):` and `invariant all([xs[j] != t for j in 0..i])`. `a.sorted == b.sorted` says two lists hold the same elements: a sort says `ensures xs == xs.sorted` and `ensures xs.sorted == old(xs).sorted`, and that its swapping loops keep the elements is found for you.

Simple loop facts are found for you: a counter stays in its range, a count stays below the number of elements passed, a list keeps its length or grows with the counter. Write an `invariant` line for the idea of the loop (`total * 2 == i * (i + 1)`), not for those. More patterns: `proving.md`. Errors and their fixes: `errors.md`.

## Finish

Proved does not mean right: the lines may say too little. `ahsare prove main.ahs --faults` finds out for you. It changes the body of every proved function in small ways, one at a time (`<` to `<=`, `+` to `-`, a number one higher, an update left out), and asks of each changed body whether its lines are still all proved.

```text
function  proved  count_positive: for every List[Int] xs
                  ensures result >= 0 and result <= len(xs)  (line 2)
                  no such input stops it with an error
                  faults: 3 of 6 planted faults are noticed by a line; these are not:
                    line 5, `>` became `>=`: then count_positive([0]) returns 1, not 0
                    line 5, `0` became `1`: then count_positive([1]) returns 0, not 1
                    line 6, the statement was left out: then count_positive([1]) returns 0, not 1
```

| Seen | Means | Do |
| --- | --- | --- |
| `faults: all 3 planted faults are noticed by a line` | Each of these slips would have failed the proof. | Nothing. The function is done. |
| ``line 5, `>` became `>=`: then count_positive([0]) returns 1, not 0`` | With that change every line is still proved, and the call shows the change is real: the lines allow a wrong function. | If that result matters, write the `ensures` line that tells the two apart, or an `example` line with that call. |
| ``line 4, `<` became `<=`: no call tried gives another result`` | The change is not noticed, and 400 calls found no difference. | Usually the change makes the same function (`x < lo` or `x <= lo` both return `lo`). Leave it. |
| `no call could be tried on it` | The function could not be called with made-up input. | Leave it. |

A function does not have to notice every fault. Close the ones where the call printed is a result you would not accept.

At handoff, `ahsare memory save` sets a baseline. Next session, `ahsare memory` lists changes and callers. Locate names with `ahsare memory find NAME`. A marker `# @id F82` directly above a function gives it the address `@id:F82` across moves and renames. Check callers across local imports with `ahsare memory impact @id:F82`. Use the same address for context and delta.

For a unique project function use `ahsare context @free` and `ahsare delta @free 'premium&amount>=500' 300`. On `E_AMBIGUOUS`, check `ahsare memory find free` and specify the file.

For a standalone .ahs function, start with `ahsare context FILE FN 512` (bytes). Keep its first word REV. If the returned rule matches the requested guard, use the whole rule in `ahsare delta FILE FN 'premium&amount>=500' 300 --apply REV`. Omit `--apply REV` to preview. Stop on a guard mismatch. On `return=unknown`, inspect the body and test callers. `ahsare undo` restores the file.

When the requested result is exact, use `ahsare delta @id:F82 'amount>=500' 300 --preserve 'premium=true,amount=300..499=>true' --apply REV`. This requires exactly those inputs to change to true. Use `--preserve same` for no return changes. Keep the flag when applying. Stop on E_PRESERVE or E_UNPROVEN and review the requirement or code.

If `ahsare.never` exists, run `ahsare never check`. Inspect gaps with `never gaps @id:ID`. Preview `ahsare fill @id:NEW --from @id:OLD` for proven equivalent returns. Use `--range` for an interval. Keep the arguments and append `--apply REV` only after review.

Infer a new Boolean rule with `ahsare choices @id:SHIP --infer --table 'total;299=>false;300=>true'`. An `ask` result is a missing decision. Supply known examples only, then check the completed program.

One draft `return ?` in a typed Boolean function: `ahsare choices @id:SHIP` lists checked expressions. Resolve any distinguishing input against the requirements. Filter with `--case 'total=300=>true'`. Use `--schema` for a string enum. Replace the hole and check again.

Use `--caller @id:REG same` or `--caller @id:VIP 'total=300..499=>true'` for specific caller results. Apply with the exact preview revision and identical policies. Add `--remember` to an ID preview to keep a counterexample. `ahsare memory test` replays saved cases.
