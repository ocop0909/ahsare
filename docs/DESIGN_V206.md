# DESIGN V206: a list or map in a field of an object changed in one step

> **Türkçe özet:** `self.items.append(x)`, `self.seen[k] = v` (ve `+=`), `self.stack.pop()` gibi bir nesne alanındaki listeyi ya da sözlüğü değiştiren satırlar artık tek bir talimat; önceden her biri ağaç yorumlayıcısına düşüyordu. Makine kodu `append` ve `self.d[k] = v` için hızlı yolu doğrudan çağırıyor.
> - **Ölçülen.** Nesneye ekleyen döngü 69 → 35 ms (Python 45); karışık alan işlemleri 82 → 67 ms (Python 51); 120 gerçekçi rastgele programın toplamı 2.730 → 2.556 ms (Python 3.826).
> - **Sınır.** Yalnız bir adlı yerin (yerel ad ya da betik adı) tek bir alanı: `self.a.b.append(x)` ve `xs[i].items.append(x)` eskisi gibi.

Not released yet: in `main` after 0.4.0-alpha.13.

## What was slow

`xs.append(v)` and `m[k] = v` on a name are instructions of their own (`Push`, `IndexSet`,
`MutM`). The same on a field of an object, `self.items.append(v)`, had none: the compiler
handed the whole statement to the tree walker (`Tree`, `TreeSt`), which worked the argument
out again from the syntax tree and walked to the place. In class-based programs, where
nearly every list and map lives on `self`, that was the slowest statement of the method.
Of 120 random programs shaped like real ones (`whole-jit/stability/real_gen.py`), the three
slower than Python all spent most of their time there.

## What changed

Three instructions (`vm.rs`):

- `PushField { p, x, name }`: `name.field.append(v)` / `push`. The value is worked out
  first, as the tree walker does; a list in the field gets it where it is, anything else
  goes the general way (`vm_push_field`, the method's own errors).
- `IndexSetField { p, name, op }`: `name.field[k] = v` and `op=`. The value, then the
  index; then the place, through `mutate_place` with a field step and an index step, a key
  added for `=` and not for `op=`, as `exec_index_set` does.
- `MutMField { dst, x, p }`: any other method that changes a list or map (`pop`, `insert`,
  `remove`, `extend`, `sort`, `clear`, `setdefault`, ...) on a field, through
  `stdlib::mutate_list` as `MutM` does; the field's name is a text constant in the pairs
  table.

Machine code (`vmjit_cg.rs`) calls the fast cases of `PushField` (with `PushAt`'s kind) and
of `IndexSetField` with `=` (with `IndexSet`'s kind: a position a list has, a text or
whole-number key of a map); `effect` names the places each writes, so the rest of the
frame stays known.

## Measured

Wall ms, median of 9, interleaved, main / this:

| Program | Main | This | Python |
|---|---|---|---|
| a method that appends to `self.items` (200,000 calls) | 68.9 | 35.2 | 45 |
| a method with eight field operations (100,000 calls) | 81.6 | 67.4 | 51 |
| `whole-jit/stability` random program r9 | 643 | 503 | 373 |
| 120 random real-shaped programs, total | 2,730 | 2,556 | 3,826 |

## Checked

- 400 random classes whose methods append to, index into, pop from, insert into, extend,
  sort, clear and alias list and map fields, with fields that hold no list, missing
  fields, missing keys and positions past the end caught: each prints what main prints,
  without machine code, with machine code from the first pass and by default.
- 400 random multi-loop scripts (DESIGN_V204's): the same as main.
- 120 random real-shaped programs: the same output as Python.
- The full bench survey with `bench/parallel`: same output, nothing slower.
- `v206_tests.rs`.
