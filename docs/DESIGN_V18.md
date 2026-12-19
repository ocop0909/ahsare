# Ahsare 0.4, eighteenth round: machine code without a C compiler

> **Türkçe özet:** Bu tur hızı clang'a bağlı olmaktan çıkarıyor. On ikinci ve on dördüncü turların hızı makinede bir C derleyicisi (clang) varsa geliyordu; yoksa, program ilk kez çalışıyorsa ya da hata ile bitiyorsa yanıtı yorumlayıcı veriyordu.
> - **Ne değişti.** Yorumlayıcı, sık çalışan döngüleri ve işlevleri program çalışırken kendisi makine koduna çeviriyor. Dışarıdan hiçbir araç gerekmiyor, komut değişmedi, saklanan dosya yok, ikinci bir işlem yok. `ahsare` dosyası 0,3 MB büyüdü (kod üreteci `--jit` için zaten içindeydi).
> - **Çıktı aynı, hata raporu aynı.** Makine kodu yalnız "düz" durumu bilir: sayılar, Bool'lar, listeden okuma ve yazma, kayıt alanları, işlev çağrıları. Tahmini tutmayan her durumda ve her hatada o komutu yorumlayıcı baştan çalıştırır. Bu yüzden hata iletileri ve on birinci turun `= here`, `= fix` satırları yorumlayıcının kendisinden gelir.
> - **Ölçüm.** On bir döngü programında, clang olmadan, önceki yorumlayıcıya göre: sayı döngüleri ve çağrılar 3,5 ila 7 kat, listeyle çalışan üç program 1,7 ila 5 kat, kayıt programı 1,4 kat hızlı (tablo aşağıda). Yedi program artık Python'un süresinin yirmide biri ile beşte biri arasında. Metin ve sözlük ağırlıklı iki program aynı hızda kaldı; onlarda iş zaten yorumlayıcının Rust kodunda geçiyor.
> - **Kısa programlar yavaşlamaz.** Bir listeye makine kodu üretmek 1 ila 3 milisaniye sürer; bu yüzden bir liste ancak yaklaşık bir milisaniye çalıştıktan sonra derlenir. Altı görev programı aynı sürede ya da daha hızlı; asal sayılar görevi 589 ms yerine 368 ms (Python 468 ms).
> - **Kapatma.** `AHSARE_JIT=0` makine kodunu kapatır. Tarayıcıda makine kodu yok; orada yorumlayıcı eskisi gibi çalışır.
> - **clang varsa** on dördüncü turun düzeni aynen sürer: uzun süren program arka planda derlenir ve saklanır. O hali listelerde ve kayıtlarda hâlâ daha hızlı.

Not released yet: in `main` after 0.4.0-alpha.8.

## Why

The twelfth round made built programs fast and the fourteenth put them behind `ahsare run`. Both need `clang` on the machine. Without it, and on the first run of any program, and for every program that ends with an error, the answer came from the interpreter: 0.3 to 0.8 of CPython's time on the loop programs, where a built program takes a tenth or less. A person who downloads one file and types `ahsare run` on a machine without a C compiler never met the speed.

## The routes that were weighed

