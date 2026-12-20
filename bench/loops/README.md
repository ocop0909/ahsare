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

## Machine code without a C compiler (eighteenth round)

Since the eighteenth round the interpreter turns loops and functions that run often into machine code by itself ([docs/DESIGN_V18.md](../../docs/DESIGN_V18.md)); `time.py` measures that path, because it sets `AHSARE_NATIVE=0` and no C build takes part. Median wall time of thirty runs (two passes of fifteen), one after another on the same Linux x86-64 machine, release builds made on that machine, CPython 3.13.18. "Before" is main at `3c0bdf2`. The last column is the program built through clang as the twelfth round measured it, for scale. Every single time is in `machine-code.json`.

| Program | What it does | Before | After | Python | Speed-up | After / Python | Built with clang |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: |
| `bubble` | bubble sort of 2000 numbers by index | 115 ms | 23 ms | 290 ms | 5.1x | 0.08x | 15 ms |
| `calls` | a small helper called 1000000 times | 73 ms | 17 ms | 193 ms | 4.2x | 0.09x | 6 ms |
| `collatz` | a `while` with a branch, 100000 starts | 367 ms | 52 ms | 1419 ms | 7.0x | 0.04x | 24 ms |
| `fib` | `fib(30)`, 1664079 recursive calls | 82 ms | 24 ms | 123 ms | 3.5x | 0.19x | 10 ms |
| `mandel` | Float arithmetic on a 200 x 200 grid | 90 ms | 15 ms | 228 ms | 5.9x | 0.07x | 4 ms |
| `matmul` | product of two 120 x 120 lists of lists | 81 ms | 23 ms | 240 ms | 3.5x | 0.10x | 11 ms |
| `records` | 2000 records changed 300 times through a helper | 88 ms | 65 ms | 94 ms | 1.4x | 0.69x | 10 ms |
| `sieve` | primes below 3000000, list writes | 533 ms | 314 ms | 881 ms | 1.7x | 0.36x | 113 ms |
| `strings` | 200000 lines built, split and summed | 104 ms | 109 ms | 148 ms | 1.0x | 0.74x | 32 ms |
| `sumloop` | Int arithmetic, 4000000 inner passes | 114 ms | 21 ms | 408 ms | 5.3x | 0.05x | 5 ms |
| `wordcount` | 500000 words counted in a map | 81 ms | 83 ms | 130 ms | 1.0x | 0.64x | 36 ms |

The seven programs whose time is in numbers, calls and index reads got 3.5 to 7 times faster. `strings` and `wordcount` did not move: their work is in the interpreter's text and map code. `AHSARE_JIT=0` gives the "Before" behaviour on the new build.

## Lending calls and lists of plain numbers (nineteenth round)

Two steps on the same path ([docs/DESIGN_V19.md](../../docs/DESIGN_V19.md)), each measured as above with fifteen runs against the main of its day: a call that lends a list item (`move(ps[i])`) is machine code, and a list of Ints, Floats or Bools holds plain numbers (8 bytes an item, 1 for a Bool) instead of 40-byte values. The two programs they were made for:

| Program | Before | After | Python | Speed-up | After / Python | Times in |
| :--- | ---: | ---: | ---: | ---: | ---: | :--- |
| `records` | 48.3 ms | 18.7 ms | 79.1 ms | 2.6x | 0.24x | `lending-calls.json` |
| `sieve` | 283.7 ms | 31.2 ms | 767.6 ms | 9.1x | 0.04x | `plain-lists.json` |

`sieve` also needs 12 MB where it needed 235 MB, and is ahead of the program clang builds from it. `matmul` went from 18.0 to 15.7 ms with the lists; the other eight are where the eighteenth round left them (both files hold all eleven).

A third step made `xs.push(v)`, `grid[i][k] = v` and reads like `dp[i - 1][k]` instructions and machine code. None of the eleven programs here has these in a hot loop, so three programs were written for them in [`bench/fill`](../fill) (`python3 bench/loops/time.py --dir bench/fill OLD NEW 15`):

