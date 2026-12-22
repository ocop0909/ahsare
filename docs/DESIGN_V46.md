# Ahsare 0.4, forty-sixth round: maps built in one step, quick changing methods, nothing freed one by one at the end

> **Türkçe özet:** Bütün programı makine koduna taşıma planının dördüncü aşaması. Yazılı bir sözlük (`{"id": i, "puan": p}`) artık anahtarları bir kez hazırlanmış olarak tek adımda kuruluyor; `xs.pop()` ve sözlükten anahtar çıkarma kısa yoldan gidiyor; bir sözlükte duran listeye ekleme (`gruplar[k].push(i)`) ve bir metne her türlü değerin eklenmesi (`"{x == 0}-{y / 2.0}"`) makine kodundan çıkmıyor; makine kodu verildikten sonra ulaşılan döngüler her geçişte yorumlayıcıya dönmüyor. `ahsare run` programın sonunda tuttuğu listeleri ve sözlükleri tek tek geri vermeden çıkıyor (bellek bir seferde sisteme dönüyor).
> - **Ölçülen** (11 çalıştırmanın ortancası, işlemci süresi, ms, önceki `main` / yeni / Python 3.13): döngüde sözlük yazımı 118 / 75 / 78; `while xs: xs.pop()` ve `d.pop(k)` 127 / 113 / 119; groups 57 / 50 / 89; joinsplit 83 / 78 / 125.
> - **Sınır.** Döngüde sözlük yazımı ve `pop` örneği Python'un ancak biraz önünde; süre artık çoğunlukla bellek ayırmada (Python'un küçük nesne havuzu daha hızlı).

First released in 0.4.0-alpha.10.

## Why

