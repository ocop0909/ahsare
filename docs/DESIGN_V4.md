# Ahsare 0.4 additions: the forms a model already writes

> **Türkçe özet:** Ajan pilotu, Ahsare'nin bir ajana Python'dan ucuz gelmediğini gösterdi: kaynak kısa, ama model Python alışkanlığıyla yazıp hata alıyor ve yeniden deniyor. Bu tur, dilin kısa biçimlerine dokunmadan o alışkanlıkların çalışmasını ya da tek iletide düzelmesini hedefler.
> - `break` / `kır`, `continue` / `devam`, `pass` / `geç` eklendi.
> - Fonksiyonlar betiğin değişkenlerini okur ve `sayac += 1` ile günceller; `global` yoktur.
> - `**`, `*=`, `/=`, `%=`, `a < b < c`, `0..=n`, `1e3`; `round`, `floor`, `ceil`, `sqrt`, `pow` eklendi.
> - Listelerde `insert`, `remove`, `pop(i)`, `count` ve `xs[a..b]` dilimleri var.
> - `not` sözcüğü Python'daki gibi bütün karşılaştırmayı kapsar (`not x in xs`).
> - `def`, `True`, `None`, `.length`, `lambda`, `x++` gibi alışkanlıklar hata iletisinde Ahsare yazımıyla karşılanır; yakalanmayan hata satırını söyler.
> - Python'ın `n // 2` bölmesi artık sessizce yoruma dönüşmez: hata verir.
> - Döngü sınırı 100000'den 1000000'a çıktı.
> - Tek sayfalık, testlerde çalıştırılan başvuru: `ahsare guide`.
> - Ölçüm: eklemeleri gerektiren 8 görevde 621 token 427'ye indi (Python'ın 1.29 katından 0.89 katına). 28 görevlik ölçüm aynı kaldı (0.69x). 32 alışkanlık programından eskiden hiçbiri çalışmıyor ya da düzeltmeyi söylemiyordu; şimdi 32'si de.
> - Ölçülmeyen: ajan pilotu yeniden koşulmadı; macOS ve Windows'ta CI bu değişikliklerle çalıştırılmadı.

## Why

The 28-task benchmark says an Ahsare program is 0.69x the tokens of the Python program. The agent pilot ([AGENT_PILOT.md](AGENT_PILOT.md)) says an agent still spent about 3% more tokens per task in Ahsare than in Python with the short reference, and about 21% more with the full guide. The source is shorter, but the session is not: a model writes what it knows from Python, the program is refused, and the model reads an error, the guide, and tries again.

The pilot's own notes name two of the causes: at least two agents wrote a flag in place of the missing `break`, and one ran into the loop limit. Three things made that loop longer than it had to be:

1. **Ordinary forms were missing.** There was no `break` or `continue`, no power operator, no way for a function to update a counter the script owns, no `insert` or `remove`. Each needs a workaround, and a workaround costs tokens and a chance to get it wrong.
2. **Errors did not say what to write.** `def f(x):` gave `Expected end of line, found Ident("f")`. An uncaught runtime error did not name its line.
3. **Some Python spellings meant something else, silently.** `n // 2` was `n` followed by a comment. `not x in xs` was `(not x) in xs`.

This round fixes those and leaves the short forms of [DESIGN_V2.md](DESIGN_V2.md) as they are. Every program that ran before runs now with the same output, with one exception listed under "What changed for existing programs".

## What was added

### Loop control

`break` / `kır` leaves the nearest loop and `continue` / `devam` starts its next iteration, in `for`, `while` and `repeat` loops on all four engines. Outside a loop they are a parse error. `pass` / `geç` alone on a line is an empty statement. The three words are contextual: `pass = 7` is still an assignment.

### The script's names in functions

A function reads every name the script binds at top level. `name += expr`, `name[i] = v`, `name.field = v` and mutating methods update the script's variable. A plain `name = expr` in a function makes a local, unless the script declared the name with `let` or `var`.

The trap this leaves is `count = count + 1`: it would read the script's `count` and then make a local. The checker refuses it and says to write `count += 1`.

**Rejected alternative:** Python's `global` statement. It costs a line in every function that updates state, and a model that forgets it gets a wrong answer in Python's own rules (`UnboundLocalError`) just as often.

### Operators and numbers

- `*=`, `/=`, `%=` beside `+=` and `-=`.
- `a ** b`, grouping to the right and binding tighter than a sign on its left, as in Python. Two Ints give an exact Int or the overflow error. A negative Int exponent is an error that says to use a Float base, because `2 ** -1` silently becoming `0` or a Float would both surprise.
- `a < b <= c` chains ordering comparisons. The middle operand is read twice, so it may not hold a call.
- `1e3` and `2.5e-3` are Float literals; `0..=n` is the inclusive range beside `1 to n`.
- `round`, `floor`, `ceil`, `sqrt`, `pow`. `round(x)` gives an Int with halves away from zero. `round(x, places)` is computed as scale, round, unscale with exact IEEE steps, so every engine and platform gives the same Float.
- The word `not` now sits between `and` and the comparisons, so `not a == b` and `not x in xs` read as in Python. `!` still binds to one value.

### Lists and maps

