# Ahsare 0.4, twenty-first round: written as in Python, read as Ahsare

> **Türkçe özet:** Bir model Ahsare'yi bilmeden yazdığında Python yazar: `def`, `True`, `None`, `f"..."`, `range(n)`, `sorted(xs, key=lambda x: ..)`, `x // 2`. Bunların her biri bir hata, bir düzeltme ve yeniden çalıştırma demekti.
> - **Yapılan.** Bu yazımlar artık oldukları gibi kabul ediliyor ve Ahsare'nin zaten yaptığı işe çevriliyor: `def`, `True/False/None`, `f"{x:.2f}"`, `"""açıklama"""`, varsayılan ve adlı argüman (`def f(a, b=2)`, `f(1, b=3)`), `lambda` (sıralama anahtarı, `map`, `filter`), `match`/`case`, `assert`, `x // y`, `range`, `enumerate`, `isinstance`, `{k: v for ..}`, demetler, `import math`, `global`, tür ipuçları, `except ValueError as e`, `raise ValueError(".." )`, `d.get(k)`, `.strip()`, `.rfind`, `.clear()`.
> - **Kural.** Yalnızca daha önce hata veren programlar başka okunur. Çalışan bir programın çıktısı değişmez; programın kendi tanımladığı bir ad (`range`, `None`, `match`...) kendi anlamını korur.
> - **Ölçülen.** Her biri bir alışkanlık taşıyan 110 küçük Python programı: 27'si Python'la aynı çıktıyı veriyordu, şimdi 89'u. Modellerin eski denemelerde yazdığı 31 tam Python programı: 0'ı çalışıyordu, şimdi 10'u hiç değişmeden çalışıyor. Kılavuz verilmeyen 12 model oturumu (6 görev, eski ve yeni sürüm): ikisi de bütün gizli sınamaları geçti; araç adımı 86'dan 60'a, hatayla biten çalıştırma 40'tan 24'e, toplam süre 678 saniyeden 515 saniyeye indi.
> - **Sınır.** Ahsare Python olmadı. Sessizce farklı kalanlar: `7 / 2` 3 verir, `-7 % 3` -1 verir, `a or b` doğru/yanlış verir, tek tırnaklı metinde `\n` kaçışı yoktur, sözlük anahtarı metindir ve sözlük anahtar sırasıyla gezilir. `class`, dosya açma (`open`), `sys`, işlevin değer olarak verilmesi yok.

Not released yet: in `main` after 0.4.0-alpha.8.

## Why

A model has read a great deal of Python and no Ahsare. Given the one-page reference it writes Ahsare; without it, or a few hundred lines into a task, its hand writes Python. The fourth round answered that with hints: `def` was an error whose message said "a function starts with `fn`". A hint costs a failed run, a read, an edit and a second run. The sixteenth round's reading found that this loop, not the size of a program, is where a session's cost sits.

The trial of this round shows the loop plainly. Six sessions were given the build of `main`, a task and no reference, only the sentence "it reads like Python". Their failed runs were: `False` and `True` unknown (4 sessions), `def` (3), `//` (2), `.strip()` (2), `range` (1). Every one of these has exactly one thing it can mean.

So the rule of this round: **a spelling that was an error and has one evident meaning is given that meaning.** Nothing is added to what a program can do. Each spelling is rewritten, before any engine sees the program, into what Ahsare already has, so the interpreter, the instruction lists, the JIT, the machine code of the eighteenth and nineteenth rounds, both C paths and the browser build run it with no change of their own.

## The rule that keeps old programs as they are

Only a program that stopped with a parse error or an unknown symbol is read differently.

- A name the program binds keeps the program's meaning. A program with its own `range`, `None`, `match`, `lambda`, `True` or `list` function or variable is not touched at that name.
- `//` was a comment and still is. After a value it was already refused when what followed looked like a division (`n // 2`); it is a division now when what follows reads as the rest of an expression and its names are ones the program binds. `x = 5 // half of it` and `y = 5 // 2024-01-01` stay comments.
- A text alone on the first line of an `fn` body is printed on every call, as it was. Under `def`, which was an error before, it is the function's description and is dropped. A `"""text"""` alone on a line is dropped everywhere (three quotes were an error before).
- A `main` function is started after the script's last line. Under `def main`, or with `if __name__ == "__main__":`, the program starts it itself, as in Python.
- `List[Int]`, `Int`, `Bool`, a model's name stay Ahsare's types. Only names Ahsare never took as a type (`int`, `str`, `list[int]`, `Optional[..]`, `dict[str, int]`) are dropped as hints.