| Program | What it does | Before | After | Python | Speed-up | After / Python |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: |
| `append` | three lists filled by `push`, 3000000 items | 357.2 ms | 37.7 ms | 367.9 ms | 9.5x | 0.10x |
| `grid` | 40 passes over two 200 x 200 grids | 512.0 ms | 32.0 ms | 367.3 ms | 16.0x | 0.09x |
| `table` | longest common subsequence, a 1501 x 1501 table | 593.9 ms | 48.2 ms | 702.7 ms | 12.3x | 0.07x |

## From 0.4.0-alpha.7 to 0.4.0-alpha.8

The tables of the rounds each compare one step with the step before it, on different machines, and all of them measure builds made on the measuring machine. This one compares the two files people download: the published `0.4.0-alpha.7` Linux file (`ahsare 0.4.0-alpha.7 (commit ce81fc010fed)`) against the published `0.4.0-alpha.8` Linux file (`ahsare 0.4.0-alpha.8 (commit d785646c3a06)`), both downloaded from their release pages with their checksums verified, and CPython 3.13.18. Median wall time of fifteen runs (three passes of five), one after another on one Linux x86-64 machine with 4 cores. Every single time is in [alpha7-to-alpha8-published.json](alpha7-to-alpha8-published.json).

| Program | 0.4.0-alpha.7 | 0.4.0-alpha.8 | Python | Speed-up | 0.4.0-alpha.8 / Python |
| :--- | ---: | ---: | ---: | ---: | ---: |
| `bubble` | 1.52 s | 0.14 s | 0.28 s | 10.6x | 0.5x |
| `calls` | 0.78 s | 0.11 s | 0.17 s | 6.8x | 0.7x |
| `collatz` | 3.47 s | 0.53 s | 1.25 s | 6.6x | 0.4x |
| `fib` | 1.16 s | 0.11 s | 0.10 s | 10.8x | 1.1x |
| `mandel` | 0.64 s | 0.26 s | 0.19 s | 2.5x | 1.4x |
| `matmul` | 0.99 s | 0.11 s | 0.19 s | 9.0x | 0.6x |
| `strings` | 0.28 s | 0.12 s | 0.13 s | 2.3x | 1.0x |
| `sumloop` | 1.04 s | 0.17 s | 0.39 s | 6.1x | 0.4x |
| `wordcount` | 0.65 s | 0.10 s | 0.12 s | 6.8x | 0.8x |

How to read it:

- **Nine programs, not eleven.** `records` and `sieve` do not run on `0.4.0-alpha.7` as they are written: `records` changes a record through a helper, which changed a copy there, and `sieve` builds three million elements, over the old limit of one million. They were left out instead of being rewritten.
- **The machine was shared.** Medians moved by up to a quarter between passes; read the last column to one place.

### The published file against a build made on the measuring machine

The first version of this section, and of the release notes, compared the published `0.4.0-alpha.7` file with a plain `cargo build --release` of main at `cda66ac`, which has the interpreter of `0.4.0-alpha.8`. That build showed `mandel` at Python's time; the published file does not. The runs of that first version are in [alpha7-to-alpha8.json](alpha7-to-alpha8.json). The table below times the two builds of the same interpreter side by side, the same way (fifteen runs, every time in [alpha8-own-build-vs-published.json](alpha8-own-build-vs-published.json)).

| Program | Own build | Published file | Python | Published / own | Published / Python |
| :--- | ---: | ---: | ---: | ---: | ---: |
| `bubble` | 138 ms | 142 ms | 285 ms | 1.02x | 0.50x |
| `calls` | 102 ms | 116 ms | 175 ms | 1.14x | 0.66x |
| `collatz` | 498 ms | 525 ms | 1240 ms | 1.05x | 0.42x |
| `fib` | 104 ms | 109 ms | 103 ms | 1.05x | 1.05x |
| `mandel` | 186 ms | 257 ms | 190 ms | 1.38x | 1.35x |
| `matmul` | 112 ms | 111 ms | 198 ms | 0.99x | 0.56x |
| `records` | 78 ms | 84 ms | 84 ms | 1.08x | 1.00x |
| `sieve` | 740 ms | 853 ms | 756 ms | 1.15x | 1.13x |
| `strings` | 123 ms | 122 ms | 132 ms | 1.00x | 0.93x |
| `sumloop` | 172 ms | 169 ms | 383 ms | 0.98x | 0.44x |
| `wordcount` | 91 ms | 96 ms | 122 ms | 1.06x | 0.79x |

