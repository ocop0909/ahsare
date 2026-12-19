# Ahsare 0.4, twenty-second round: files, the command line and the small pieces, as in Python

> **Türkçe özet:** Yirmi birinci tur Python gibi yazılan kodu çalıştırdı ama dosya açan, komut satırını okuyan ya da `sys.exit` çağıran program hâlâ duruyordu.
> - **Yapılan.** `with open(yol) as f:` (`f.read()`, `f.readlines()`, `for line in f:`, `f.write(..)`, `"r"` / `"w"` / `"a"`), `json.load(f)` / `json.dump(x, f)`, `sys.argv`, `sys.exit(n)`, `input()`, `sys.stdin.read()`, `sys.stdout.write(..)`, `print(x, end="")`, `print(x, file=sys.stderr)`, `os.path.exists`, `time.time()`. Yanında küçük eksikler: `try:` .. `finally:`, sözlükte `pop(anahtar)` ve `setdefault`, kümede `add` / `discard` / `update` / `union`, `ord` / `chr`, `"%s: %d" % (..)`, `"{} {}".format(..)`, `isdigit`, `zfill`, `rjust`, `rstrip`, `splitlines`, `heapq`, `bisect`, `deque`, `divmod`, `max(a, b, c)`, parantez içinde üreteç.
> - **Komut.** `ahsare run prog.ahs bir iki < girdi.txt`: dosyadan sonra gelenler programın kendi argümanlarıdır; `sys.exit(3)` çalışmayı 3 durumuyla bitirir.
> - **Kural.** Yine yalnızca daha önce hata veren programlar başka okunur. Araçlarla ya da `--sandbox` ile çalışan bir program bu yoldan dosyaya, girdiye ya da argümana ulaşamaz.
> - **Yeni bir fark kapandı.** `def` ile yazılmış bir fonksiyonu yalnızca çağıran satır artık Python'daki gibi hiçbir şey yazmıyor (`fn` ile yazılanınki eskisi gibi dönen değeri gösterir).
> - **Ölçülen.** Tek alışkanlık taşıyan küçük Python programları 110'dan 174'e çıkarıldı (64 yenisi bu turdan önce yazıldı): `main` 94'ünde Python'la aynı çıktıyı veriyordu, şimdi 144'ünde. Modellerin yazdığı 30 tam Python programı: 10'u çalışıyordu, şimdi 11'i.
> - **Sınır.** Tam programlar az kıpırdadı, çünkü onları durduran başka şeyler var: `class`, iç içe `def`, fonksiyonun değer olması, demet ya da sayı anahtarlı sözlük, `a or b`'nin değeri, `for` değişkenini değiştirince listenin değişmemesi.

Not released yet: in `main` after 0.4.0-alpha.8.

## Why

After the twenty-first round, 21 of the 31 whole Python programs that sessions had written in earlier trials still stopped, and 13 of them stopped at their first lines: `import sys`, `with open(..)`. A program that reads its input from a file, takes a name from the command line or ends with a status is the ordinary shape of a script, and each of these was an error with a hint.

The rule is the twenty-first round's: **a spelling that was an error and has one evident meaning is given that meaning**, before any engine sees the program.

## What is taken