| Route | What it would take | Why not, or why |
| :--- | :--- | :--- |
| A code generator inside `ahsare` (Cranelift) | already linked into the binary since the `--jit` flag; x86-64 and arm64 on Linux, macOS and Windows | **chosen**: no new dependency, 0.3 MB, three systems for free |
| Copy-and-patch (CPython 3.13's JIT) | LLVM at build time to make the stencils for every target | CPython's own proposal to ship prebuilt stencils was withdrawn; its measured gain is 5% to 12% |
| TinyCC embedded | a C compiler in the binary, the C backend kept as it is | LGPL; weak on macOS arm64; code quality far behind clang |
| MIR (c2mir) | MIT, close to gcc -O2 | no Windows |
| Emit WebAssembly, embed a WebAssembly runtime | the runtime is Cranelift again plus a megabyte of runtime, or an interpreter | no gain over the first row natively; **worth it for the browser**, where the engine is there already (see Not done) |
| Own assembler | x86-64 and arm64 encoders, three calling conventions, by hand | months for what the first row gives today |

What decided it is what the generator gets to translate. `ahsare build` translates the whole program to C and needs the C runtime to agree with the interpreter in every case; the fourteenth round spent most of its work on the cases where it did not. This round translates **the interpreter's own instruction lists** (`vm.rs`, eighth round), one list at a time, inside the running interpreter, and only their plain cases. Everything else stays where it was.

## What happens now

Nothing changes on the command line. Inside the interpreter:

1. Every body (the script, each function) is an instruction list, as before. Each list counts how hot it is: one for a call and for a loop's start, two for every sixteen passes of a loop.
2. At 4096 the list is translated to machine code: one list, one function, 1 to 3 ms. A program that ends before that never pays, and a list that is never hot is never translated.
3. From then on the interpreter enters the machine code where it would have run the list: at the list's start for a call, at a loop's first instruction for a loop that is already running (so a long loop does not have to end first).
4. Machine code runs as far as it has an answer. Where it has none it gives the frame back and says at which instruction the list goes on.

### What the machine code knows

For every place of the frame and every script-level name a list uses, the generator follows what the place holds on the way through the list: nothing known, an Int, a Float, a Bool, or empty. A number it knows is held in a processor register, not in its 40-byte `Value`; the frame is brought up to date before anything else looks at it.

Where it needs a number and knows nothing, it **guesses**: the kind the place held at the moment of compilation (the generator sees the live frame, the first item of each list in it, the shape of each record), tests the guess in the code, and leaves to the instruction list where the test fails. The failed guess is noted per site; the list is translated again with what was learnt, at most six times. A list whose values keep changing kind ends as machine code that knows little and leaves often, or as no machine code at all.

Native, when the guesses hold: Int and Float arithmetic with the interpreter's overflow and division rules, comparisons, `and`/`or`/`not`, `while`, `for` over a range and over a list, reading and writing an item of a list (also `a[i][k]`), `len`, reading and writing a field of a record, script-level names, calls of functions and their returns (machine code calls machine code directly; an Int, Float, Bool or nothing comes back in registers). Division and remainder by a literal are multiplications.

Everything else (texts, maps, `print`, comprehensions, methods, `try`, tool calls, lending calls, contract lines) is **one call back into the interpreter** for the stretch of instructions concerned: `vm.rs` runs them from the same frame and machine code goes on after them.

### Why the output is the same

The rule that carries it: **machine code never reports an error and never finishes a case it is not sure of.** A fast path makes all its tests first and changes something only after the last one, so a failed test finds the frame exactly as the instruction found it. Then the instruction is run by the interpreter. An overflow, a division by zero, an index outside the list, a field on the wrong kind of value, a requirement that is not met, the call and loop limits: all are raised by the same Rust code as before, at the same instruction, with the same frame. The error report of the eleventh round (`= here`, `= called from`, `= fix`) needs nothing new.

So there is no second runtime to keep equal, which is what the C backend needs. The comparison below found two differences while the generator was written, both in the generator's bookkeeping of the frame (a place emptied before a later test could still fail); none is known now.

### What keeps a slow case from getting slower

A call back into the interpreter costs more than a handful of plain instructions gain. A loop whose passes are mostly such calls (building texts, counting in a map) would be slower as machine code than as a list. Before a list is translated, each loop is costed: what its plain instructions gain against what its hand-overs cost. A loop that loses stays with the interpreter entirely, and machine code is made for the rest. That is why `strings` and `wordcount` below did not move in either direction.

## Switches

| Variable | What it does |
| :--- | :--- |
| `AHSARE_JIT=0` | no machine code; the instruction lists as in the fourteenth round |
| `AHSARE_JIT_AT=n` | ask for machine code at the `n`th call and every `n`th pass instead of the usual thresholds (for tests: `1` translates everything at once) |
| `AHSARE_JIT_TRACE=1` | one line on stderr per translation and per wrong guess |

`--jit` and `--require-jit` are the older whole-program generator for programs of Ints and Bools. It is unchanged; the new path covers those programs too and needs no flag.

## Measurements

Median wall time of thirty runs (two passes of fifteen), one after another on the same Linux x86-64 machine (4 cores), release builds made on that machine, CPython 3.13.18, `bench/loops/time.py` (it sets `AHSARE_NATIVE=0`, so no C build takes part on either side). "Before" is main at `3c0bdf2`. Every program prints the same on all three in every run. The last column is the program built through clang as the twelfth round measured it (`bench/loops/native-build.json`, another day on the same kind of machine), for scale. Every single time is in `bench/loops/machine-code.json`.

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

Read plainly: the seven programs whose time is in numbers, calls and index reads got 3.5 to 7 times faster and now take 0.04 to 0.19 of CPython's time, with nothing but the `ahsare` file on the machine. `sieve` got 1.7 times faster; what is left there is the list of three million 40-byte items. `records` got 1.4 times faster: its helper is machine code, the lending call around it is not yet. `strings` and `wordcount` did not move; their work is in the interpreter's text and map code, and the cost rule keeps machine code away from their loops. The machine was noisy on the day (single runs of one program 20% apart), so the two were also compared over 41 interleaved runs by processor time: medians 104, 101 and 102 ms for `strings` (main, this round with machine code off, this round) and 95, 86 and 95 ms for `wordcount`. Against a program built through clang the new path is about two to four times behind on most of the eleven and six times on `records`: where clang is there, the fourteenth round's hand-over still pays.

The six task programs of the AI trials (all hidden cases of a task, one after another; median of seven; they run 3 to 45 ms per case): maze 88 ms before and after, leaderboard 39 and 38, calc 62 and 61, inventory 60 and 58, build-order 70 and 69, primes 589 and 368 (Python 468). So short programs pay nothing, and the one task that was behind Python is ahead of it.

`ahsare` itself: 16.9 MB before, 17.2 MB after. No start-up cost: the code generator is not touched until a list is hot.

## What was checked

- **The same output with machine code off, eager and usual** (`AHSARE_JIT=0` against `AHSARE_JIT_AT=1`, `2`, `7` and the default thresholds; exit status, stdout and stderr byte for byte): the 83 programs of the repository, 1195 random programs (5 more ran into the time limit on both sides), 3703 edge programs of the ninth round (5 more timed out on both sides): 0 different. The 42444 programs at the nesting and call limits of the eighth and ninth rounds, machine code off against eager: 0 different. The loop limit and the call limit are reached with the same report.
- `vmjit_tests.rs`: 8 tests that run programs with machine code off and at four thresholds and compare everything a run reports (lines, return value, error text, error line, the values of the error report); they also require that machine code was really made. One unit test checks the division by literals against the processor's for small, large, negative and power-of-two divisors.
- The crate's tests, the CLI's test files one at a time, clippy with warnings as errors, the browser build with `web/test.mjs` (it has no machine code and must be unchanged), and the ten automatic checks on Linux, macOS and Windows.
- The interpreter without machine code did not get slower: with `AHSARE_JIT=0` it executes 0.88 to 0.94 of the instructions main does on `strings`, `wordcount`, `records`, `fib` and `sieve` (callgrind).

## What it does not do

- **Texts, maps, records passed to a function that changes them (`move(ps[i])`), comprehensions, `print`** run in the interpreter as before. `records`, `strings` and `wordcount` show it.
- **A list item is still a 40-byte `Value`.** `sieve` spends most of what is left building and walking a list of three million of them; a built program is at 113 ms for the same reason.
- **Translating costs 1 to 3 ms per list** and happens on the program's own thread. A program with many warm functions pays that for each.
- **A host that embeds `ahsare-lang` and does not declare its stack** (`stack::declare_stack`, `run_with_profile_stack`) gets no machine code: with the 2 MiB the interpreter assumes there, it stays with the lists. The command-line tool declares its stack.
- **The browser build** has none of this. A traced run has none either.
- Machine code is made per program run and thrown away with it; nothing is kept on disk.

## Not done

Ranked by what they would move:

1. **Lending calls and the quick built-ins as machine code** (`move(ps[i])`, `float(x)`, `abs`, `min`, `max`): `records` and every program that changes records through helpers.
2. **Lists of plain numbers**: a list of Ints, Floats or Bools held as 8 bytes or 1 byte per item instead of 40. `sieve`, `matmul`, `bubble`; it helps the interpreter and built programs too.
3. **WebAssembly from the same lists for the browser**: the generator's front half (kinds, guesses, exits) is independent of Cranelift; a second back half that emits a WebAssembly module would bring the same gain to the browser build.
4. **Translating on a second thread**, so that the 1 to 3 ms are not the program's.
5. **The interpreter's error report inside built programs**, and **a quick first build replaced by the full one** (fourteenth round's list).
