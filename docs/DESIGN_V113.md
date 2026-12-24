# Ahsare 0.4: small tuples cost less

> **Türkçe özet:** Küçük demetlerle (tuple) çalışan programlar hızlandı.
> - `itertools.permutations` Python'un kendi adımlarıyla yeniden yazıldı: sekiz sayının 40.320 sıralaması 91 ms'den 28 ms'ye indi.
> - Anahtarı tam sayı demeti olan sıralama (`key=lambda p: (p[1], -p[0])`) anahtarları satır satır karşılaştırıyor: 103 ms'den 43 ms'ye (Python 40).
> - `ahsare` komutu küçük bellek bloklarını mimalloc'tan, büyükleri sistemden alıyor. 300.000 demetlik liste 72 ms'den 54 ms'ye, satır gruplama 140 ms'den 117 ms'ye indi (Python 51 ve 118). Açılış 0,2 ms uzadı.
> - 376 programlık taramada çıktı değişmedi; toplam süre biraz azaldı.

Not released yet: in `main` after 0.4.0-alpha.13.

## Why

After the maps (DESIGN_V107 to V112), the interpreter was behind Python on small idioms that
models write all the time with tuples: a permutation loop six times Python's time, a sort by
a tuple key two and a half times, a list of pairs one and a half times. Profiles showed three
separate causes.

## What changed

- **`itertools.permutations`** (pylib.py) took a recursive helper that copied the taken items
  and the used flags at every step. It now takes Python's own algorithm: a row of positions
  and a count per place, one swap or one turn of a tail per permutation. The order is
  Python's, also for `r` larger than the input and for empty inputs.
- **Sorting by rows of whole numbers.** When every key of `sorted`, `.sort`, `min` or `max`
  by a key is a list or tuple of Ints only (its items are kept as plain numbers), the keys
  are compared as `&[i64]` rows. `total_order` also compares two such lists as rows, so plain
  `sorted(pairs)` of whole-number pairs gains too. It used to read each item out as a whole
  value for every comparison.
- **Small blocks from mimalloc.** The command's global allocator sends blocks of 512 bytes or
  less (a tuple, its items, a text, a map entry) to mimalloc and larger ones to the system's
  allocator. mimalloc's free lists are per thread and short, so making and dropping millions
  of small values, or making them on one core and dropping them on another, costs much less.
  Large blocks stay with the system's allocator because it grows a large list or map without
  copying it; mimalloc alone made `dict_comp.py` 15% slower for that reason. A block always
  goes back to the allocator its size picked; `realloc` moves a block across the line by hand.
  mimalloc is built without transparent huge pages: with them, every run started 0.8 ms later
  (the kernel clears 2 MiB pages on first touch). The browser build and the library keep the
  system's allocator; only the `ahsare` command changes.
- `dict.rs`: a key of up to 16 bytes is compared with two overlapping loads instead of a slice
  comparison (2.4% fewer instructions on map-heavy filters).

## Numbers

Release build, cloud machine, median of 15 runs, ms (`bench/pyspeed`, times in
`dictmake.json`):

| program | before | after | Python 3.13 |
|---|---|---|---|
| `perms.py` | 90.6 | 27.6 | 13.3 |
| `tuple_sort.py` | 102.9 | 43.3 | 40.1 |
| `pairs.py` | 72.0 | 54.1 | 51.1 |
| `group_rows.py` | 140.3 | 117.3 | 117.5 |
| `percent.py` | 110.3 | 99.1 | 136.1 |
| `print(1)` | 2.1 | 2.3 | 9.7 |

All 376 bench programs, fastest of 3 each: 6158 ms before, 6126 ms after; none slower by
more than 8%.

## Tried and left out

- mimalloc for every block: the largest gains (pairs 72 to 47 ms, grouping 140 to 103) but
  0.9 ms more per run and up to 17% slower on programs that grow large lists and maps. With
  huge pages off it lost those gains and kept the losses.
- mimalloc 3: slower than mimalloc 2 on every program measured.

## Checked

- The 376 bench programs, before against after: no output changed.
- 3,276 programs (bench, fuzzers) under the new allocator, also with every comprehension on
  threads: no crash.
- 1,400 random Python programs: the same output and full error reports as before, also with
  machine code at every first pass.
- The library tests, three new ones in `v113_tests.rs` (permutations, row keys, built programs
  the same as the interpreter) and the command's tests that run programs.
