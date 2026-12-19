# Ahsare 0.4, thirteenth round: `ahsare run` answers from the built program

> **Türkçe özet:** Bu tur tek bir komutla ilgili: `ahsare run`. On ikinci turda derlenen programlar Python'un çok önüne geçti, ama o hıza ulaşmak için önce `ahsare build`, sonra çıkan dosyayı çalıştırmak gerekiyordu. Artık gerekmiyor.
> - **Ne değişti.** `ahsare run program.ahs` komutu aynı kaldı; yeni bir komut ya da ayar öğrenmek gerekmiyor. Program bir süre çalışıyorsa arka planda derlenir ve derlenmiş hali saklanır. Aynı program bir daha çalıştırıldığında yanıtı derlenmiş hali verir.
> - **Ne zaman derlenir.** Yorumlayıcıda 100 milisaniyeyi geçen program o çalıştırma sırasında, 20 ile 100 milisaniye arası süren program değişmeden ikinci kez çalıştırıldığında derlenir. Daha kısa süren program hiç derlenmez; derleyiciyle hiç karşılaşmaz.
> - **İlk çalıştırma yavaşlamaz.** Yorumlayıcı hemen başlar, derleme ikinci bir işlem olarak yanında yürür. Uzun bir programda derlenmiş hali yorumlayıcıdan önce bitirirse o gösterilir: yorumlayıcıda 3,4 saniye süren bir program ilk çalıştırmada 0,7, sonrakilerde 0,16 saniyede bitti.
> - **Çıktı aynı.** Derlenmiş program ancak hatasız bittiğinde gösterilir. Hata ile biterse hiçbir çıktısı gösterilmez, programı yorumlayıcı çalıştırır ve on birinci turun hata raporu (`= here`, `= fix`) aynen basılır. Bu yüzden dosyaya yazan program (`file_write`) kendiliğinden derlenmiş haline verilmez: iki kez yazmış olurdu.
> - **clang yoksa** ya da program derlenemiyorsa (`secret`, `view`/`route`, `table_*`) komut eskisi gibi yorumlayıcıyla çalışır; hiçbir ileti basmaz.
> - **Ölçüm.** On bir döngü programında saklanan hali Python'dan 3,7 ila 51 kat, yorumlayıcıdan 1,9 ila 14 kat hızlı (tablo aşağıda). İlk çalıştırma yorumlayıcının süresinde. Saklanan program hata ile biterse iki kez çalışmış olur; bu, ölçülen örnekte yüzde 2 ila 17 daha uzun sürdü. Birkaç milisaniyelik küçük programlarda kazanç yok, kayıp da yok: altı görev programının beşi hiç derlenmedi.
> - **Seçenekler.** `--interp` yalnız yorumlayıcı, `--native` şimdi derle ve yalnız derlenmiş hali çalıştır, `AHSARE_NATIVE=0` her çalıştırmada yorumlayıcı, `ahsare cache` saklananları gösterir, `ahsare cache clear` siler.
> - **Yolda bulunup düzeltilenler.** Varsayılan komut artık derlenmiş programın yorumlayıcıyla her durumda aynı davranmasına dayanıyor; bu yüzden iki motor binlerce programda karşılaştırıldı ve bu turdan eski sekiz fark giderildi. Yedisi derlenmiş programdaydı: `ana` adlı ya da adı `main` olmayan giriş işlevi çağrılmıyordu, `Return value:` satırı basılmıyordu, bildirilmiş bir değişken satırından önce bir işlevden okununca hata yerine 0 okunuyordu, 40 MB'lık metin sınırı `try` ile yakalanabiliyordu, `join` ve `.replace()` sınırları başka yerde ve başka sözcüklerle duruyordu, `1 ** 1e308` bitmiyordu, `int(1e308)` hatası sayıyı söylemiyordu. Biri yorumlayıcıdaydı: sıralanamayan bir listede `xs.sort()` hata verirken listeyi boşaltıyordu.
> - **Yarıda kesilen çalıştırma.** `ahsare run` dışarıdan durdurulursa (süre sınırı, kapanan terminal) başlattığı derlenmiş program da kendini bitirir; arkada çalışan bir şey kalmaz.

Not released yet: in `main` after 0.4.0-alpha.8.

## Why

