# Loop speed

Eleven small programs that spend their time in loops, calls and list, map and record access, each with a Python twin that prints the same. They exist to answer one question with numbers: how far is the interpreter from CPython on ordinary loop-heavy code, and what did a change move? The table below measures the seventh round, [docs/DESIGN_V7.md](../../docs/DESIGN_V7.md), which resolves names before a program runs; [docs/DESIGN_V6.md](../../docs/DESIGN_V6.md) has the table of the round before it.

```text
python3 bench/loops/time.py --check target/release/ahsare          # every program prints what its Python twin prints
python3 bench/loops/time.py OLD_AHSARE NEW_AHSARE 5 --json out.json  # one pass of the table below
```

Median wall time of fifteen runs (three passes of five), one after another on the same Linux x86-64 machine (4 cores, nothing else running), release builds, CPython 3.13. "Before" is main at `aaa7ef0`, the sixth round; "After" is the seventh. All three print the same in every run.

| Program | What it does | Before | After | Python | Speed-up | After / Python |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: |
| `bubble` | bubble sort of 2000 numbers by index | 1.17 s | 0.32 s | 0.39 s | 3.71x | 0.8x |
| `calls` | a small helper called 1000000 times | 0.74 s | 0.20 s | 0.23 s | 3.78x | 0.9x |
| `collatz` | a `while` with a branch, 100000 starts | 3.58 s | 1.08 s | 1.74 s | 3.33x | 0.6x |
| `fib` | `fib(30)`, 1664079 recursive calls | 0.96 s | 0.23 s | 0.15 s | 4.10x | 1.5x |
| `mandel` | Float arithmetic on a 200 x 200 grid | 0.52 s | 0.26 s | 0.27 s | 1.98x | 1.0x |
| `matmul` | product of two 120 x 120 lists of lists | 0.76 s | 0.28 s | 0.31 s | 2.76x | 0.9x |
| `records` | 2000 records changed 300 times through a helper | 0.52 s | 0.28 s | 0.13 s | 1.88x | 2.2x |
| `sieve` | primes below 3000000, list writes | 3.09 s | 1.06 s | 1.18 s | 2.92x | 0.9x |
| `strings` | 200000 lines built, split and summed | 0.37 s | 0.23 s | 0.20 s | 1.62x | 1.1x |
| `sumloop` | Int arithmetic, 4000000 inner passes | 0.96 s | 0.30 s | 0.73 s | 3.25x | 0.4x |
| `wordcount` | 500000 words counted in a map | 0.74 s | 0.35 s | 0.27 s | 2.10x | 1.3x |

Read plainly: every program got faster, by 1.6 to 4.1 times. Seven of the eleven now take Python's time or less (0.4 to 1.0 times); four are still slower, by 1.1 to 2.2 times: `fib` (recursive calls), `records`, `wordcount` and `strings`. Before this round all eleven were slower, by 1.3 to 6.3 times on this machine. The machine is shared and Python's own times moved by up to a third between passes, so read the last column to one place: by the best run instead of the median, `matmul` and `sieve` are level with Python and the four slow ones are 1.2 to 2.4 times slower. The times include starting the program, which is a few milliseconds for Ahsare and about 20 for Python.