| Written | Read as |
| --- | --- |
| `open(path)`, `open(path, "w")`, `open(path, "a", encoding="utf-8")` | a file opened for reading is the list of its lines; one opened for writing is a small map that names the file |
| `with open(p) as f:` / `with a as x, b as y:` | `f = open(p)`, then the block's lines as lines of the place the `with` stands in: what they set lives on |
| `f.read()`, `f.readline()`, `f.readlines()`, `for line in f:`, `enumerate(f, 1)` | what is left of the file; a line; the lines, each with its end |
| `f.write(text)`, `print(x, file=f)` | added to the end of the file at once: nothing waits for a `close` |
| `f.close()`, `f.flush()` | nothing |
| `json.load(f)`, `json.dump(x, f)` | `json_decode(f.read())`, `f.write(json_encode(x))` |
| `sys.argv` | the program's path and the arguments of `ahsare run prog.ahs a b` |
| `sys.exit()`, `sys.exit(3)`, `sys.exit("message")`, `exit(1)` | the run ends with that status after what it printed; a message goes to the error stream with status 1; no `try` takes it |
| `input()`, `input("prompt")`, `sys.stdin.read()`, `sys.stdin.readline()`, `for line in sys.stdin:` | standard input |
| `sys.stdout.write(text)`, `print(x, end="")`, `print(a, b, sep="", end="!\n")` | text on the line that is open; the next `print` goes on that line and ends it |
| `print(x, file=sys.stderr)`, `sys.stderr.write(text)` | the error stream |
| `os.path.exists(p)`, `time.time()`, `sys.setrecursionlimit(n)`, `sys.stdout.flush()` | a Bool; seconds as a Float; nothing; nothing |
| `try:` .. `finally:`, `try:` .. `except ..:` .. `finally:` | the last block runs when the first ends, when an error leaves it (the error goes on), before a `return`, and before a `break` or `continue` of a loop around the `try` |
| `d.pop(key)`, `d.pop(key, default)`, `d.setdefault(key, [])`, `d.setdefault(k, []).append(v)` | helpers; a list's `xs.pop(i)` is the list's own method as before |
| `s.add(v)`, `s.discard(v)`, `s.update(xs)`, `s.union(t)`, `s.intersection(t)`, `s.difference(t)` | a set is a list of distinct values |
| `ord(c)`, `chr(n)` | the number of a character, and back |
| `"%s has %d (%.2f%%)" % (name, n, share)`, `"%5d\|%-4s\|%05.1f\|%x"` | the text with the values put in; a text on the left of `%` is a format |
| `"{} of {}".format(a, b)`, `"{0}-{1}-{0}"`, `"{name:>4}".format(name=..)` | the text with each `{..}` filled by the argument it names |
| `s.isdigit()`, `isalpha`, `isalnum`, `isspace`, `isupper`, `islower`, `capitalize`, `zfill(n)`, `rjust(n, c)`, `ljust`, `center`, `lstrip()`, `rstrip("\n")`, `strip("x")`, `splitlines()` | helpers |
| `heapq.heappush` / `heappop` / `heapify` / `nsmallest` / `nlargest`, `bisect_left` / `bisect_right` / `insort`, `deque` with `popleft` / `appendleft` | helpers on a list; tuples compare as tuples do |
| `divmod(a, b)`, `max(a, b, c)`, `min(xs, default=0)`, `dict(pairs)`, `(x * 2 for x in xs)` | helpers, and a list |
| `import sys`, `import os`, `import time`, `import heapq`, `import bisect`, `from collections import deque` | dropped |

## Call lines

In Ahsare a line that is only a value shows it, and a line that only calls a function that returns a value shows what it returns. In Python a call line never prints. A session that writes

```python
def add(items, x):
    items.append(x)
    return len(items)

add(xs, 3)
```

got a stray `1` in its output, with no error to explain it. A line that only calls a function **declared with `def`** now shows nothing, and neither does a line that only calls one of this round's spellings (`d.setdefault(k, 0)`, `heapq.heappop(h)`, `f.write(..)`). A line that only calls an `fn` function shows the value as before. `def` came in the twenty-first round, which no release holds, so no released program reads differently.

## The rule that keeps old programs as they are

Only a program that stopped with an error reads differently.

