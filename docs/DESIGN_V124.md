# Ahsare 0.4: comprehensions over lists, and the keys of sorted, max and min, in machine code

> **Türkçe özet:** Bir listenin sayıları üzerinde dönen kavrayış artık her adımını makine
> kodunda atıyor; `sorted`, `max` ve `min`'in `key=lambda ...` ile hesapladığı anahtarlar
> da listelerine makine kodunda ekleniyor.
> - `pyspeed/keys` 105 → 89 ms (Python 116), talimat sayısı %34 azaldı (792M → 519M).
> - `tuple_sort`'ta talimat sayısı %5 azaldı.
> - Çıktılar değişmedi; başka türden eleman, dolan ya da paylaşılan liste eskisi gibi
>   talimat listesine gidiyor.

Not released yet: in `main` after 0.4.0-alpha.13.

## Why

Since DESIGN_V121 and V122 a comprehension over a range runs in machine code, but one over a
list still took each element through the instruction list's own step (`fast`). And
`sorted(xs, key=lambda x: ...)`, `max(..., key=...)` and `min(..., key=...)` already become a
comprehension that collects the keys and the elements (`CompKey`, DESIGN_V42), whose step put
both onto their lists the same way.

## What changed

- **`CompNext`/`CompMore` over a list** that keeps plain numbers or Bools: the item at the
  position the comprehension holds is read in machine code and the position counted in a
  register (`comp_next_item`). A list of whole values, or one whose kind changed, goes to the
  instruction list.
- **`CompKey` in machine code** (`comp_key`): the key and the element go onto their two
  lists, each either a number or Bool in hand into a list that keeps that kind, or a value a
  temporary holds moved into a list of whole values (as `push` does, DESIGN_V46). All the
  checks of both lists (kind, not shared, room) come before either list changes, so a check
  that fails leaves the whole step to the instruction list.

## Measured

Instructions (callgrind, compiling in place), main / new: `pyspeed/keys` 791.7M / 518.7M,
`tuple_sort` 285.2M / 270.7M. Wall time, interleaved, median of 11: `keys` 104.9 → 89.2 ms
(Python 116). The whole survey (302 programs incl. bench/parallel, interleaved): same
outputs; the programs that came out slower had the same instruction counts as before and
were noise.

## Checked

With every compilation on the compiling thread (`AHSARE_JIT_BG=1`): 3,000 `comp_gen`, 600
method and 600 text/map programs against main in three modes; `jitcmp.py` on 3,708 edge and
1,000 generated programs; 600 programs of a new generator (`key_gen.py`: comprehensions over
lists of numbers, floats, Bools, pairs, texts and mixed items, sorted/max/min by six kinds of
key, items appended of another kind) with machine code off, from the first pass, at 7 and as
usual. Only known out-of-memory byte counts differ. `vmjit_tests.rs`:
`comprehensions_over_lists_and_keys_in_machine_code`.
