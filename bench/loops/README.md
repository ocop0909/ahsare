# Loop speed

Eleven small programs that spend their time in loops, calls and list, map and record access, each with a Python twin that prints the same. They exist to answer one question with numbers: how far is the interpreter from CPython on ordinary loop-heavy code, and what did a change move? See [docs/DESIGN_V6.md](../../docs/DESIGN_V6.md) for the change the table below measures.

```text
python3 bench/loops/time.py --check target/release/ahsare          # every program prints what its Python twin prints
python3 bench/loops/time.py OLD_AHSARE NEW_AHSARE 5 --json out.json  # the table below
```

Median wall time of five runs, one after another on the same Linux x86-64 machine (4 cores, nothing else running), release builds, CPython 3.13. "Before" is main at `ea57389`; "After" is this change. All three print the same in every run.

| Program | What it does | Before | After | Python | Speed-up | After / Python |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: |
| `bubble` | bubble sort of 2000 numbers by index | 1.31 s | 0.72 s | 0.24 s | 1.82x | 3.0x |
| `calls` | a small helper called 1000000 times | 0.76 s | 0.45 s | 0.15 s | 1.66x | 3.1x |
| `collatz` | a `while` with a branch, 100000 starts | 3.39 s | 2.24 s | 1.09 s | 1.51x | 2.1x |
| `fib` | `fib(30)`, 1664079 recursive calls | 1.16 s | 0.56 s | 0.08 s | 2.07x | 6.6x |
| `mandel` | Float arithmetic on a 200 x 200 grid | 0.64 s | 0.30 s | 0.15 s | 2.15x | 1.9x |
| `matmul` | product of two 120 x 120 lists of lists | 0.81 s | 0.44 s | 0.16 s | 1.84x | 2.7x |
| `records` | 2000 records changed 300 times through a helper | 0.72 s | 0.31 s | 0.07 s | 2.34x | 4.3x |
| `sieve` | primes below 3000000, list writes | 2.72 s | 2.02 s | 0.63 s | 1.35x | 3.2x |
| `strings` | 200000 lines built, split and summed | 0.26 s | 0.18 s | 0.11 s | 1.45x | 1.6x |
| `sumloop` | Int arithmetic, 4000000 inner passes | 0.95 s | 0.54 s | 0.32 s | 1.74x | 1.7x |
| `wordcount` | 500000 words counted in a map | 0.57 s | 0.36 s | 0.11 s | 1.60x | 3.3x |

Read plainly: every program got faster, by 1.35 to 2.3 times, and every program is still slower than Python, by 1.6 to 6.6 times (it was 2.4 to 13.7 times). Calls are the weakest point (`fib`, `records`, `calls`). The times include starting the program, which is a few milliseconds for both.