- A function or a method the program declares (`open`, `exit`, `ord`, `input`, a model's `write` or `add`) keeps the program's meaning, and so does a variable named `sys`, `os`, `with` or `finally`.
- `xs.pop(i)` is the list's method wherever it was one. It is the map's only when it has two arguments, when the key is a text written out, or when the name it stands on is given a map and nothing else in the program (`stock = {}`).
- `a % b` is a format only when a text is written on its left.
- `ahsare run file.ahs extra` was "unexpected argument"; a word after the file is now the program's argument. An unknown option (`--verbose`) is still refused; after `--` everything is the program's.

Old build against this one, interpreter, plain error reports: 93 programs of the repository, 2000 random programs: 0 different. Of 3708 edge programs 5 differ, and each was an error that now has a meaning: `min(v, 1, 2)` with three values, `v.pop(",")` on a map, `v.pop(w, w)`.

## What a run for someone else does not get

The capability rule is unchanged where it was written: a function that calls `file_read` or `file_write` says `uses FS`, and so do its callers. A function that opens a file the way Python does says so nowhere, so `uses FS` is given to it and to its callers by the pass that reads the spelling; a model's hand does not write `uses FS` after `def load(path)`, and the error cost a round.

What protects a run is not that declaration but the run itself, and that is unchanged:

- A run with tools, the gateway and `--sandbox` have no file access. The read behind `open(path)`, the write behind `f.write`, and `os.path.exists` go through the same check as `file_read` and are refused with the same message.
- The command line and standard input belong to whoever started the run. Only a plain `ahsare run` gives them to the program (`ahsare_lang::set_program_args`). In a tool run `sys.argv` is empty and `input()` is an error ("this run has no standard input"); the pipe a gateway script runs on is never read by the script.
- The browser build has neither files nor input, as before.

## How

- `pyrt.rs` (new): nine internal functions the interpreter runs itself: write without ending the line, the error stream, the arguments, ending the run, standard input, adding to a file, whether a path exists, `ord` / `chr`, the clock. The printed lines stay a list of lines; one flag says the last line is open, and `print` asks it in a cold path. `ProgramRun` has two new fields, `exit_status` and `unfinished_line`.
- `habits.rs`: `sys.` / `os.` / `time.` / `heapq.` / `bisect.` names become the functions that stand for them, and their import lines are dropped.
- `parser.rs`: `with`, `finally`, `print(end=, file=)`, `.format(..)`, a comprehension in round brackets. Each in a function of its own that is not inlined.
- `habit_calls.rs` and `habit_prelude.txt` (new): the methods and calls above as calls of helpers written in Ahsare, which are read only by a program that uses one. A helper may call another. This pass also gives `uses FS` where a file is opened and makes the call lines above quiet.

**Engines.** Everything that is a helper written in Ahsare runs in every engine: the interpreter, its machine code, both C paths, the browser build (`setdefault`, sets, `%`, `.format`, `heapq`, the text checks; a test builds them under sanitizers and compares). What reaches outside the program (`open`, `sys.argv`, `input`, `sys.exit`, `print(end=)`, `ord`, `chr`) is the interpreter's: `ahsare build` refuses such a program by name, so `ahsare run` answers from the interpreter with no second process.

## Measurements

**Habit programs** (`bench/habits`): the suite grew from 110 to 174. The 64 new programs were written before any of this round was built: 27 about files, the command line and standard input, the rest about what the 21 stopped programs and the last trial's sessions reached for (maps, sets, formats, `class`, a function as a value, a nested `def`, tuple keys). `run.py` now runs every program in an empty folder with a fixed standard input, gives three arguments to a program that reads `sys.argv`, and compares the exit status too.

| build | same as Python | prints something else | stops with an error |
| --- | --- | --- | --- |
| `main` before | 94 | 8 | 72 |
| this round | 144 | 8 | 22 |

Of the first 110 alone: 89 before, 94 now; of the 64 new ones: 5 before, 50 now. The eight that print something else are differences Ahsare keeps (Int division, the sign of a remainder, the value of `or`, single quotes, the spacing of `json.dumps`, rounding of `{:.1f}` at a half, a list reached through a second name). The 22 that stop: `class` (6), a function as a value (5), a nested `def` (2), `*args` (2), Int or tuple map keys (2), `\|` on dicts and sets (2), `defaultdict`, `Counter`, `re`.

**Programs models wrote.** The set was put together again from the earlier trials' Python arms and the benchmarks: 30 programs (6 + 6 with hidden cases, 7 tool scripts, 11 loop twins). 10 ran unchanged before, 11 do now, with every hidden case. The first lines no longer stop them; what does, by program: a nested `def` (3), `class` (2), a tuple as a map key, `fractions`, a slice that is assigned, `a or []` used as a value, `threading`, a tuple unpacked inside `enumerate`, the `desk` module of the tool scripts (7), and one that runs to the end with other output because it changes the elements of a list through the loop variable.

## Not done

- A function as a value, a nested `def`, `class`: the next round.
- A sandboxed run that is given some files and no others; `open(path, "rb")`, `seek`, a file read while it is written.
- `defaultdict`, `Counter`, `re`, `*args`, `\|` on dicts and sets, Int and tuple map keys.
- The differences no error reports: `7 / 2`, `-7 % 3`, `a or b`, `row = grid[1]` being a value of its own. A warning of `ahsare check` for each is still open.