One class of program can tell the difference: one that called a method that did not exist (`.strip()`, `.rfind()`, `.clear()`, `.copy()`, `.update(m)`, `m.get(k)` with one argument) inside a `try` and relied on the error. No program of the repository does.

## What is taken

| Written | Read as |
| --- | --- |
| `def f(a, b):` | `fn f(a, b):` |
| `True`, `False`, `None` | `true`, `false`, `()` |
| `f"{x:.2f} {name}"`, `F"..."` | `"{x:.2f} {name}"`; in an f-string `{{` and `}}` are braces |
| `"""text"""`, `'''text'''` | a one-line text; lines after it keep their numbers |
| `x is None`, `x is not None` | `x == ()`, `x != ()` |
| `def f(a, b=2)`, `f(1, b=3)`, `f(b=3, a=1)` | the call is completed where it is written; a default is a plain value |
| `sorted(xs, key=lambda x: x[1], reverse=True)`, `xs.sort(key=..)`, `min`/`max` with `key=` | `xs by ..` (the order of equal elements is kept, also descending) |
| `map(lambda x: .., xs)`, `filter(lambda x: .., xs)`, `map(str, xs)` | comprehensions |
| `match v:` / `case 1 \| 2:` / `case "a":` / `case n if n > 9:` / `case _:` | an `if` chain; a value no case takes is an error that names the line and the value; a case after `case _` is an error |
| `assert cond, "message"` | `if not cond: raise "message"` |
| `a // b`, `a //= b` | division rounded down (`-7 // 2` is `-4`, as in Python) |
| `a **= b` | `a = a ** b` |
| `range(n)`, `range(a, b)`, `range(a, b, step)` | `0..n`, `a..b`, a list |
| `enumerate(xs, 1)`, `isinstance(x, int)`, `list(x)`, `tuple(x)`, `set(xs)`, `dict(a=1)`, `bool(x)` | what Ahsare has for each |
| `{k: v for k, v in pairs}`, `{x for x in xs}`, `{1, 2, 3}` | a map; a list of distinct values |
| `(a, b)`, `return a, b`, `a, b = f()`, `a = b = 0` | lists |
| `xs[::-1]`, `xs[::2]`, `xs[1:9:3]` | a helper; a negative step with a start or an end is refused |
| `d.get(k)`, `s.strip()`, `xs.copy()`, `d.update(m)`, `xs.extend(ys)`, `s.rfind(t)`, `xs.clear()`, `del d[k]` | `d.get(k, ())`, `s.trim()`, and helpers |
| `import math`, `import json`, `from typing import ..`, `from __future__ import ..` | dropped; `math.sqrt/floor/ceil/pow/gcd/fabs`, `math.pi/e/inf`, `json.dumps/loads` are the built-ins |
| `except ValueError as e:`, `except (KeyError, IndexError):`, `raise ValueError("..")` | `except e:`, `raise ".."`: there is one kind of error |
| `global count` | the script's first `count = ..` becomes a `var` |
| `x: int = 0`, `def f(x: int) -> list[str]:` | the hints are dropped, as Python does not check them |
| `if __name__ == "__main__":` | runs |
| `print(a, b, sep=", ")` | `print` with that separator |

Named and default arguments are completed by the parser from the function's head, so a call costs what it cost before. A `lambda` is taken only where one of the built-ins above takes a function; anywhere else the message says so, because a function is still not a value.

## What is not Python

Ahsare did not become Python, and a session that assumes so is wrong in ways no error reports. The reference page now lists them in a table ("What differs"):

- `7 / 2` is `3`: Int / Int cuts toward zero. `float(a) / b` divides.
- `-7 % 3` is `-1`: a remainder has the sign of its left side.
- `a or b`, `a and b` give `true` or `false`, not one of their sides.
- `'a\n'` holds a backslash and an `n`: single quotes are raw.
- A map's keys are text, and a map is walked in the order of its keys.
- A float prints without `.0`; `json.dumps` writes no spaces; an Int that overflows is an error.

Not taken, each with a message of its own: `class`, `lambda` as a value or an argument of the program's own function, `*args`, `try`/`finally`, `with`, `open`, `sys`, `collections`, `print(end=)`, `ord`/`chr`, a set's `.add`, a map's `.pop(key)` (`del d[key]` removes), `%` formatting.

## How

All of it is in the front end of `ahsare-lang`.

