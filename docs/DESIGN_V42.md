# Ahsare 0.4, forty-second round: comprehensions, literals and changing methods in machine code

> **Türkçe özet:** Bütün programı makine koduna taşıma planının üçüncü aşaması. Liste üreteçleri (`[x * 2 for x in xs if x % 3 == 0]`), yazılı liste ve sözlükler (`{"id": i, "puan": p}`), listeyi ya da sözlüğü değiştiren yöntemler (`pop`, `remove`, `insert`, `sort`…) ve bir listenin koşul olarak sınanması (`while xs:`) artık yorumlayıcının ağaç yürüyücüsünde değil, komut listesinde ve makine kodunda çalışıyor. Küçük sözlükler bir bellek ayırma daha az yapıyor.
> - **Ölçülen** (11 çalıştırmanın ortancası, işlemci süresi, ms, önceki `main` / yeni / Python 3.13): `[x * 2 for x in xs if x % 3 == 0]` döngüsü 204 / 41 / 91; döngüde sözlük yazımı 180 / 126 / 82; `while xs: xs.pop()` ve `d.pop(k)` 149 / 133 / 120; groups 66 / 62 / 89; mapbuild 390 / 377 / 535.
> - **Sınır.** Döngüde sözlük yazımı ve `pop` örneği hâlâ Python'dan yavaş (süre bellek ayırmada ve yardımcı çağrılarda); concat ve wordfreq %3-4 daha fazla iş yapıyor (daha büyük komut listesinin derlenmesi).

Not released yet: in `main` after 0.4.0-alpha.9.

## Why

After the second stage (DESIGN_V40) the patterns that still ran in the tree walker were found by listing every `Tree` instruction of the benchmark programs and by timing small Python-style programs against Python: a comprehension with a test (2.0 times Python's time), a map written out in a loop (1.7 times), `while xs: xs.pop()` and `d.pop(key)` (1.2 times). A comprehension was one tree-walker expression however many elements it made, so neither the instruction list nor machine code saw its loop; a written-out list or map, and a method that changes its target, were tree-walker expressions too, and a list used as a test (`while xs`) was a hand-over in machine code, which kept such loops out of it.

## What changed

### Comprehensions are loops of instructions (`vm.rs`)

`[item for var in source if cond]` with one name becomes `CompPrep`, `CompNext`, the test and the item as ordinary instructions, `CompPush`, `CompMore` and `CompEnd`. As `eval.rs` does it: a range's two ends are checked as they are worked out and the range's size against the limit on built lists; any other source becomes a list first; the count of elements is checked against the limit on loop passes before the first one; the comprehension's own places are emptied after each element; the list is made with room for every element when there is no test (`Items::first`, as `list::Builder`). A literal for every element is still built in one step by `eval.rs`. An element that fails leaves its name in place for the error report, which therefore shows the same values as before.

### Lists and maps written out, and methods that change a name (`vm.rs`)

`[a, b, c]` becomes `ListNew` (the values in order, then one list); `{"k": v, ...}` whose keys are literals becomes `MapNew`, its keys made once when the list is built. A method that changes its target (`xs.pop()`, `m.remove(k)`, `xs.insert(0, v)`, `xs.sort()`) on a plain name becomes `MutM`: the arguments first, then the name, then `stdlib::mutate_list`, the function the tree walker calls.

### Machine code (`vmjit.rs`, `vmjit_cg.rs`)

Fast cases for the next element of a comprehension, adding an element, making a list or map, a changing method and the test of any value (`while xs`, `if m`). A changing method that fails keeps its error for `vm.rs`, which reports it without running the method again (it has already changed its target as far as it got).

### Maps keep no insertion counts until they need them (`dict.rs`)

A map counted when each key came in, in a second vector beside its entries, for maps walked in insertion order (DESIGN_V31). Until a key is taken out from the middle or the entries are sorted, that order is the entries' own, so the counts are now made only then (`track`): a small map costs one allocation less.

## Measured

Median of 11 interleaved runs (21 for the last two rows), processor time in ms, `ahsare run` with `AHSARE_NATIVE=0`, the build of `main` before the round (69899d6), this round's build and Python 3.13 (median of 7); and processor instructions (callgrind) after against before. The first three rows are small Python-style programs written for this round (a comprehension with a test run ten times over 200,000 numbers; 200,000 maps written out and read back; 300,000 `pop()` and 100,000 `d.pop(key)`):

| Program | Before | After | Python | Instructions |
| :--- | ---: | ---: | ---: | ---: |
| comprehension with a test | 204 | 41 | 91 | 0.37 |
| maps written in a loop | 180 | 126 | 82 | 0.62 |
| `pop` | 149 | 133 | 120 | 0.84 |
| `textmap/groups` | 66 | 62 | 89 | 0.91 |
| `textmap/mapbuild` | 390 | 377 | 535 | 0.96 |
| `collections/nested` | 8.8 | 7.4 | | 0.78 |
| `textmap/wordfreq` | 63 | 65 | 84 | 1.03 |
| `textmap/concat` | 28 | 29 | | 1.02 |

The eleven loop programs, `bench/fill` and `bench/pyspeed` are within 0.7% in instructions; `fill/append` does 3% less. With machine code off (the interpreter alone, as in the browser build) the loop programs are within 0.2%: the new instructions keep their larger cases out of the interpreter's loop, which grew 9% slower on `mandel` when they were written inside it.

A comprehension does not ask for machine code itself (a compilation costs about as much as fifteen million instructions, more than a comprehension run once gains); inside a loop that has machine code it is machine code too. A list that a compilation made nothing for is compiled again when asked from a place not tried before (a loop the run had not reached), up to the usual six tries.

## Checked

The build of `main` before the round against this one, and this one with machine code off, from the first pass and by default; exit status, output and error output byte for byte: 8,150 programs of a new generator (`comp_gen.py`: hot loops with comprehensions, written-out lists and maps, changing methods, values as tests, failing elements and calls caught and not), 5,850 of them with the full error report (`= here` lines) compared too; 2,600 method programs (`meth_gen.py`), 2,600 text and map programs, 1,000 programs with function values and classes, 106 repo programs, 3,708 edge programs, 14,928 limit programs, 2,000 random programs, 192 habit programs (same rows); machine code off against eager and default on the edge programs and 600 generated programs. Differences: two generated programs the build before needed more than 60 seconds for (62 and 75 s; the same output given more time) and out-of-memory byte counts (known). `cargo test -p ahsare-lang` 504 passed; workspace clippy; build without the `jit` feature; browser build 153 checks, 0 failures.

## Next

Every function compiled on its first calls; the common fast cases (reading a map by a text key, the next item of a list of values, a method on a text) written as machine code instead of a call; fewer allocations per map.
