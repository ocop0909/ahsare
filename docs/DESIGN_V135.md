# Ahsare 0.4: sets walked in CPython's order after copies and removals

> **Türkçe özet:** Sayı kümeleri artık Python'un yazdırdığı sırayla yazdırılıyor; kopyalardan, küme yazımından ve silmelerden sonra da.
> - `set(s)`, `s.copy()`, `s | t`, `s ^ t`, `s - t` CPython gibi kuruluyor: tablo aynı boyda ise yerleri olduğu gibi kopyalanıyor.
> - `{1, 2, 3}` yazımı CPython'un sabit frozenset'i iki kez kurmasını izliyor.
> - Silinen üyelerin tabloda bıraktığı boşluklar tutuluyor; sonra gelen üye CPython'daki gibi o boşluğa yerleşiyor.
> - 1.900 rastgele küme programında Python'dan farklı yazdırılan 145 programdan hiçbiri kalmadı. Sayıyla `discard`/`remove` da artık metin anahtarı yazmıyor.

Not released yet: in `main` after 0.4.0-alpha.13.

## Why

Python prints a set in the order of its hash table. Ahsare works that order out when it is
first asked for (DESIGN_V71): it places the members in a table of CPython's size in the order
they came, growing it as CPython does. Three things were left out, and a set printed after
them could come out in another order than Python's:

- a copy (`set(s)`, `s.copy()`, `s | t`, `s ^ t`, `s - t` with few to take out): CPython copies
  the table as it is, places and all, when the new table is the size of the old one; Ahsare
  placed the members again in the order of the walk;
- a written-out set of three constants or more: CPython keeps it as a frozenset that its
  compiler makes again from the first one's walk, and the set is a copy of that one;
- members taken out: they leave a place in CPython's table that the search goes past and that
  a later member takes; Ahsare treated it as free.

## What changed

- `Dict::set_copy` (dict.rs): CPython's `set_copy`. When the copy's table is the size of the
  set's, no member was taken out and every member is a whole number, the copy is the set
  itself (a clone, with its history); otherwise the members go into a table with room for all
  of them in the order of the walk. `set(s)`, `s | s`, `s & s`, the first step of `s | t` and
  `s ^ t`, and `s - t` with few to take out use it. An empty `s` in `s | t` copies `t`.
- `Dict::merge_room`: CPython's `set_merge` makes one table for all the members of `s | t`
  when the copy of `s` would be too full, and puts the members it has into it in the order of
  its table; that is done before the members of `t` are added.
- `habit_set::written_out`: `{1, 2, 3}` is `set(set(set([1, 2, 3]).keys()))`: the frozenset,
  the frozenset made again from its walk, and the set copied from it.
- `Dict::ghosts`: each whole number taken out of a set is kept with when it came in and when
  it went (at most 65,536; past that the walk is worked out as before). The walk of such a set
  (`set_walk_with_ghosts`) is CPython's table worked out step by step: a member that went
  leaves a place the search goes past; a member that comes takes the last such place on its
  way before an empty one, as CPython 3.13 does; the table grows when the places taken,
  members and places left, reach three fifths, and growing drops the places left.
- `Dict::remove_int`: `s.remove(n)` and `s.discard(n)` of a whole number find it by its
  number (DESIGN_V130), with no key text written and read.

Left as before: `s |= t`, `s ^= t` and `s -= t` change the set itself in CPython; in Ahsare
they still make a new one, so a set printed after them may come out in another order.

## Numbers

Callgrind, `AHSARE_JIT_BG=0`, instructions:

| program | before | after |
|---|---|---|
| `sets.py` | 510.8 M | 534.4 M |
| 300,000 numbers, half taken out, 100,000 added with a third taken out | 659.5 M | 647.5 M |

`sets.py` pays about 5% for keeping the 100,000 members `^` takes out. The 391 programs of
`bench/` print the same.

## Checks

- 1,500 and 400 random programs of sets of whole numbers (made from ranges going up and down,
  lists with numbers twice, comprehensions, literals; met, joined, taken from one another;
  members added and dropped), printed whole: 112 and 33 printed differently from Python 3.13
  before, none after.
- 2,000 random programs that also use `|=`, `&=`, `^=`, `-=`, `update`, `union` and the other
  named forms, `clear`, `copy`, `remove`, numbers past 2^61 and next to -1 and -2: 545
  printed differently from Python before, 259 after (the forms that change the set itself).
- The earlier random programs of sets (1,400, also with texts), maps with whole-number keys,
  `defaultdict` and `Counter`, and 1,400 general programs: no program that printed what
  Python prints prints anything else now; with machine code from the first pass the same.
- `v135_tests.rs`, and the library tests.