- `lexer.rs`: `f` prefixes, `"""`, `\'`, and the two tokens `//` (after a value, when the tail reads as an expression) and `|` (on a `case` line).
- `habits.rs`: one pass over the tokens. It returns the tokens as they are when the program uses none of the words, so a program written in Ahsare pays one scan.
- `parser.rs`: defaults in a function head, named arguments, `lambda`, `match`, set and map comprehensions, tuples, `assert`, `del`, chained assignment. The new branches are in functions of their own that are not inlined, and the map literal and `Name(field: ..)` moved out of `parse_primary` as well: in a debug build every branch of a function has its own place in the frame, and every nested bracket pays for that frame. The nesting-limit test needs 1.81 MB of its thread's 2 MB (1.90 MB before this round; the first version of this round needed 1.97 MB and overflowed on macOS).
- `habit_calls.rs`: one pass over the tree. It completes calls with named and default arguments, turns `lambda` arguments of built-ins into comprehensions and `by`, and adds a helper function, written in Ahsare, for each `__py_` name the program came to use (`__py_floordiv`, `__py_range`, `__py_step`, ...). Names that start with `__` are not shown by `check`, `lint` or the error report.

Because everything is rewritten before the checker, `ahsare build` and the browser build needed nothing. A native differential test builds the round's test programs under sanitizers and compares their output with the interpreter's.

## Measurements

**Habit programs** (`bench/habits`, `run.py`): 110 small Python programs, one habit each, run by `python3` and by `ahsare run` with no change; a program counts when both print the same after `True`/`true`, `None`/`()`, quotes and `2.0`/`2` are made alike.

| build | same as Python | prints something else | stops with an error |
| --- | --- | --- | --- |
| `main` before | 27 | 5 | 78 |
| this round | 89 | 6 | 15 |

The six that print something else are the differences listed above, on purpose in the suite. The programs were written for this round, 100 of them before any of it was built; they are a list of habits, not a sample of what models write.

**Programs models wrote.** The 31 whole Python programs of earlier trials and of the benchmarks (sessions wrote them as Python, for Python): before, none ran; now 10 run unchanged with Python's output. The other 21 stop at `sys` (7), `open` (6), `os`, `fractions`, `collections` (2 each) and `class` (2).

**Sessions without the reference.** Twelve sessions of one model, six tasks (three small, three hard: an order book, a calculator language, room bookings), two builds; no reference page, `guide` switched off, only "it reads like Python". Hidden cases decide.

| | all hidden cases | tool calls | runs | runs that failed | seconds | tokens |
| --- | --- | --- | --- | --- | --- | --- |
| `main` before | 6 of 6 | 86 | 146 | 40 | 678 | 851,514 |
| this round | 6 of 6 | 60 | 103 | 24 | 515 | 841,083 |

Both builds solved everything: correctness did not move. What moved is the way there: 30% fewer tool calls (fewer in each of the six tasks) and 24% less time (less in five of the six). Tokens are the same within 1.3%, because a session's fixed cost dwarfs a few short error rounds. One session per cell: the direction is steady, the size is not a precise number.

What the sessions of the new build still met was added after the trial and is not in its numbers: a text after `//` on the same line, `.rfind`, `.clear()`, and a `def main` that the script starts itself. A map's `.pop`, `ord` and file reading inside a function without `uses FS` remain.

## Checks

- Old build against new build, interpreter, plain error reports: 93 programs of the repository, 2000 random programs, 3708 edge programs, 14928 programs at the limits: 0 different.
- The random comparison found one real difference on the way, a text on the first line of an `fn` body that was dropped as a description; the rule above is the fix.
- `cargo test -p ahsare-lang` with the native tests required; the rebase onto the fifteenth round found a second one, `List[Int]` dropped as a foreign hint, and its fix is in the rule above too.
- The browser build runs the 110 habit programs with the native interpreter's result on every one; `web/test.mjs` passes; `scripts/native_equivalence.py` reports 54 matched, 0 mismatched.
- Speed: instructions of the eleven loop programs (callgrind), new over old: 1.0001 to 1.0015 on ten of them, about 100,000 instructions each for the two passes, which run once before the program does. wordcount moves by 1% between two runs of the same build (888 to 897 million) and the two builds overlap.

## Not done

- A function as a value (`apply(f, x)`, `f = lambda ..`), `class`, `*args`, `try`/`finally`, `with open(..)`, `sys.argv` / `sys.exit` / `sys.stdout.write`, `print(end=)`, `ord`/`chr`, Int map keys, a set type.
- A `check` warning where a difference is silent: Int `/` Int, a negative `%`, `a or b` used as a value, an escape in single quotes.
- A map's `pop(key)` and `pop(key, default)`: they need to be methods of the language in every engine (a helper changed the error a list's `pop` gives, which the edge comparison caught), and a text's `rfind` as a method rather than a helper.