The twelfth round made built programs fast: 3.6 to 83 times ahead of CPython on the eleven loop programs. But the speed stood behind a second step. `ahsare run file.ahs` was the interpreter, and to get the fast program a person had to know about `ahsare build file.ahs -o out`, wait for it, and run `./out`. Somebody who tries the language types `ahsare run` and meets the interpreter's speed; an agent that writes a program and runs it does the same. The speed has to be in the command people already use.

## What `ahsare run` does now

The command line did not change. What happens behind it:

1. **A built program for exactly this text is kept:** it runs, and what it printed is shown.
2. **Nothing is kept yet:** the interpreter starts at once, as before.
   - If the program is still running after 100 ms, it is worth building. A second process (`ahsare` itself) builds it into the cache while the interpreter goes on. When the build is done, the built program is started beside the interpreter. Whichever of the two finishes first is shown; the other is stopped.
   - If the program ends before that but took more than 20 ms, a note is left. The next run of the same text starts the build at once.
   - If it ends sooner than 20 ms, nothing happens at all. Not even the cache directory is created.
3. **A kept program that is still running after a second** gets the interpreter started beside it, and again the first of the two to finish is shown. A built program is expected to be the faster one by far; should one ever not be, the command does not depend on it.
4. **The built program is shown only when it ended without an error.** When it ends any other way (a runtime error, a limit, a crash), nothing it printed is shown and the interpreter's result is printed: its lines, then the error report of the eleventh round with `= here`, `= called from` and `= fix`.
5. **No C compiler, or a program `ahsare build` refuses:** the interpreter answers, silently. A program that cannot be built is remembered, so it is not tried again on every run; a machine without `clang` is asked again after ten minutes.

So nobody chooses an engine, and nobody waits for a build: the first run of a program takes what it took before, and a program that is run again runs at the built speed.

### Why the default, and not a flag

`ahsare run --native` as the only way in would have been the second step again, spelled differently. The aim was that speed is what a person meets first.

Three things had to hold before the default could change, and the design follows from them:

- **The first run must not get slower.** Building first and then running costs 0.1 to 0.9 s before the first line of output (more for long programs). For a program that takes 5 ms that is a hundred times its run time, and an agent that edits and re-runs a program pays it on every edit. So the interpreter always starts first, and a build happens beside it, never before it.
- **A short program must never cost a build.** A test harness runs thousands of small programs once each. With a build per run it would start thousands of C compilers. Hence the two thresholds, and one more guard: at most one background build per two processors at a time.
- **The output must be the same, errors included.** See the next section.

### Why the output is the same

Both engines keep what a program prints until it ends (the interpreter always has). That is what makes the hand-over possible at all: nothing has been shown when the choice is made.

A built program that ends without an error prints what the interpreter prints; that is the work of the twelfth round and its tests. What this round adds is the rule for everything else: **a built program that does not end cleanly is never shown.** Its output is thrown away and the interpreter runs the program. A built program prints only the `error:` line; the interpreter's report says which values were on the failing line and what to change, and that report is what a person or an agent needs. With this rule a failing program reads the same, byte for byte, whichever engine ran first.

The rule has a price, and two conditions.

- **The price:** a kept program that fails runs twice, once built and once on the interpreter. The built run is the short one, so a failing program takes at most about a tenth longer than before (measured below).
- **Nothing may be left behind by the run that is thrown away.** The only lasting effect a program can have is `file_write`. A program that calls it anywhere is not handed over; it stays on the interpreter, as before. (`file_read` is fine.) `--native` runs such a program built, if asked.
- **A clean end of the built program must be a clean end on the interpreter.** The interpreter has one limit the built program lacks, evaluation nesting (20000 active evaluations, reachable only by recursion close to the call limit with deeply nested expressions in each call). `native_run.rs` bounds it before the build: with the deepest nesting of any body as `d`, a program is handed over only when `(d + 3) * 1001 < 20000`, that is, when no function nests deeper than 16 levels. A test asks the interpreter the same question for fifteen shapes of recursion, and 1860 programs written to sit on that limit were compared (below).

### What had to be put right in built programs

The default now rests on built programs agreeing with the interpreter in every case, so the cases where they did not had to go. All of them are older than this round; the first four were known or found while the command was written, the last four by comparing the edge programs of the ninth round on both engines.

