# Ahsare 0.4, sixth round: loop speed

> **Türkçe özet:** Bu tur dile hiçbir şey eklemez ve hiçbir programın çıktısını değiştirmez; yalnızca yorumlayıcının döngü, çağrı ve liste / kayıt erişimi üzerindeki yükünü azaltır.
> - On bir döngü ağırlıklı programda süre 1,35 ile 2,3 kat arasında kısaldı (beşer koşunun ortancası, aynı makine).
> - Python hâlâ önde: aynı programlarda 1,6 ile 6,6 kat (önce 2,4 ile 13,7 kattı). En zayıf nokta fonksiyon çağrısı.
> - Bu bir sıçrama değil, kalan farkın yarıya yakınının kapanması. Gerçek sıçrama için adların çalışmadan önce çözülmesi gerekir; o iş yapılmadı ve aşağıda "Not done" başlığında duruyor.
> - Eski ve yeni yorumlayıcı, 4000 rastgele programın biten 3978'inde aynı çıktıyı, aynı hata iletisini ve aynı çıkış kodunu verdi; kalan 22'si iki sürümde de bitmiyor (belleği tüketiyor).

First released in 0.4.0-alpha.8.

## Why

After the fourth and fifth rounds a loop no longer copies its list, and the limits allow ten million iterations. What was left is the plain cost of each step. A sieve to three million took several seconds, and [DESIGN_V5.md](DESIGN_V5.md) listed loop speed first among the things not done.

Eleven programs were written first, each with a Python twin that prints the same ([bench/loops](../bench/loops/README.md)): integer and Float loops, a `while` with a branch, recursive and plain calls, index reads and writes, lists of lists, records changed through a helper, strings, and a map. On main the interpreter was 2.4 to 13.7 times slower than CPython 3.13 on them.

## Where the time went

Instruction counts under callgrind on three small programs (`fib(20)`, Collatz chains below 3000, a sieve to 100000) showed four costs, none of them the arithmetic itself:

1. **Names.** Every block (an `if` body, one pass of a loop, a call) made a new hash map, and every name bound in it was copied into a new string. Reading a name hashed its text once per open block.
2. **Calls.** A call looked the function up in two hash maps with a slow, attack-resistant hash, then asked several questions about it that have the same answer every time (is it a built-in, a library function, does it change what it is given).
3. **Operators.** `a + b` went through a function that chose the operator by comparing its text, after making copies of both values.
4. **Writes.** `xs[i] = v` and `p.x = v` built two small lists on the heap to describe the place, and a record write copied the record's name.

## What changed

There is still one evaluator, and it walks the same tree. Nothing about the language changed.

- **Names live in one flat list.** A block is a mark in that list; opening one costs nothing and closing one cuts the list back. Names are borrowed from the program text instead of copied. A lookup walks the few live names from the innermost outward, which is the order the old maps were asked in. Script-level names, the function table and the model table stay hash maps, with a short hash meant for identifiers.
- **A function is looked up once per call.** Its table entry carries what the call needs: the declaration, whether it changes what it is given, and whether a built-in of the same name comes first.
- **Numbers take a short way.** Two Ints or Floats under an arithmetic or comparison operator are answered directly when the operation succeeds. Overflow, division by zero and every other pair of values go to the old code, so every error is the old error. A literal or a plain name is read without the general expression step.
- **Writes to one index or one field allocate nothing,** and `x += n` on a number changes it in place.
- **Positional record construction** (`P(1, 2)`) no longer builds a named list first.

The nesting limit, the call-depth limit, the loop limit and the stack check are counted at the same points as before; `examples/deep_calls.ahs` and the limit tests hold them.

## Measurements

From [bench/loops](../bench/loops/README.md): median of five runs each, release builds, one Linux x86-64 machine.