- **Three programs are slower in the published file:** `mandel` 1.38 times, `sieve` 1.15 times, `calls` 1.14 times. The rest are within 8%.
- **The reason is not known.** The published file is built by `scripts/build_linux_release.sh` with cargo-zigbuild against glibc 2.17 and with the compiler of the release job (rustc 1.100.1); the own build is plain `cargo build --release` with rustc 1.97.0. Which of the differences costs the time has not been measured.
- **What follows for the tables above.** Every table of a round in this file and in the design notes measures own builds. The speed-ups between two own builds stand; a number against Python should be measured on the published file, or on a build made the same way, before it is quoted for a release.

## Built programs (`ahsare build`), twelfth round

The tables above time the interpreter. This one times the executables `ahsare build` makes from the same eleven programs, before and after the twelfth round ([docs/DESIGN_V12.md](../../docs/DESIGN_V12.md)), beside the interpreter and CPython 3.13.18. Median wall time of fifteen runs (three passes of five, one after another), whole process, one Linux x86-64 machine with 4 cores, clang 18.1.3, builds made on that machine. "Before" is `ahsare build` of main at `ccefc31`. Every single time is in [native-build.json](native-build.json).

```text
python3 bench/loops/time.py --native OLD_AHSARE NEW_AHSARE 5 --json out.json   # one pass; fails if a binary prints something else than the Python twin
```

| Program | Python | `ahsare run` | `build` before | `build` after | After vs before | After vs Python |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: |
| `bubble` | 302 ms | 124 ms | 3169 ms | 15 ms | 214x | 20x |
| `calls` | 179 ms | 75 ms | 6 ms | 6 ms | same | 28x |
| `collatz` | 1321 ms | 357 ms | 23 ms | 24 ms | same | 56x |
| `fib` | 106 ms | 81 ms | 9 ms | 10 ms | same | 10x |
| `mandel` | 208 ms | 80 ms | 99 ms | 4 ms | 23x | 47x |
| `matmul` | 205 ms | 76 ms | 67 ms | 11 ms | 5.8x | 18x |
| `records` | 91 ms | 63 ms | 52 ms | 10 ms | 5.1x | 8.9x |
| `sieve` | 839 ms | 519 ms | 322 ms | 113 ms | 2.8x | 7.4x |
| `strings` | 136 ms | 90 ms | 66 ms | 32 ms | 2.1x | 4.2x |
| `sumloop` | 406 ms | 125 ms | 5 ms | 5 ms | same | 83x |
| `wordcount` | 132 ms | 83 ms | 2596 ms | 36 ms | 72x | 3.6x |

Read plainly: the four whole-number programs (`calls`, `collatz`, `fib`, `sumloop`) were already compiled to plain C and did not move. The other seven moved by 2.1 to 214 times; the two largest factors are a fault removed (a whole list or map copied on every write), which had left the built program 25 to 31 times behind the interpreter. Every built program is now ahead of Python, by 3.6 times at the least (text and map work) and 83 times at the most. Building takes about 0.7 s per program and is not in these times. These are builds made on the measuring machine, not a published file.

## `ahsare run` from the first run on, fourteenth round

Since the fourteenth round `ahsare run` builds a program that runs for a while in the background, keeps the built program and answers from it on later runs ([docs/DESIGN_V14.md](../../docs/DESIGN_V14.md)). This table times the command as a person meets it: four runs in a row, starting from an empty cache. `time.py` still times the interpreter (it sets `AHSARE_NATIVE=0`).

```text
python3 bench/loops/time_run.py target/release/ahsare 5 --json out.json   # one pass; fails if a run prints something else than the interpreter
```

Same machine as above, median of fifteen repetitions (three passes of five). Between two runs the build that may have started in the background is waited for; that wait is not counted. `time-run.json` holds every single time.

