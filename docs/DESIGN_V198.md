# DESIGN V198: counts under a pair of numbers in one step

> **Türkçe özet:** `m[(a, b)] = m.get((a, b), 0) + 1` ve `m[k] = m.get(k, 0) + 1` (k bir tam sayı) artık tek adımda: demet yapılmadan, anahtar bir kez yazılıp bir kez aranarak. `m[(a, b)] = v` yeni bir anahtar için anahtarı bir kez yazıyor ve tek aramada ekliyor. Makine kodu, bir metodun okuyup bıraktığı geçici değer yüzünden her turda yorumlayıcıya dönmüyor.
> - **Ölçülen.** bench/pyspeed/pair_counts.py 149 → 62 ms (Python 119). Çiftle sayma döngüsü 88 → 17 ms (Python 69), çiftle doldurma 65 → 48 ms (Python 62), sayıyla ve metinle sayma 46 → 36 ms (Python 98).
> - **Sınır.** Anahtar demetinin öğeleri ad olmalı (`(a, b)`, 2 ile 4 öğe); `(i % 3, j)` gibi işlem içeren demet eski yoldan gidiyor ama anahtar yine bir kez yazılıyor.

Not released yet: in `main` after 0.4.0-alpha.13.

## What was slow

`bench/pyspeed/pair_counts.py` counts under `(a, b)` keys the way Python programs do,
`counts[(a, b)] = counts.get((a, b), 0) + 1`, then fills a map under `(column, row)` keys.
Ahsare took 149 ms against Python's 119. Three things added up:

1. Machine code left the loop on every pass. `get` reads its receiver and arguments where
   they are and leaves them in their temporaries; the next instruction stores into one of
   those temporaries, and machine code, which only stores over a place that holds nothing it
   must free, handed the rest of the pass to `vm.rs`. `vm.rs` asks for machine code again only
   now and then, so about 94% of the passes ran in the interpreter.
2. Each pass made two tuples and wrote the key `(a, b)` out twice, once for `get` and once
   for the store, each time looked over for `True`, `False` and whole `Float`s
   (`map_keys::first_form`) before hashing.
3. A store under a new tuple key went `ahs_step` → `vm_index_set` → `index_store` →
   `walk_place`, where the key was searched for, written again as a new text, copied into the
   map's own text and hashed a second time.

## What changed

1. Machine code (`vmjit_cg.rs`, `prep_write`) empties such a temporary itself (a cold call
   of `ahs_clear`) where it used to leave; a place of the program's own names still leaves.
2. `MapBump`, the one-step form of `m[k] = m.get(k, d) op n` that already existed for text
   keys (`vm.rs`, `bump`), takes a tuple of two to four names as `k` (`Bump::tuple`) and a
   whole-number key. With whole numbers in the tuple, the key is written once into the
   buffer kept for it (`map_keys::with_int_tuple_key`) and searched for once
   (`Dict::find_formless`, which hashes the text as it is: such a key holds no other
   forms). Any other value (a text in the tuple, a value that is no whole number, a map
   another name shares) takes the statement as written, as before.
3. `Dict::place_formless` finds or adds a key in one search and one hash, copying its text
   only for a new entry. A store under a tuple of whole numbers uses it in the fast case of
   `IndexSet` (`vm.rs`, `FK_ISET`) and in `walk_place`, so it no longer leaves machine code;
   `get`, `in` and reads under such a tuple use `find_formless`.

## Measured

Wall ms, least of 7, `ahsare run` without built programs, against main 29977d4:

| program | main | new | Python 3.13 |
|---|---|---|---|
| pyspeed/pair_counts.py | 149.0 | 61.7 | 118.9 |
| counting under `(a, b)` with `get`, 300,000 passes | 87.8 | 16.7 | 69.3 |
| filling a map under 200,000 new `(c, r)` keys | 65.0 | 48.2 | 62.2 |
| counting under a number and under a text with `get` | 46.0 | 36.4 | 97.9 |

Instructions (callgrind, one core): the counting loop 1,105M → 216M, the filling loop
523M → 317M.

## Checked

- 400 random programs (`m[k] = m.get(k, d) op n` and plain stores under tuples of 2 to 4
  names and single names holding whole numbers, Bools, whole and other Floats, numbers past
  64 bits, texts and `None`; maps that are `{}`, `Counter`, `defaultdict(int)`, or start
  with `(True, 2)`-style keys; a second name for the map; defaults that are texts or
  Floats; errors raised by `+`): all print what Python prints, without machine code, with
  machine code from the first pass and by default, as with main.
- 500 programs of `stability/real_gen.py` and `hard_gen.py` in four engine modes: no new
  difference.
- The full bench survey, with `bench/parallel`: same output.
- `v198_tests.rs`.

## Left

- A tuple key with an expression in it (`m[(i % 3, j)] = m.get((i % 3, j), 0) + 1`) makes its
  tuples as before.

## A later step: `m[k] += n`

`m[k] += n`, `-= n` and `*= n` with an Int literal `n`, or a name `n` that holds a whole
number when the statement runs (`Bump::rhs_name`; the same for `m[k] = m.get(k, d) + n`),
take `MapBump` too (`bump`, with no
`else` value): a key the map has, holding a whole number, is changed where it is, in one
search, under a text, a whole number or a tuple of two to four names; a key the map has not
takes the statement as written, so a `defaultdict` or a `Counter` makes it there, and a
plain map raises Python's error.

Wall ms, least of 7: counting words with `c[w] += 1`, a `defaultdict(int)` and a `Counter`
under pairs, 116 → 98 (Python 127); `pyspeed/queue_topo.py` (`indeg[v] -= 1`) 55 → 52
(Python 53); totals under texts by an amount in a name, 115 → 105 (Python 168). 400 random programs of `+=`, `-=` and `*=` under texts, numbers, tuples,
Bools and Floats, in `{}`, `Counter`, `defaultdict(int)`, `defaultdict(float)` and maps that
start with mixed keys, with values past 64 bits, and as many with the amount in a name that
holds a whole number, a Float, a text, a Bool or a number past 64 bits: none that matched
Python before differs now, in all three engine modes; the full bench survey prints the same, and its
instruction counts for the programs that moved in wall time are the same.