| Program | Before | After | Python | Speed-up | After / Python |
| :--- | ---: | ---: | ---: | ---: | ---: |
| `bubble` | 1.31 s | 0.72 s | 0.24 s | 1.82x | 3.0x |
| `calls` | 0.76 s | 0.45 s | 0.15 s | 1.66x | 3.1x |
| `collatz` | 3.39 s | 2.24 s | 1.09 s | 1.51x | 2.1x |
| `fib` | 1.16 s | 0.56 s | 0.08 s | 2.07x | 6.6x |
| `mandel` | 0.64 s | 0.30 s | 0.15 s | 2.15x | 1.9x |
| `matmul` | 0.81 s | 0.44 s | 0.16 s | 1.84x | 2.7x |
| `records` | 0.72 s | 0.31 s | 0.07 s | 2.34x | 4.3x |
| `sieve` | 2.72 s | 2.02 s | 0.63 s | 1.35x | 3.2x |
| `strings` | 0.26 s | 0.18 s | 0.11 s | 1.45x | 1.6x |
| `sumloop` | 0.95 s | 0.54 s | 0.32 s | 1.74x | 1.7x |
| `wordcount` | 0.57 s | 0.36 s | 0.11 s | 1.60x | 3.3x |

Instructions executed, before and after: `fib(20)` 149 million to 54 million; Collatz below 3000, 1063 million to 582 million; sieve to 100000, 1169 million to 476 million.

**What moved:** every program, by 1.35 to 2.3 times. **What did not:** the order of things. Python is ahead on all eleven, most on calls (6.6 times on `fib`), least on strings and plain arithmetic (1.6 to 1.9 times). The collection programs of the fourth round ([bench/collections](../bench/collections/README.md)) were already fast and are not the subject here.

Two attempts were measured and dropped because they did not help: a marker entry in the name list for each block (more work per block than a separate mark), and taking both operands apart by value for the number shortcut (slower than reading them in place).

## What was verified

- `cargo test -p ahsare-lang` with clang required: 246 passed, 0 failed (the 239 of the fifth round and 7 for the name list).
- `scripts/native_equivalence.py` on the release build: no mismatch between the interpreter and compiled programs.
- The browser build under `-D warnings` and `web/test.mjs`: 147 checks.
- **Old against new, random programs.** A generator wrote 4000 programs that lean on what was rewritten: names and shadowing, blocks, calls that change what they are given (also through `grid[i]` and `ps[i]`, and with a parameter given a new value), records, lists, maps, loops with `break` and `continue`, compound assignment, index and field writes, `try` / `except`, `else` fallbacks, overflow, division by zero, missing keys, wrong field names, and runaway recursion. The release build of main and of this change ran each one; standard output, the error text and the exit status were compared. 3978 of them finish, and all 3978 were the same: about 1180 ran to the end and the rest stopped with the same error at the same line. The other 22 never finish on either build (they grow a value without bound until memory runs out); run alone, both builds printed nothing and died the same way, out of memory or still running after 150 seconds. Peak memory of the two builds was also compared, on the eleven loop programs and 250 further random programs: the same.
- Every `.ahs` file in the repository (80) and ten hand-written cases at the limits (loop limit, call depth, nesting, two names for one list): the same output from both builds.
- The automatic tests on Linux, macOS and Windows ran on the pull request that merged this.

## What changed for existing programs

Nothing that a program can see: the same output, the same errors, the same limits. No version number was changed by this round.

## Not done

- **Names resolved before the program runs.** (Done in the seventh round, [DESIGN_V7.md](DESIGN_V7.md).) The interpreter still finds a name by comparing text each time it is read, and still passes eight values down through every step. Giving each name a numbered place once, before running (or compiling the tree to a short instruction list), is what would bring loops to Python's speed or past it. It replaces the evaluator rather than tuning it, and the rule that all engines print the same would have to be proved again for it. It is the next real step for speed and was too large to land safely in this round.
- **A record's model name is copied when the record is copied.** Sharing it would help `records`-style programs, but it changes a public type of the library.
- **Calls** still copy their arguments' values into a new list of names; a cheaper call needs the first item above.
- `xs = add(xs, v)` still copies once per call, as before.
