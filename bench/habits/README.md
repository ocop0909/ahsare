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
| twenty-fourth round (`habits-new.json`; [docs/DESIGN_V24.md](../../docs/DESIGN_V24.md)) | 156 | 8 | 10 |

The eight that print something else are differences Ahsare keeps (Int division, the sign of
a remainder, the value of `and` / `or`, escapes in single quotes, the spacing of
`json.dumps`, the rounding of `{:.1f}` at a half, a list reached through a second name);
they are in the suite on purpose. The 10 that stop name what is not taken: `*args` (2), Int
and tuple map keys (2), `|` on dicts and sets (2), `nonlocal`, `defaultdict`, `Counter`,
`re`.

The programs are a list of habits, not a sample of what models write; the design notes also
give the count for whole programs that models wrote.
