# Ahsare 0.4: sorting by a key in built programs without a list per element

> **Türkçe özet:** Derlenen programlarda `sorted(xs, key=...)`, `max/min(xs, key=...)` ve `xs.sort(key=...)` artık her eleman için ayrı liste kurmuyor; anahtarlar tek düz listeye yazılıyor, tam sayı anahtarlar ve `(a, -b)` gibi tam sayı demetleri düz sayı olarak sıralanıyor. Yalnız tam sayılardan oluşan listeler de `sorted(xs)` / `xs.sort()` ile düz sayı olarak sıralanıyor.
> - **Ölçülen.** pyspeed/keys.py 450 → 48 ms (Python 117-152), tuple_sort 84 → 28.5 ms (Python 39-55), tam sayı listesi sıralama denemesi 345 → 106 ms.
> - **Sınır.** Anahtar bir demet yazılmışsa en çok 8 öğesi satıra açılıyor; düz sayı sıralaması 4 öğeye kadar. Öteki anahtarlar eskisi gibi genel sırayla, yine her elemana liste kurmadan sıralanıyor.

Not released yet: in `main` after 0.4.0-alpha.13.

## Why

A survey of the bench programs built against Python (main 3d710b0) found `pyspeed/keys.py` built at 460 ms against 109 ms in the interpreter and 152 ms in Python: `sorted(data, key=lambda x: -x)` over 300,000 numbers. The parser writes `sorted(xs, key=f)` as `__by([[f(x), x] for x in xs])`; the built program made a two-item list for every element, and then compared keys with `ahs_total_order` in a merge sort of those lists. A profile gave 40% of the time to `malloc` and `free`, 33% to the sort and its compares. `tuple_sort.py` (`pts.sort(key=lambda p: (p[1], -p[0]))`) made a third list per element for the key tuple.

## How

**One flat list.** When the argument of `__by`, `__maxby` or `__minby` is a comprehension of pairs, the emitter writes each key and then its element straight into one list (`Emitter::comp_into_flat`), with room reserved for comprehensions over a range. When the key is written as a tuple of 1 to 8 items, `(p[1], -p[0])`, its items go into the list in its place, and no tuple is made: a row is `w` key items and then the element. The runtime's `ahs_by_rows(flat, w)` and `ahs_best_by_rows(flat, w, want_min)` give the result; a row of `w` items orders as the tuple of them would (item by item, by the total order). Their checks are those of `ahs_f_by`: a key of another rank, or a value that orders nothing (NaN), stops the program with the same message.

**Plain numbers.** When every key is an `Int`, the keys and their positions are sorted as `int64_t` (insertion below 17, merge above, a merge skipped when the halves are already in order); when every key is a row, or a list, of the same 1 to 4 `Int`s, as rows of `int64_t`. Both are stable, as the sort by the total order is. `sorted(xs)` and `xs.sort()` of a list of `Int`s alone sort the numbers in the room of the scratch buffer (two `int64_t` fit in one value) and write them back.

## Measured

Built programs, cpu ms (least of 7) and callgrind instructions, main 3d710b0 → this change: keys 450 → 48 (instructions 0.31), tuple_sort 84 → 28.5 (0.34), a probe sorting 300,000 numbers with `sorted` and `sort` and 200,000 pairs by a tuple key 345 → 106 (0.33). Python 3 on the same machine: keys 117-152, tuple_sort 39-55, the probe 235. The other 90 bench programs build to the same output and time.

## Checked

- 450 random programs (`sorted`, `max`, `min`, `sort` by keys of whole numbers, floats, Bools, texts, tuples, lists, numbers past 64 bits, mixed kinds and errors, `reverse=True`, filters, slices): the new build prints what the old build printed, program for program. Where both differ from Python it is the name of an error a `try` takes (`Exception` where Python says `TypeError`), older than this change.
- `v189_tests.rs`: the emitted C uses the flat form, and built programs under ASan and UBSan print what the interpreter prints.
- Bench survey (old and new build of 90 programs): same output.
