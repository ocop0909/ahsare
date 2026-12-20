# Habit programs

174 small Python programs in `programs/`, one habit of Python writing each (`def`, `None`,
an f-string, a default argument, `sorted(.., key=lambda ..)`, `x // 2`, `with open(..)`,
`sys.argv`, `d.setdefault(k, [])`, ...). `run.py` runs every one with `python3` and,
unchanged, with `ahsare run`, each in an empty folder with the same text on standard input
(a program that reads `sys.argv` gets the same three arguments), and compares the exit
status and what they print after `True`/`true`, `None`/`()`, quotes and `2.0`/`2` are made
alike ([docs/DESIGN_V21.md](../../docs/DESIGN_V21.md),
[docs/DESIGN_V22.md](../../docs/DESIGN_V22.md)).

```sh
python3 bench/habits/run.py target/release/ahsare bench/habits/habits-new.json
```

The first 110 programs (twenty-first round):

| build | same as Python | prints something else | stops with an error |
| --- | --- | --- | --- |
| `main` before the twenty-first round | 27 | 5 | 78 |
| twenty-first round | 89 | 6 | 15 |

All 174 (64 were added for the twenty-second round, before any of it was built: files, the
command line and standard input, maps, sets, formats, `class`, a function as a value, a
nested `def`, tuple keys):

| build | same as Python | prints something else | stops with an error |
| --- | --- | --- | --- |
| `main` before the twenty-second round | 94 | 8 | 72 |
| twenty-second round | 144 | 8 | 22 |
| twenty-fourth round ([docs/DESIGN_V24.md](../../docs/DESIGN_V24.md)) | 156 | 8 | 10 |
| twenty-fifth round, a `.py` file read by Python's rules ([docs/DESIGN_V25.md](../../docs/DESIGN_V25.md)) | 162 | 2 | 10 |
| twenty-sixth round, kinds of error, 178 programs ([docs/DESIGN_V26.md](../../docs/DESIGN_V26.md)) | 166 | 2 | 10 |
| twenty-eighth round, two names for one object, 181 programs ([docs/DESIGN_V28.md](../../docs/DESIGN_V28.md)) | 170 | 1 | 10 |
| thirtieth round, number and tuple keys, `defaultdict`, `Counter`, 184 programs ([docs/DESIGN_V30.md](../../docs/DESIGN_V30.md)) | 177 | 1 | 6 |
| thirty-first round, maps walked in insertion order in a `.py` file, 186 programs ([docs/DESIGN_V31.md](../../docs/DESIGN_V31.md)) | 179 | 1 | 6 |
| thirty-third round, set and bit operators, `*args`, `nonlocal`, slice assignment, 189 programs ([docs/DESIGN_V33.md](../../docs/DESIGN_V33.md)) | 187 | 1 | 1 |
| thirty-fourth round, decorators and `re`, 192 programs (`habits-new.json`; [docs/DESIGN_V34.md](../../docs/DESIGN_V34.md)) | 191 | 1 | 0 |

One still prints something else: `{:.1f}` rounds the written decimal at a half; it is in
the suite on purpose. The 10 that stop name what is not taken: `*args` (2), Int
and tuple map keys (2), `|` on dicts and sets (2), `nonlocal`, `defaultdict`, `Counter`,
`re`.

The programs are a list of habits, not a sample of what models write; the design notes also
give the count for whole programs that models wrote.