| Program | Python | Interpreter | Run 1 | Run 2 | Run 3 | Kept | Kept vs Python | `build` + built |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `bubble` | 373 ms | 143 ms | 125 ms | 19 ms | 20 ms | 20 ms | 19x | 574 + 15 ms |
| `calls` | 197 ms | 73 ms | 76 ms | 74 ms | 11 ms | 11 ms | 17x | 116 + 7 ms |
| `collatz` | 1452 ms | 403 ms | 242 ms | 29 ms | 31 ms | 28 ms | 51x | 115 + 23 ms |
| `fib` | 114 ms | 95 ms | 86 ms | 92 ms | 15 ms | 15 ms | 7.5x | 109 + 10 ms |
| `mandel` | 270 ms | 98 ms | 96 ms | 84 ms | 9 ms | 9 ms | 31x | 210 + 4 ms |
| `matmul` | 254 ms | 90 ms | 90 ms | 78 ms | 17 ms | 18 ms | 14x | 859 + 14 ms |
| `records` | 92 ms | 69 ms | 76 ms | 71 ms | 14 ms | 15 ms | 6.0x | 800 + 10 ms |
| `sieve` | 910 ms | 562 ms | 563 ms | 126 ms | 128 ms | 141 ms | 6.5x | 393 + 130 ms |
| `strings` | 153 ms | 94 ms | 98 ms | 86 ms | 41 ms | 39 ms | 3.9x | 518 + 31 ms |
| `sumloop` | 419 ms | 119 ms | 121 ms | 10 ms | 10 ms | 10 ms | 42x | 106 + 5 ms |
| `wordcount` | 160 ms | 84 ms | 83 ms | 88 ms | 54 ms | 44 ms | 3.7x | 796 + 36 ms |

Read plainly: run 1 is the interpreter's time (the built program overtook it only on `collatz`). The four programs that pass 100 ms are kept from run 2, the others from run 3. Kept, every program is 3.7 to 51 times ahead of Python and 1.9 to 14 times ahead of the interpreter. The command adds 4 to 11 ms to the built program run by its own name (last column, after the plus sign), and replaces a build step of 0.1 to 0.9 s that nobody has to wait for any more.

## 0.4.0-alpha.9: the file people download

The tables above each measure a build made on the measuring machine. This one measures a Linux file built the way the release workflow builds the published one (`scripts/build_linux_release.sh`, main at `6a2e9ad` with the version change), as the lesson of 0.4.0-alpha.8 asks. `ahsare run` with `AHSARE_NATIVE=0`, so `clang` plays no part: this is the interpreter with its own machine code. CPython 3.13.18. Median wall time of the whole process, 30 runs of Ahsare and 15 of Python (three passes of five, one after another), one Linux x86-64 machine with 4 cores, 20 December 2026. Every single time is in [alpha9-release-file.json](alpha9-release-file.json).

| Program | 0.4.0-alpha.9 | Python | Times faster |
| :--- | ---: | ---: | ---: |
| `bubble` | 24 ms | 332 ms | 14x |
| `calls` | 18 ms | 204 ms | 11x |
| `collatz` | 57 ms | 1484 ms | 26x |
| `fib` | 26 ms | 135 ms | 5.3x |
| `mandel` | 16 ms | 230 ms | 15x |
| `matmul` | 21 ms | 234 ms | 11x |
| `records` | 24 ms | 100 ms | 4.1x |
| `sieve` | 39 ms | 873 ms | 22x |
| `strings` | 85 ms | 156 ms | 1.8x |
| `sumloop` | 20 ms | 461 ms | 24x |
| `wordcount` | 57 ms | 153 ms | 2.7x |

The machine ran slower that day than on the days of the tables above, Python as much as Ahsare, so compare the last column, not the times. A plain `cargo build --release` and a release-style file were compared on 19 December (commit `76f885e`, median of 15 each): the release-style file took 0.95 to 1.01 times the plain build's time on every program. For 0.4.0-alpha.8 the published file was up to 1.4 times slower than a plain build; that gap is gone (the workspace has built `ahsare-lang` as one unit since the tenth round).

With `clang` installed, the same file's `ahsare run` keeps a built program from the second or third run on (`time_run.py`, median of 5): `collatz` 28 ms, `fib` 14 ms, `strings` 50 ms and `wordcount` 50 ms; `sumloop` 24 ms against the interpreter's 19, the others within 2 ms of it; and `sieve` 87 ms, slower than the interpreter's 41 ms, because built programs do not have lists of plain numbers yet.