`xs.insert(i, v)`, `xs.remove(v)`, `xs.pop(i)`, `xs.count(v)`, `m.remove(key)`, `text.count(part)`, and `xs[a..b]` as another spelling of the slice `xs[a:b]`. Removing a value or key that is not there is a value error, so `xs.remove(v) else 0` ignores it.

### Errors that name the fix

- An uncaught error prints `--> file:line` and the source line, on the interpreter and the JIT.
- `hints.rs` maps habits from other languages to the Ahsare spelling: `def`, `function`, `class`, `import name`, `switch`, `lambda`, `x++`, C-style `for`, braces, default parameters, `True` / `None` / `null`, `range`, `self`, `input`, `.length`, `.strip()`, `.toUpperCase()`, `String + Int`, lower-case type names and others. The hint is part of the message, and it is the `help` field of `check --json`.
- `n // 2` is a lexer error that points to `/`. `total // count` cannot be told from a comment by the lexer, so `check` reports the warning `comment_after_value` for it.

### The loop limit

One loop may run 1000000 iterations, up from 100000. A sum over a few hundred thousand rows is an ordinary program, and it used to stop with a limit error. The limit still exists, on every engine, with the same message.

### One page to load

[QUICK_REFERENCE.md](QUICK_REFERENCE.md) is the syntax as one program of about fifty lines, with its output, and a Python-to-Ahsare table. `ahsare guide` prints it. The test suite runs the program and checks the table's spellings, and a test keeps the copy the binary embeds equal to the file in `docs/`.

## Measurements

All counts are `o200k_base` tokens (tiktoken).

| What | Before | After |
| :--- | ---: | ---: |
| 28-task benchmark, Ahsare against Python (`scripts/token_bench.py`) | 1039 vs 1497 (0.69x) | unchanged |
| Eight tasks that need the additions, Ahsare tokens (`scripts/v4_bench.py`) | 621 | 427 |
| The same eight tasks against Python (480 tokens) | 1.29x | 0.89x |
| Python-style programs that use a 0.4 form and run (`bench/v4/habits.py`) | 0 of 14 | 14 of 14 |
| Python-style mistakes whose error names the Ahsare spelling (same script) | 0 of 18 | 18 of 18 |
| Language text a model must load first | 2862 (agent guide) | 1440 (quick reference) |

How to read them:

- The eight tasks were chosen because they need an addition. The table says what the additions are worth where they apply; an average program gains nothing, which is why the 28-task number did not move. One task (`02-skip`) is five tokens longer with `continue` than with nested `if`: `continue` is there because models write it, not because it is shorter.
- The 32 habit programs were written to cover the additions, so the old score of zero is by construction. The number that matters is that none is missed now.
- The agent guide grew from 2862 to 3321 tokens with the new rules. The quick reference is the smaller thing to load.
- **Not measured:** the agent pilot was not run again, so there is no number yet for what a whole session costs after these changes. That is the measurement that decides whether the round worked. `bench/agent_pilot/prompts.md` is left as the record of the prompts the pilot used.

## What was verified, and what was not

- Each addition has tests in `v4_tests.rs`. The programs in `NATIVE_PROGRAMS` run on the interpreter, the typed C backend and the dynamic C runtime under AddressSanitizer and UndefinedBehaviorSanitizer and must print the same bytes; `jit_tests.rs` compares the JIT with the interpreter, including the line an error is reported at.
- Every example in this document's siblings (the specification, the agent guide, the quick reference) is run by the test suite.
- The changes were built and tested on Linux x86-64 only. The CI workflow tests macOS and Windows, but it has not run on these commits.
- Float `**` and `sqrt` call the platform's `pow` and `sqrt`. `sqrt` is exact by IEEE 754; `pow` is not required to be, so the last digit of a Float power could differ between platforms. Int powers are computed by squaring and are exact everywhere.

## What changed for existing programs

- `not a in xs`, where `a` is a Bool and `xs` a list of Bools, used to mean `(not a) in xs` and now means `not (a in xs)`. With `==` and `!=` on Bools the two readings give the same value, and every other old use of `not` before a comparison was a type error.
- A value followed by `//` and only a number (`x // 2`) is now an error. As a comment it was legal before.
- Programs that relied on the loop limit of 100000 to stop now run ten times longer before they stop.

## Open decisions

- **Turkish words.** `kır`, `devam` and `geç` were chosen for `break`, `continue` and `pass`.
- **`//`.** It stays a comment, with the error and the warning above. The alternative is to make it floor division and keep only `#` for comments, which breaks programs that comment with `//`.
- **`round(2.5)`.** It is `3` (halves away from zero, what people expect); Python gives `2`. `round(41.05, 1)` is `41.1`; Python, which rounds the exact binary value, gives `41.0`.
- **The loop limit.** 1000000 is still a fixed number. It could be higher, or set per run.
- **The call depth of 64** was left alone; recursion deeper than that needs a loop.
- **Native error lines.** A native binary still prints `error: ...` without a line.

## Not done

Functions as values and lambdas, sorting by a key, default and keyword arguments, format specifiers in interpolation (`{x:.2f}`), reading standard input, and `match`. Each is a larger design than this round's additions. Known rough edge: `math.sqrt(x)` is read as the dot call `sqrt(math, x)` and fails with an arity error instead of the hint that `math` needs no import; `math.pi` gets the hint.