1. **The entry function.** `ahsare run` calls `ana` if there is one, else `main`, else the first function when it takes no argument and nothing was printed. The typed C backend (whole-number programs) called `main` and nothing else: a program whose only function was `fn first(): print(7)` printed `7` on the interpreter and nothing when built. Such programs now take the dynamic backend, which follows the interpreter's rule.
2. **`Return value: ...`.** The interpreter prints the entry function's result as a last line; a built program never did. It prints that line now when the command that starts it sets `AHSARE_SHOW_RETURN=1`, which `ahsare run` does. Run by its own name, a built program prints what it always printed.
3. **A declared name read before its line.** `var first = peek()` above `var later = 5`, where `peek` reads `later`: the interpreter stops with ``unknown symbol `later` ``, a built program read 0 (and did not compile at all when the value was a `Float`). It now stops with the interpreter's error. This was the second "difference that remains" of the twelfth round.
4. **The text length limit.** A built program stops at a text of 40,000,000 bytes (`String too long`); the interpreter has no such limit. The error could be caught by `try`, and a program that caught it went on to print something the interpreter never prints. No handler takes it any more: the built program ends, and `ahsare run` gives the program to the interpreter. Found by a random program that doubles a text inside a `try`. This was the first "difference that remains" of the twelfth round; the limit is still there, but it no longer shows.
5. **The limits of `join` and `.replace()`.** The interpreter stops a `join` at 10,000,000 bytes and a `.replace()` at 10,000,000 characters (`` `join` would build N elements (limit 10000000)``). A built program stopped a `join` only at 40,000,000 bytes, and worded both differently (`` `join` result too long``). Both are the interpreter's limits and words now.
6. **A power that did not end.** `1 ** 1e308` is computed through a product that is not a number. The interpreter turns that into 0 when it becomes a whole number (Rust's rule) and stops with its error; C leaves the conversion to the processor, which gave the smallest `Int`, and the loop that scales the result by that many powers of two did not end in any useful time. The built program now converts as the interpreter does.
7. **`int` of a Float that fits no Int.** `int(1e308)` stops with `Cannot convert 1000...000 to Int` on the interpreter; a built program said `Cannot convert float to Int`. It names the number now, written as `print` writes it.
8. **In the interpreter: a failed `xs.sort()` emptied the list.** `[1.5, true].sort()` stops with `` `sort` cannot order Float and Bool values``, and a `try` around it found the list empty afterwards; a built program kept the list. The list was taken out before the question whether it can be ordered was asked. It is asked first now. This is the one change to the interpreter in this round, and the one case where an existing program prints something else than before (it has to catch that error and look at the list again).

### A run that is stopped from outside

Before this round, stopping `ahsare run` (a harness with a time limit kills it, a terminal closes) stopped the program, because the program ran inside it. A built program is a process of its own and would go on computing for nobody; two nested loops can do that for hours. So `ahsare run` tells the built program its own process id (`AHSARE_PARENT_PID`), and a built program that is told one ends itself as soon as that process is gone: a small thread asks ten times a second on Linux and macOS and waits on the process on Windows. Run by its own name, a built program starts no such thread.

## The cache

- **Where:** `~/.cache/ahsare/run` on Linux (or `$XDG_CACHE_HOME`), `~/Library/Caches/ahsare/run` on macOS, `%LOCALAPPDATA%\ahsare\run` on Windows. `AHSARE_CACHE_DIR` moves it. The directory is created for the user alone.
- **What names an entry:** the program's text with everything it imports, whether contract lines are checked, and the `ahsare` executable itself (version, commit, size and time of the file). A changed program is another program; a new `ahsare` never runs what an old one built.
- **How big:** at most 300 programs and 512 MB, the oldest go first. A built loop program is 20 to 120 KB.
- **`ahsare cache`** says where it is and how many programs it holds; **`ahsare cache clear`** empties it.
- A build is written under a temporary name and renamed when it is complete, so a run never starts half a program. Two runs of the same program at the same time build it once.

## Options

| | |
| :--- | :--- |
| `ahsare run file.ahs` | as described above |
| `ahsare run --interp file.ahs` | the interpreter, whatever is kept |
| `ahsare run --native file.ahs` | build now if needed (waiting for it), then run the built program and nothing else: its output as it comes, its one `error:` line. Fails with the reason when the program cannot be built. Also runs a program that writes files. |
| `AHSARE_NATIVE=0` | every `ahsare run` is the interpreter (for a harness that times or tests the interpreter) |
| `AHSARE_NATIVE=eager` | build before the first run instead of beside it (for tests of this feature) |
| `AHSARE_RUN_TRACE=1` | one line on stderr saying which engine answered and why |
| `--jit`, `--caught` | unchanged; `--caught` reports what a `try` took, which only the interpreter knows, so it implies the interpreter |

`ahsare verify --engine interpreter`, `scripts/native_equivalence.py`, `bench/loops/time.py` and `web/test.mjs` mean the interpreter when they say `ahsare run`; they now ask for it (`--interp` or `AHSARE_NATIVE=0`).

## Measurements

One Linux x86-64 machine, 4 cores, clang 18.1.3, CPython 3.13.18, a release build made on that machine. Whole process, wall clock, median of fifteen repetitions (three passes of five). Reproduce a pass with `python3 bench/loops/time_run.py target/release/ahsare 5`; it fails when a run prints something else than the interpreter.

Each repetition starts from an empty cache and runs `ahsare run` four times; between the runs the background build is waited for, and that wait is not counted.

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

"Kept" is the fourth run. "`build` + built" is `ahsare build` alone, then the executable it makes run by its own name.

Read plainly:

- **Run 1 is the interpreter's time:** between 0.87 and 1.11 of it for ten of the eleven programs, which is the spread of this measurement (the interpreter's own column moved that much between passes). For the programs that pass 100 ms a C compiler works beside the interpreter on another processor; on this machine that did not show. On `collatz` the built program was ready early enough to overtake the interpreter, so even the first run is shorter (242 ms against 403).
- **Run 2:** the four programs that passed 100 ms on the first run are kept and fast. The other seven took 70 to 100 ms; their build starts now, beside this run, and the interpreter still finishes first.
- **From run 3 on every program is kept.** Against Python: 3.7 times ahead at the least (`wordcount`), 51 times at the most (`collatz`). Against the interpreter: 1.9 times (`wordcount`) to 14 times (`collatz`).
- **The command costs 4 to 5 ms on top of the built program** run by its own name for eight of the programs, and 8 to 11 ms for `sieve`, `strings` and `wordcount` (the last column shows the built program's own time after the plus sign): starting `ahsare`, reading and hashing the program, starting the built program and passing its output on. On a program that takes 5 ms built that is half of the total; it is why a program of a few milliseconds is never built.
- **The two steps the command replaces** cost 0.1 to 0.9 s for the build alone. Nobody waits for that any more: it happens beside a run that would have taken place anyway.

A longer program shows the first run best (a loop of 120 million `Float` additions, `bench/loops/time_run.py` with the file):

| Program | Python | Interpreter | Run 1 | Run 2 | Kept | `build` + built |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: |
| `bench/run/long.ahs` | 5671 ms | 3438 ms | 673 ms | 155 ms | 160 ms | 415 + 185 ms |

The first run is five times shorter than the interpreter's, because the built program overtakes it 0.1 s plus the build time after the start. (Median of five.)

The six task programs of the agent trial read a small file and end in 3 to 10 ms a case, except `primes`. One pass is all hidden cases of a task, one process each; pass 1 starts from an empty cache:

| Task | Cases | Python | Interpreter | `ahsare run`, pass 1 | pass 2 |
| :--- | ---: | ---: | ---: | ---: | ---: |
| maze | 11 | 324 ms | 102 ms | 117 ms | 93 ms |
| leaderboard | 10 | 379 ms | 47 ms | 46 ms | 46 ms |
| calc | 13 | 263 ms | 81 ms | 85 ms | 78 ms |
| primes | 13 | 504 ms | 683 ms | 721 ms | 213 ms |
| inventory | 12 | 215 ms | 61 ms | 59 ms | 64 ms |
| build order | 13 | 386 ms | 81 ms | 85 ms | 95 ms |

Sums over the cases, median of five passes; all 72 cases print the expected text on every path.

Five of the six are too short to be built, and for them the command costs what the interpreter costs: no gain, no loss. `primes` (about 55 ms a case) is built during the first pass, which costs that pass about a twentieth, and is answered by the built program in every case of the second: 213 ms against the interpreter's 683 and Python's 504. It was the one task where the interpreter is behind Python.

A kept program that fails (`bench/run/long_fails.ahs`, the same loop with an index error at its end; interpreter 2156 ms): `ahsare run` took 2.2 to 2.5 s, the built run (0.1 s) and then the interpreter's. Its first run, with nothing kept, took the interpreter's time (2157 ms).

The interpreter's loop was not touched (its one change is the `sort` of point 8). Because code placement has moved its speed before, instructions were counted (`valgrind --tool=callgrind`) on the eleven programs, `main` before this round against this round: the new command executes between 0.99998 and 1.00002 times the instructions of the old one on every program (a few thousand more for the new start of the command).

## What was checked

- **The crate's tests** with the native tests required (`AHSARE_REQUIRE_CLANG=1 cargo test -p ahsare-lang`): all 287 passed. New there: twenty-three programs for the entry function, the `Return value` line, declared names and the differences listed above (each built by `ahsare build`'s own choice of backend, run as `ahsare run` runs it and as a person runs it by name, under AddressSanitizer and UndefinedBehaviorSanitizer on Linux); the text limit inside a `try`; the nesting bound.
- **Fourteen tests through the real command** (`crates/ahsare-cli/tests/run_native_cli.rs`): the built program answers and prints the same; an error is the interpreter's report on every path; thirteen kinds of ending compared on both paths; a program that writes a file writes it once; a program that cannot be built; no C compiler on the machine (this one needs no clang); a short program leaves nothing behind; a long one is built beside its run; a kept program replaced by one that fails, one that complains and one that never ends is never shown; a built program ends when the command that started it is killed; the flags; `--no-contracts` is another program; a changed import is another program; the cache command.
- **`scripts/native_equivalence.py`** (56 programs): 54 matched, 2 not compiled, 0 mismatched, as before.
- **Old command against new, three ways** (`ahsare run` of `main` before this round; `ahsare run --interp`; `ahsare run` with the program built first). Exit status, stdout and stderr must be the same bytes in all three:
  - the 81 programs of the repository: 81 the same (69 answered by the built program);
  - 300 random programs from the generator of the earlier rounds: 299 the same, 1 that does not finish on the interpreter in the time allowed (87 answered by the built program; the others end with an error or are not built, and take the interpreter's path);
  - 1860 programs written to sit on the nesting limit (every program of the recursion families of `limits3.py`, one in twelve of the rest): 1860 the same; 1783 were refused by the bound and 77 handed over;
  - the edge programs of the ninth round (3708 programs written to sit on limits and on values of the wrong kind): a first sample of 741 and a batch of 260 found the differences 5 to 8 above. On the final build the first 260 and every second of the rest were compared, 1987 programs: 1978 the same, 8 that do not finish on the interpreter in the time allowed, and one that differs between the old command and the new one on both engines alike, which is the `sort` of point 8 (34 lines of one program).
- The eleven loop programs and the six task programs print what their Python twins and their expected texts say, on every path timed above.
- **Not checked here:** macOS and Windows beyond the automatic tests of the pull request (the command tests run there too; the two that replace or kill a process run on Linux and macOS only).

## What it does not do

- **A program run once is not faster,** unless it runs long enough for the built program to overtake the interpreter (roughly: more than the build time plus 100 ms).
- **A program that writes files** is not handed over. For most programs that write a result file this is the wrong side of safe; lifting it needs the built program to print the interpreter's error report itself, so that no second run is needed.
- **A kept program that fails** runs twice.
- **A program with a function nested deeper than 16 levels** stays on the interpreter (the bound is deliberately simple).
- **Output is shown when the program ends,** as it always was with `ahsare run`. `--native` shows it as it comes.
- **No clang, no gain.** The machine code still comes from a C compiler. A backend that needs none is the step after this.
- **Built programs still stop at a 40 MB text;** the interpreter then takes over, so it costs time, not correctness.
- The cache is not shared between machines and not cleaned by age alone (only by count and size, when a program is built).

## Not done

- The interpreter's error report in built programs (would lift the `file_write` rule and the double run of a failing program).
- A persistent process that keeps `ahsare` and the built programs warm (the 4 to 6 ms of the command).
- Lists of plain numbers, and a backend without clang: the two items left from the twelfth round.