After the third stage (DESIGN_V42) two Python-style programs were still slower than Python: 200,000 maps written out in a loop and read back (1.55 times Python's time) and `while xs: s += xs.pop()` with `d.pop(str(i))` (1.1 times). Listing the instructions machine code handed back to `vm.rs` in the benchmark programs found two more: `groups[key].push(i)` (267,000 times in `textmap/groups`) and a text joined with a Bool (`"{i % 2 == 0}"`, 67,000 times in `textmap/joinsplit`). A profile of the map program showed a quarter of its instructions spent after the program's last line, freeing the 200,000 maps one by one.

## What changed

### A written-out map in one step (`vm.rs`, `dict.rs`)

The keys of `{"k": v, ...}` are made into texts once, when the instruction list is built, together with whether a key comes twice and whether the keys are in order. A map whose keys are all different is then made from its entries in one step (`Dict::from_unique`): one allocation for the entries, exactly as many as there are, and no search for each key. A map with a key written twice is built as before (the later value wins, in the first key's place).

### A key stored once (`dict.rs`)

`m[key] = v` searched the map twice when the key was new (once to find it missing, once to add it) and worked out the key's hash twice. `Dict::put` searches once and keeps the hash.

### Quick `pop()` and map `remove` (`vm.rs`)

In the fast case of a changing method, `xs.pop()` on a list that has an item and `m.remove(key)` (what `.pop(key)` of a `.py` file comes to) with a text key the map has are done directly, without building the argument list and dispatching on the method's name. Anything else (an empty list, a missing key, another method) is `stdlib::mutate_list`, as before, with its errors.

### Lists kept in maps, and any value inside a text (`vm.rs`, `vmjit.rs`, `vmjit_cg.rs`)

`groups[key].push(v)` (`Op::PushAt`) has a fast case of its own: when the map has the key and its value is a list below the limit on built lists, the item goes into it where it is; the entry is found once and a copy of a shared map keeps the entries in their places. A text joined with a value that is neither a text nor a whole number (a Bool, a number with a point) is shown as `vm.rs` shows it (`to_observable_string`) inside the fast case, instead of leaving machine code.

### Loops reached after the list got machine code (`vmjit_cg.rs`)

A `for x in xs` loop whose list place held no list when the list of instructions was compiled (the compilation happened while an earlier loop of the same script ran) was handed to `vm.rs` on every pass, for the rest of the run. It now takes the fast case for the next item, which works on any list; a compilation again for such a loop was tried and dropped, because it costs more than most such loops gain (`loops/wordcount`, whose second loop has 997 passes, did 7% more work).

### Nothing freed one by one at the end of `ahsare run` (`run.rs`, `run_auto.rs`)

`ahsare_lang::set_run_ends_process(true)` tells `run_source` that the process ends right after the run; the interpreter, with every list, map and text the program still holds, is then left to the system, which takes all memory back at once. Only `ahsare run` sets it, on the thread that runs the program (and on both threads of a first run that races the proof). A host that runs many programs (tests, the gateway, `ahsare test`) leaves it off. Nothing a program does is undone or delayed by it: printed lines are already out, files are written as the program runs.

## Measured

Median of 11 interleaved runs, processor time in ms, `ahsare run` with `AHSARE_NATIVE=0`, the build of `main` before the round (420f720), this round's build and Python 3.13 (median of 9; the `textmap` rows as measured in DESIGN_V42); and processor instructions (callgrind) after against before. The first two rows are the small Python-style programs of DESIGN_V42 (200,000 maps written out and read back; 300,000 `pop()` and 100,000 `d.pop(key)`):

| Program | Before | After | Python | Instructions |
| :--- | ---: | ---: | ---: | ---: |
| maps written in a loop | 118 | 75 | 78 | 0.61 |
| `pop` | 127 | 113 | 119 | 0.86 |
| `textmap/groups` | 57 | 50 | 89 | 0.95 |
| `textmap/joinsplit` | 83 | 78 | 125 | 0.95 |
| `textmap/tokens` | 77 | 74 | 166 | |
| `textmap/wordfreq` | 63 | 61 | 84 | |
| `loops/wordcount` | 39 | 38 | | 1.007 |

Of the maps program's 527 million instructions before, 128 million were the freeing at the end; the map built in one step took 177 million more off. The other programs measured (`textmap/concat`, `mapbuild`, `loops/strings`, `records`, `sieve`, `mandel`, `fill/*`, `pyspeed/*`) are within 3% either way. The comprehension program of DESIGN_V42 runs the same instructions (590.7 against 590.5 million) and 2 ms more processor time (40.9 against 38.5): the place of the code moved, as earlier rounds saw (DESIGN_V11).

## Checked

Old build (420f720) against new, exit status, output and errors byte for byte, with `AHSARE_NATIVE=0` (and, for the generated programs, the new build three ways: as it is, machine code from the first pass, no machine code): 1,500 random comprehension programs with full error reports and 800 more with plain ones (`comp_gen`), 600 method programs (`meth_gen`), 600 text and map programs (`tm_gen`), 150 function-value and 150 class programs, 106 programs of the repository, 3,708 edge programs, 2,000 random programs and 14,928 programs at the limits: 0 different (two edge programs and one generated program time out on both builds). Machine code off against from the first pass on the new build: 3,706 edge programs and 600 generated ones, 0 different. The 192 programs of `bench/habits`: the same rows as before. `cargo test -p ahsare-lang`: 516 passed (a new test, `lists_in_maps_texts_and_loops_reached_late_in_machine_code`, covers each new path, with failing cases); clippy; a build without the `jit` feature; the browser build, 153 checks, 0 failures.

## A later step: values moved into a list by machine code

A map, a text or a list that a temporary holds (`rows.push({"id": i, ...})`, `out.push("w{i}")`) went into a list of whole values through the push fast case, a call out of machine code for every item. Machine code now moves it itself when the list is not shared, keeps whole values and has room: the value's 40 bytes are copied into the room and the temporary holds nothing afterwards (`vmjit_cg.rs`, `guard_room` shared with the push of plain numbers). A shared, full or other list is the fast case's, as before.

Median of 21 interleaved runs, processor time in ms, before (this round's first step) / after; instructions after against before: maps written in a loop 76.7 / 72.4 (0.89; Python 78), `textmap/wordfreq` 60.4 / 57.5 (0.93), `textmap/tokens` (0.975); `textmap/groups` and the other programs above unchanged. Checked: 600 comprehension, 400 method, 600 text and map and 150 class programs, the repository's programs, 3,708 edge programs, 2,000 random programs (one differs in the byte count of an out-of-memory message, seed 1873, as before) and 14,928 programs at the limits, old against new: 0 different; machine code off against from the first pass: 3,706 edge, 400 push and 500 generated programs, 0 different; `cargo test -p ahsare-lang` 520 passed, with the new test `values_moved_into_lists_by_machine_code` (a list shared half way).

## A second later step: loops get machine code sooner

A list asked for machine code after 4096 calls or about 32,000 passes of its loops (`vmjit.rs`: two heat per sixteen passes). A pass of a loop does more work than the entry of a call, and loops of 8,000 to 32,000 passes ran in the interpreter although their compilation (one to three milliseconds) paid back sooner, so passes now count four times as much (eight heat per sixteen passes, about 8,000 passes); the threshold for calls is unchanged. Two quicker compilations were tried and dropped: Cranelift's single-pass register allocation halves the time a compilation takes (13 to 7 ms over the showcase's seven) but makes the code slower by up to half again (`loops/collatz` 44 to 71 ms), and asking at 64 or 256 calls made a program of sixty small functions six times slower (9 to 57 ms), all of it compilation.

Median of 15 interleaved runs, processor time in ms, before / after: `examples/showcase/showcase.ahs` 68.4 / 60.5, `loops/records` 18.8 / 17.0, `loops/bubble` 18.2 / 16.7, `loops/calls` 12.7 / 11.5, `fill/grid` 24.7 / 23.0, `fill/table` 38.0 / 36.0, `pyspeed/classloop` 16.1 / 14.9, `textmap/groups` 57.1 / 55.4; the other programs within 2%. A made-up worst case, sixty functions with a loop each, each function called a hundred times with 200 passes (20,000 passes each, so every one is now compiled), takes 33.8 ms against 29.1 (Python 53); with fewer passes per function (`stress`, `stress2`, `stress3` in the round's files) nothing changes.

On the newest `main` (ceef409) the same rows read 70.7 / 62.7, 19.2 / 17.6, 19.8 / 18.0, 14.0 / 12.7, 26.4 / 24.9, 41.1 / 39.3, 16.3 / 15.3 and 60.6 / 57.0. Checked, old against new (only when machine code is asked for changes, so the output must not): 600 comprehension, 400 method, 600 text and map and 150 class programs, the repository's programs (again on ceef409), 3,708 edge programs, 2,000 random programs (seed 1873 differs in the byte count of an out-of-memory message, as before) and 14,928 programs at the limits: 0 different; machine code off against from the first pass on 3,706 edge, 400 list and 500 generated programs: 0 different; the machine-code tests of `ahsare-lang`.

## Next

- Reads of a map by a literal key with a guess of the entry's place, instead of helper calls.
- Every function compiled on its first calls.
- Fewer allocations per small map (the entries inside the map's own block).
- Found on the way, not changed: a `.py` map key that starts with the character 0 (`chr(0) + "s0"`) is shown back as another key (`'0'`), in every engine alike.
