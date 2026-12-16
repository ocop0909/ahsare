# Loop speed

Eleven small programs that spend their time in loops, calls and list, map and record access, each with a Python twin that prints the same. They exist to answer one question with numbers: how far is the interpreter from CPython on ordinary loop-heavy code, and what did a change move? The table below measures the ninth round, [docs/DESIGN_V9.md](../../docs/DESIGN_V9.md), which keeps numbers outside their boxed value between a read and a store and carries small literals inside an instruction; [docs/DESIGN_V8.md](../../docs/DESIGN_V8.md), [docs/DESIGN_V7.md](../../docs/DESIGN_V7.md) and [docs/DESIGN_V6.md](../../docs/DESIGN_V6.md) have the tables of the rounds before it.

```text
python3 bench/loops/time.py --check target/release/ahsare          # every program prints what its Python twin prints
python3 bench/loops/time.py OLD_AHSARE NEW_AHSARE 5 --json out.json  # one pass of the table below
```

Median wall time of fifteen runs (three passes of five), one after another on the same Linux x86-64 machine (4 cores), release builds, CPython 3.13.18. "Before" is main at `d785646`, the interpreter of `0.4.0-alpha.8`; "After" is the ninth round. All three print the same in every run. The machine is not the one of the earlier rounds' tables, so compare within this table, not across rounds.

| Program | What it does | Before | After | Python | Speed-up | After / Python |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: |
| `bubble` | bubble sort of 2000 numbers by index | 117 ms | 96 ms | 238 ms | 1.22x | 0.40x |
| `calls` | a small helper called 1000000 times | 86 ms | 59 ms | 152 ms | 1.45x | 0.39x |
| `collatz` | a `while` with a branch, 100000 starts | 427 ms | 287 ms | 1054 ms | 1.49x | 0.27x |
| `fib` | `fib(30)`, 1664079 recursive calls | 85 ms | 65 ms | 87 ms | 1.31x | 0.74x |
| `mandel` | Float arithmetic on a 200 x 200 grid | 155 ms | 64 ms | 158 ms | 2.43x | 0.40x |
| `matmul` | product of two 120 x 120 lists of lists | 94 ms | 63 ms | 174 ms | 1.49x | 0.36x |
| `records` | 2000 records changed 300 times through a helper | 63 ms | 55 ms | 70 ms | 1.14x | 0.79x |
| `sieve` | primes below 3000000, list writes | 623 ms | 431 ms | 664 ms | 1.44x | 0.65x |
| `strings` | 200000 lines built, split and summed | 103 ms | 72 ms | 108 ms | 1.42x | 0.67x |
| `sumloop` | Int arithmetic, 4000000 inner passes | 145 ms | 91 ms | 324 ms | 1.60x | 0.28x |
| `wordcount` | 500000 words counted in a map | 77 ms | 68 ms | 106 ms | 1.13x | 0.64x |

Read plainly: every program got faster, by 1.13 to 2.4 times, and none got slower. All eleven are now at 0.79 of Python's time or less. The four that the eighth round left level with Python moved like this: `mandel` 2.4 times faster (0.40 of Python's time), `sieve` 1.44 times (0.65), `strings` 1.42 times (0.67), `fib` 1.31 times (0.74). `records` and `wordcount` moved least, 1.14 and 1.13 times. By the best run of the fifteen instead of the median, the last column is within 0.03 of the table for every program. The times include starting the program, which is a few milliseconds for Ahsare and about 13 for Python.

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

