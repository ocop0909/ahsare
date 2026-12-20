# Ahsare 0.4, fiftieth round: `x in xs` and `ps[i].field` without copies in the interpreter

> **Türkçe özet:** Yorumlayıcıda iki sık yazılan şey Python'dan yavaştı. `x in xs` (ve `xs.contains`, `xs.count`, `xs.index`, `xs.remove`) her eleman için iki değer kopyalayıp genel karşılaştırmaya gidiyordu: 20.000 elemanlı listede 2.000 arama 313 ms sürüyordu (Python 87 ms). Artık sayı listesinde sayılar yerinde, diğer listelerde değerler kopyasız karşılaştırılıyor: 12 ms. `ps[i].y = ps[i].y + ps[i].x` gibi bir satır ise komut listesine hiç girmiyor, yavaş ağaç yürütücüde çalışıyordu ve her okumada kaydı kopyalıyordu: 100.000 kayıtta 20 tur 369 ms (Python 212 ms). Artık iki yeni komut alanı yerinde okuyup yazıyor: 133 ms.

Not released yet: in `main` after 0.4.0-alpha.9.

## Searching a list

`in` on a list is `xs.contains(x)`. It, `count`, `index` and `remove` compared each item through `loosely_equal`, which cloned both values and called `eval_cmp("==", ..)` by the operator's name. On a list of plain numbers each item was also built into a `Value` first.

- `loosely_equal` now answers Int, Float, Bool and String pairs directly, with exactly the answers `eval_cmp` gives (`Int == Float` compares `i as f64`, as `eval_cmp` does; NaN equals nothing), and only other pairs go through `eval_cmp`.
- `loose_matches` walks the list where it is kept: an Int list searched for an Int or a Float, a Float list for a Float or an Int, a Bool list for a Bool compare the numbers themselves; every other case compares the items one by one with `loosely_equal`.

## A field of a list item

A statement `ps[i].f = v` (or `op= v`) had no instruction: the whole statement went to the tree walker, which built a vector of steps and walked the place. A read `ps[i].f` was two instructions, `Index` (a copy of the record) then `Field`.

- `FieldSetAt` works out `v`, then `i`, as the tree walker does. When the name holds a list of whole values, `i` is a position it has and the item there is a record with the field, the value goes into the field in place (`store_in_slot`, the same function the tree walker uses). Otherwise the place is walked with `mutate_place` and the steps `[Index(i), Field(f)]`, exactly as before, so every error is the same.
- `FieldAt` reads `ps[i].f` for a name and a literal or name index. A record at that position gives its field without a copy of the record; otherwise the item is read as `Index` reads it and the field as `Field` reads it.
- The JIT treats both as instructions it hands to the instruction list (`sure_step`), and its tables of what an instruction reads and changes list both, so values it keeps in registers are written back first.

## Numbers

Release build, cloud machine, median of three, `AHSARE_NATIVE=0`:

| program | before | after | Python 3.13 |
|---|---|---|---|
| 2,000 × `xs.contains(v)` on 20,000 Ints | 313 ms | 12 ms | 87 ms |
| 100,000 records, 20 × `ps[i].y = ps[i].y + ps[i].x` | 369 ms | 133 ms | 212 ms |

## Checked

- 400 random programs of `in`, `contains`, `count`, `index` and `remove` on Int, Float, Bool and mixed lists, with NaN, -0.0, 2^53 + 1, nested lists, maps and `()`: the same output as the interpreter before this change.
- 300 random programs that read and write fields of list items under `try`, in functions and loops, with indexes out of range, negative, of the wrong kind, items that are maps, Ints and records of another model, missing fields, `+=` on texts, and a second name sharing the list: the same output, caught error messages included.
- Six programs where such a statement fails uncaught inside a function: the same report, `= here`, `= called from` and `= fix` lines included.
- The `ahsare-lang` library tests.
