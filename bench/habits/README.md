# Habit programs

110 small Python programs in `programs/`, one habit of Python writing each (`def`, `None`,
an f-string, a default argument, `sorted(.., key=lambda ..)`, `x // 2`, ...). `run.py` runs
every one with `python3` and, unchanged, with `ahsare run`, and compares what they print
after `True`/`true`, `None`/`()`, quotes and `2.0`/`2` are made alike
([docs/DESIGN_V21.md](../../docs/DESIGN_V21.md)).

```sh
python3 bench/habits/run.py target/release/ahsare bench/habits/habits-new.json
```

| build | same as Python | prints something else | stops with an error |
| --- | --- | --- | --- |
| `main` before the twenty-first round (`habits-main.json`) | 27 | 5 | 78 |
| twenty-first round (`habits-new.json`) | 89 | 6 | 15 |

The six that print something else are differences Ahsare keeps (Int division, the sign of a
remainder, the value of `and` / `or`, escapes in single quotes, the spacing of
`json.dumps`); they are in the suite on purpose. The fifteen that stop name what is not
taken: `class`, a function as a value, `*args`, `try`/`finally`, `collections`, Int map
keys, `print(end=)`, `ord`, a set's `.add`, `setdefault`, `%` formatting, `d1 | d2`.

The programs are a list of habits written for this round, not a sample of what models
write; the design note also gives the count for 31 whole programs that models wrote.
