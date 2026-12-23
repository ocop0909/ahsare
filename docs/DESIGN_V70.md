# Ahsare 0.4, seventieth round: Python helpers read once, and only those a program needs

> **Türkçe özet:** Bir `.py` programı Python'un `zfill`, `rjust`, `csv`, `json`, dosya okuma gibi yardımcılarından birini kullandığında, Ahsare iki yardımcı metnin tamamını (600'e yakın satır) her açılışta baştan okuyordu, hem de bir çalıştırmada üç kez. Artık yalnız programın istediği yardımcılar (ve onların çağırdıkları) okunuyor ve her biri süreç başına bir kez okunuyor.
> - **Ölçülen** (işlemci süresi, ms, önceki `main` / yeni / Python 3.13): tek satırlık `str_pad.py` 8,6 / 3,0 / 14; `read_splitlines.py` 9,4 / 3,8 / 15; `bench/habits`'in 192 programı toplam 932 / 671 / 2967; `bench/everyday`'in 55 programı toplam 668 / 408 / 1328 (program başına ortanca 12,6 / 5,7 / 23,5).
> - **Sınır.** Yardımcı kullanmayan programlar değişmedi (zaten 2-3 ms).

First released in 0.4.0-alpha.10.

## Why

A survey of every program in `bench/` and `bench/habits` against Python on `main` (84e5ac6) found all of them faster than Python under `ahsare run` with `AHSARE_NATIVE=0`; the nearest were `textmap/slices` (0.92 of Python's time) and `habits/read_splitlines` (0.84). The small habit and everyday programs, though, took 9 to 13 ms where an empty program takes 2.5: a profile of the one-line `str_pad.py` showed 35 million instructions, 32 million of them in `habit_calls::prelude`. A `.py` program that asks for any helper (`__py_*`, written in Ahsare) had both helper texts lexed and parsed whole, and a run parses its program three times (to load it, to decide whether the first run may race its proof, and to run it).

## What changed (`habit_calls.rs`)

The two texts are split once per process at their `fn` lines into one piece per helper (`prelude_chunks`). `prelude` reads only the helpers asked for and, as before, those their bodies call that start with `__py_`; each piece is lexed and parsed once per process and kept (`prelude_fn`, behind a mutex, so the threads of a first run share it). The rules of the old reading are kept: the second text is used only when a helper asked for is not in the first, and the helpers come out in the order the texts give them.

One thing differs inside a helper: the names the parser makes for its own use (`__for_item_7`) are numbered from 1 for each helper, where reading the whole text numbered them across helpers. They are names inside the helper only, and a helper's lines are line 0, so no report shows them. The test `each_helper_read_alone_is_the_helper_read_with_the_whole_text` compares, for each of the 95 helpers and for all of them together, what is read now with what reading the whole texts gave, with those names numbered in the order they appear.

## Measured

Processor time in ms, median of 5 runs per program (the `everyday` programs each in a fresh folder with a copy of `data/`), `ahsare run` with `AHSARE_NATIVE=0`, `main` before (5557853 and after) / this round / Python 3.13:

| Programs | Before | After | Python |
| :--- | ---: | ---: | ---: |
| `str_pad.py` (one line, four text helpers) | 8.6 | 3.0 | 14 |
| `read_splitlines.py` | 9.4 | 3.8 | 15 |
| `bench/habits`, 192 programs, total | 932 | 671 | 2967 |
| `bench/habits`, slowest program | 12.9 | 5.9 | 38.0 |
| `bench/everyday`, 55 programs, total | 668 | 408 | 1328 |
| `bench/everyday`, median per program | 12.6 | 5.7 | 23.5 |

Programs that ask for no helper (all `.ahs` programs and most `.py` loops) do not change.

## Checked

Old build against new, exit status, output and errors byte for byte, `AHSARE_NATIVE=0`: the 192 habit programs and the 55 everyday programs give the same rows (and the files the everyday programs leave); 800 random programs with several names for one object (`bench/everyday/alias_fuzz.py`) differ from Python in the same 133 on both builds; the 30 model-written programs; 300 function-value and 300 class programs, 300 text and map programs, the repository's programs, 3,708 edge programs and 1,000 random programs: 0 different. `cargo test -p ahsare-lang` (582 and the new test), clippy.

## Also: Apple's ARM processors drop old instructions after machine code is written (`jit.rs`, `vmjit_cg.rs`)

The macOS test job of this round's first push stopped with a segmentation fault while the machine-code tests ran, as one job of PR 81 had, in code this round does not touch; Linux and Windows passed, and fifteen runs of the same tests on Linux passed. Cranelift's JIT (0.116) makes new machine code runnable with `mprotect` and asks `wasmtime-jit-icache-coherence` to clear the processor's instruction cache, which does nothing on macOS on ARM: it relies on `mprotect` doing it, which the system does not promise (Cranelift's maintainers say the same in the discussion of wasmtime PR 12077, and later versions take another approach). A processor that still holds the bytes those addresses held before runs them. Both machine-code paths now call macOS's own `sys_icache_invalidate` on each function right after it is made runnable (`jit::code_written`); on every other system it does nothing. The fault came and went, so its passing on the macOS job is a sign, not a proof.

## A later step: the program itself read once

> **Türkçe özet:** `ahsare run` küçük bir programı her açılışta üç kez okuyordu: yükleyici hataları dosyasına göre göstermek için, çalıştırma için bir kez daha, kanıt yarışı için bir kez daha. Artık bir kez okunuyor. `try/except`'li dört satırlık bir program 12,4 → 8,3 milyon komut; 268 `.py` programının toplamı 2277 → 2193 ms, `argparse` ve tarih kullanan programlar yüzde 35 ile 44 daha hızlı (11,5 → 6,5 ms). Sınır: zaten 2 ms süren programlar değişmedi.

A small program was read three times by `ahsare run`, each time with the Python helpers it asks for:

- `modules::bundle_from` reads every file of the program, so that an error names its own file and line, and drops what it read.
- The run reads the joined text again (`AhsareInterpreter::read`).
- `prove_report::proof_race_allowed` reads it a third time, with its contract and loop lines kept, to see whether it has any.

And the run lowered the whole program to the hashed form of `ahsare_ast` only to find which function starts it.

Now:

- The loader keeps what it read of a program of one file (`parser::keep_read`), and the run takes it when its text and the switches that change a reading (`desugar::reading_switches`: counted steps, the tool read-ahead, `ahsare why`, kept marks) are the same (`parser::take_read`). A text with a contract, example or loop word is not kept: what proving finds goes into how it is read.
- `proof_race_allowed` answers no without reading when the text has none of the words that start a contract or loop line.
- `run_source` finds the starting function among the functions as written.

Measured (fastest of 5, ms, `main` / new, `AHSARE_NATIVE=0`): `07_argparse.py` 11.5 / 6.5, `edge_dt.py` 12.5 / 7.2, `30_dates.py` 8.0 / 4.9, `02_pathlib.py` 7.7 / 5.0; all 268 `.py` programs of `bench/habits`, `bench/everyday`, `bench/pyspeed` and `bench/loops` 2277 / 2193, none slower beyond 0.1 ms, every output the same. Instructions (callgrind) of a four-line `try/except` program: 12.4 M / 8.3 M.

Checked: `cargo test -p ahsare-lang --lib`, among them three tests of the kept reading (taken once, only for its own text, thrown away when a switch changed, never for a text with contract lines); every `ahsare-cli` test file one at a time; the tool read-ahead tests caught a first version that did not compare the switches.
