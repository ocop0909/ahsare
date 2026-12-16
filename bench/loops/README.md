# Loop speed

Eleven small programs that spend their time in loops, calls and list, map and record access, each with a Python twin that prints the same. They exist to answer one question with numbers: how far is the interpreter from CPython on ordinary loop-heavy code, and what did a change move? The table below measures the eighth round, [docs/DESIGN_V8.md](../../docs/DESIGN_V8.md), which runs function bodies and loops as instruction lists and keeps record fields by number; [docs/DESIGN_V7.md](../../docs/DESIGN_V7.md) and [docs/DESIGN_V6.md](../../docs/DESIGN_V6.md) have the tables of the rounds before it.

```text
python3 bench/loops/time.py --check target/release/ahsare          # every program prints what its Python twin prints
python3 bench/loops/time.py OLD_AHSARE NEW_AHSARE 5 --json out.json  # one pass of the table below
```

Median wall time of fifteen runs (three passes of five), one after another on the same Linux x86-64 machine (4 cores, nothing else running), release builds, CPython 3.13. "Before" is main at `daf84d2`, the seventh round; "After" is the eighth. All three print the same in every run. The machine is not the one of the seventh round's table (it is about one and a half times faster), so compare within this table, not across rounds.

| Program | What it does | Before | After | Python | Speed-up | After / Python |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: |
| `bubble` | bubble sort of 2000 numbers by index | 0.21 s | 0.15 s | 0.25 s | 1.36x | 0.6x |
| `calls` | a small helper called 1000000 times | 0.13 s | 0.10 s | 0.16 s | 1.35x | 0.6x |
| `collatz` | a `while` with a branch, 100000 starts | 0.73 s | 0.45 s | 1.20 s | 1.60x | 0.4x |
| `fib` | `fib(30)`, 1664079 recursive calls | 0.16 s | 0.10 s | 0.09 s | 1.68x | 1.1x |
| `mandel` | Float arithmetic on a 200 x 200 grid | 0.18 s | 0.16 s | 0.17 s | 1.12x | 0.9x |
| `matmul` | product of two 120 x 120 lists of lists | 0.17 s | 0.10 s | 0.22 s | 1.70x | 0.4x |
| `records` | 2000 records changed 300 times through a helper | 0.18 s | 0.07 s | 0.08 s | 2.68x | 0.9x |
| `sieve` | primes below 3000000, list writes | 0.91 s | 0.75 s | 0.79 s | 1.20x | 1.0x |
| `strings` | 200000 lines built, split and summed | 0.13 s | 0.11 s | 0.11 s | 1.15x | 1.0x |
| `sumloop` | Int arithmetic, 4000000 inner passes | 0.17 s | 0.15 s | 0.34 s | 1.15x | 0.4x |
| `wordcount` | 500000 words counted in a map | 0.23 s | 0.08 s | 0.14 s | 2.73x | 0.6x |

Read plainly: every program got faster, by 1.1 to 2.7 times, and none got slower. The four that the seventh round left slower than Python moved like this: `records` and `wordcount` 2.7 times faster and now ahead of Python (0.9 and 0.6 times its time); `fib` 1.7 times faster and level with it (1.1 times by the median, 1.0 by the best run); `strings` 1.15 times faster and level with it (1.0). The machine is shared and single runs moved by up to a half between passes, so read the last column to one place. The times include starting the program, which is a few milliseconds for Ahsare and about 20 for Python.

## From 0.4.0-alpha.7 to 0.4.0-alpha.8

The tables of the rounds each compare one step with the step before it, on different machines. This one compares two releases on one machine: the published `0.4.0-alpha.7` Linux file (`ahsare 0.4.0-alpha.7 (commit ce81fc010fed)`, downloaded from its release page, checksum verified) against a release build of main at `cda66ac`, which has the interpreter of `0.4.0-alpha.8`, and CPython 3.13. Median wall time of fifteen runs (three passes of five), one after another on one Linux x86-64 machine with 4 cores. Every single time is in [alpha7-to-alpha8.json](alpha7-to-alpha8.json).

| Program | 0.4.0-alpha.7 | 0.4.0-alpha.8 | Python | Speed-up | 0.4.0-alpha.8 / Python |
| :--- | ---: | ---: | ---: | ---: | ---: |
| `bubble` | 1.63 s | 0.15 s | 0.32 s | 10.9x | 0.5x |
| `calls` | 0.87 s | 0.11 s | 0.19 s | 7.9x | 0.6x |
| `collatz` | 3.84 s | 0.55 s | 1.46 s | 6.9x | 0.4x |
| `fib` | 1.50 s | 0.11 s | 0.12 s | 13.4x | 1.0x |
| `mandel` | 0.73 s | 0.21 s | 0.21 s | 3.4x | 1.0x |
| `matmul` | 1.14 s | 0.12 s | 0.21 s | 9.6x | 0.6x |
| `strings` | 0.31 s | 0.14 s | 0.14 s | 2.2x | 1.0x |
| `sumloop` | 1.21 s | 0.20 s | 0.44 s | 6.0x | 0.5x |
| `wordcount` | 0.75 s | 0.10 s | 0.14 s | 7.5x | 0.7x |

How to read it:

- **Nine programs, not eleven.** `records` and `sieve` do not run on `0.4.0-alpha.7` as they are written: `records` changes a record through a helper, which changed a copy there, and `sieve` builds three million elements, over the old limit of one million. They were left out instead of being rewritten.
- **The two builds are not built the same way.** The `0.4.0-alpha.7` file is the published one, linked for glibc 2.17; the other is a plain `cargo build --release` on the measuring machine. Both are optimised builds of the same crates, and the published `0.4.0-alpha.8` file was not measured here.
- **The machine was shared.** Medians moved by up to a half between passes; read the last column to one place.

