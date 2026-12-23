# Ahsare 0.4: the scripts an agent writes every day

> **Türkçe özet:** Bir yapay zekânın gün içinde yazdığı betiklerin çoğu hesap değil, iş betiğidir: klasör gezer, JSON ve CSV okur, başka bir program çalıştırır, tarih hesaplar, komut satırı seçenekleri alır. Bu işlerden 55 küçük Python betiği yazıldı ve çıktısı, bitiş durumu ve bıraktığı dosyalar Python'unkiyle bayt bayt karşılaştırıldı: ana kodda 4'ü aynıydı, şimdi 47'si.
> - **Kitaplık.** `os`, `pathlib`, `glob`, `shutil`, `tempfile`, `subprocess`, `csv`, `argparse`, `datetime`, `itertools`, `random` (aynı tohumla Python'un sayıları), `hashlib`, `base64`, `urllib.parse`, `textwrap`, `statistics`, `enum`, `namedtuple`, `json.dumps(indent=..)` ve benzerleri. Kurulacak bir şey yok; bir modülü anmayan program hiçbir şey ödemez.
> - **Komut satırı.** `ahsare -c "..."`, `ahsare - <<'EOF'`, `ahsare dosya.py`; `ahsare py ..` aynısını Python kurallarıyla yapar.
> - **Dil.** `yield`, `with` ile sınıf, `@property`, `@staticmethod`, `@classmethod`, `__add__`, `__lt__`, `__getitem__`, `__iter__`, döngünün `else` bölümü, `{**a, ..}`, `[*xs, ..]`, `f"{n:,}"`.
> - **Sessiz hatalar.** Deneme sırasında hata vermeden yanlış sonuç veren altı yer bulundu ve düzeltildi; en önemlisi `b = a`, sonra `a = f(a)` satırının `b`'yi de değiştirmesiydi.
> - **Sınır.** Demetler ve kümeler liste gibi yazılır (`[1, 2]`), tamsayılar 64 bittir, üreteç baştan sona hesaplanır, `sqlite3` ve ağ yoktur.

First released in 0.4.0-alpha.10.

## Why

The rounds before this one measured loops and small habits. An agent at work mostly writes something else: a script that walks a folder, reads JSON or CSV, runs another program, works out a date, takes options, and is run once from a heredoc. Twenty-two such scripts, written before anything here was built, gave this on `main` (0d8d60c): 2 ran. `import os.path`, `import csv`, `import subprocess`, `import argparse`, `from pathlib import Path` each stopped at the import, and there was no `-c` and no way to run a program from standard input.

## The library

A module is a text in the language itself (`pylib.py`, about 2,000 lines) over two internal functions in `pysys.rs`: one for what reaches outside (files, other programs, the environment), one for what works on values (digests, CSV fields, dates, random numbers). A program that names no such module is not read twice and pays nothing. For one that does, only the functions it reaches are added, so `from pathlib import Path` costs about 4 ms.

| Module | What is there |
| --- | --- |
| `os`, `os.path` | `walk`, `listdir`, `makedirs`, `remove`, `rename`, `stat`, `environ`, `getenv`, `getcwd`, `system`, .. and the path functions |
| `pathlib` | `Path` with `/`, `read_text`, `write_text`, `glob`, `rglob`, `iterdir`, `mkdir`, `exists`, `name`, `stem`, `suffix`, `parent`, `relative_to`, `with_suffix`, `resolve`, .. |
| `glob`, `fnmatch`, `shutil`, `tempfile` | `glob(.., recursive=True)`, `copy`, `copytree`, `move`, `rmtree`, `which`, `TemporaryDirectory`, `mkdtemp` |
| `subprocess`, `shlex` | `run`, `check_output`, `check_call`, `call`, `CalledProcessError`, `TimeoutExpired`, `quote`, `split` |
| `csv`, `json`, `io` | `reader`, `writer`, `DictReader`, `DictWriter`; `dumps` / `dump` with `indent`, `sort_keys`, `ensure_ascii`, `separators`; `StringIO` to read from |
| `argparse` | positional arguments, options, `nargs`, `choices`, `type`, `action`, `required`, `--help`, Python's messages and status 2. No subcommands |
| `datetime`, `time` | `date`, `datetime`, `timedelta`, `timezone.utc`, `strftime`, `strptime`, `isoformat`, arithmetic and comparison; `sleep`, `strftime` |
| `itertools`, `functools`, `operator`, `collections` | the finite ones; `reduce`, `partial`; `itemgetter`; `namedtuple` |
| `decimal` | `Decimal`, `quantize`, the eight ways of rounding, `getcontext`, `localcontext`; no NaN and no Infinity ([V96](DESIGN_V96.md)) |
| `random` | the Mersenne Twister of CPython: the same seed gives the same `random`, `randint`, `choice`, `choices`, `sample`, `shuffle`, `gauss` |
| `hashlib`, `base64`, `urllib.parse`, `string`, `textwrap`, `statistics`, `math`, `copy`, `enum`, `platform` | the everyday names |

A name a module lacks is an error before the program runs, and the error lists what the module has.

**Paths and dates are texts.** `Path("a") / "b.txt"` is the text `a/b.txt`, a date is `2026-03-01`, a datetime `2026-03-01 10:30:00`. That is what Python prints for them, texts sort and compare in the same order, and they go into maps, JSON and other functions as they are. Printed inside a list they show as texts (`['a.txt']`), where Python writes `[PosixPath('a.txt')]`.

**What a run for someone else gets: nothing.** A tool run, the gateway, `--sandbox` and the browser refuse every operation of the first function (files, programs, environment) with the message `file_read` gives there. Output of `subprocess.run` that is not captured is written where `print` writes, so lines keep their order.

## On the command line

| Command | Reads |
| --- | --- |
| `ahsare -c "print(1 + 1)" [arguments]` | the text given, by Ahsare's rules |
| `ahsare - [arguments]` | the program on standard input |
| `ahsare file.py [arguments]`, `ahsare file.ahs` | the file, as `ahsare run` does |
| `ahsare py -c ".."`, `ahsare py -`, `ahsare py file` | the same by Python's rules, whatever the file is called |

## The language

- `yield` and `yield from`: the function gives the list of what it yields. A generator that never ends, or that prints between its values, would show the difference and is refused with a message that says so.
- `with` over a class with `__enter__` and `__exit__`. Before, the two methods were skipped **without a word**. An `__exit__` that returns `True` does not swallow the error.
- `@property`, `@staticmethod`, `@classmethod`, `Name.CONSTANT`, and the operators `+ - * / // % == < <= > >=`, unary `-`, `len`, `[]`, `[] =`, iteration.
- `class Refused(Exception)` with an `__init__`: its message and its attributes (`e.code`). Before, the first argument was taken as the message.
- `else` after a loop, `{**a, "k": v}`, `[*xs, 1]`, `f"{n:,}"`, `{x:.1%}`, `{n=}`, `{s!r}`, `type(x).__name__`, `type(x) == int`, `m[1]` of a match, one-line `with` and `if ..: raise ..`.

## Wrong without an error

Trying the scripts showed places where a `.py` file gave another result than Python and said nothing. Each is a test in `v64_tests.rs`.

1. `b = a`, then `a = f(a)`: `b` got the new value too, and in `v = x`, `if ..: v = f(x)`, `return v` the new value was lost. The write-back of docs/DESIGN_V28.md ran after the name had its new value. Now the value is worked out first, the object both names held is put back, and the name gets the new value last.
2. `a = b = []`, `a.append(1)`: `b` stayed empty.
3. `out.append(cur)`, then `cur.append(x)`: the element in `out` stayed as it was; the same for `d = {"k": a}` and `pair = [a, b]`. A name put into a container now stands for the element it became, also after another key is set and after a second name for it is given another value.
4. `m = s // 60 if s is not None else 0`: everything from `//` on was read as a comment. In a file read by Python's rules `//` is always the division.
5. `cart.add(a).add(b)` with `return self`: the second call changed a copy.
6. A dataclass was printed with its fields in the order of the alphabet.

(Since docs/DESIGN_V69.md such a name *is* the object, and the rules of points 1 to 3 and 5 are gone.) How far the rules went: `bench/everyday/alias_fuzz.py` makes programs of three to nine random lines over four names and a map that mostly stand for one list. Of 1,500 such programs `main` printed something else than Python in 769, now it is 231. Programs people write are far tamer, but the number says plainly that an object with several names is followed by rules here, not by identity: when a list has three or more names and places at once, look at the result.

## Measured

`bench/everyday`: 55 scripts, 40 of everyday work and 15 that go to the edges of the modules, each run in a folder of its own and compared with CPython 3.12 byte for byte: output, exit status and the files left behind.

| build | the same as Python | prints something else | stops with an error |
| --- | ---: | ---: | ---: |
| `main` before | 4 | 2 | 49 |
| now | 47 | 3 | 5 |

The three that print something else show a tuple or a set as a list. The five that stop: `itertools.count`, a generator without an end, `sqlite3`, an integer beyond 64 bits, and `2 ** -1`.

The scripts were written by one model that also wrote the library, and the library was finished against them, so 47 of 55 says how much of this set is covered, not how a new script will do.

Start to end, median of 25 runs, on one Linux x86-64 machine with 4 cores: counting lines under a folder with `pathlib` 15 ms (CPython 3.12: 28), a script with `argparse` 23 ms (30), `-c 1+1` 4 ms (15).

## Checked

- Every other `.py` and `.ahs` program of the repository's benchmarks and examples (400): the same output as before in 398; the two others stopped with an error before (`f"{x:g}"`, `json.dumps(.., separators=..)`) and now print what Python prints.
- `bench/habits`: 191 of 192 the same as Python, as before.
- The workspace tests, with 25 new ones in `v64_tests.rs`.

## Not there

Tuples and sets that print as Python prints them; integers beyond 64 bits; lazy generators, `itertools.count` and `cycle`; `sqlite3`; the network; bytes that are not UTF-8 text (`open(p, "rb")` reads text; `hashlib.sha256(path.read_bytes())` does read any file); `argparse` subcommands; methods in an `Enum`. A program that uses the library is run by the interpreter: `ahsare build` refuses it by name.
