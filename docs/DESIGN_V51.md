# Ahsare 0.4, fifty-first round: a built list makes room before its front

> **Türkçe özet:** `ahsare build` ile derlenmiş programda `xs.insert(0, v)` her seferinde bütün listeyi bir yer kaydırıyordu: 50.000 kez başa eklemek 330 ms sürüyordu (yorumlayıcı 171 ms, Python 210 ms). Artık başta boş yer yoksa liste bir kez, kendi uzunluğu kadar boş yerle yeni bir alana taşınıyor; sonraki başa eklemeler hiçbir şeyi kaydırmıyor. Aynı program 3 ms.

Not released yet: in `main` after 0.4.0-alpha.9.

## What changed

Round forty-seven (`docs/DESIGN_V47.md`) gave a built list free slots before its first item (`off`), left by `pop(0)`, and let `insert(0, v)` use them. A list that only ever grew at the front had no such slots, so every `insert(0, v)` moved every item.

Now `ahs_mm_insert`, asked to insert at position 0 into a list of 32 items or more that has no free slot in front, moves the items once into a new allocation with as many free slots before them as there are items, then takes one of them. The next `len` inserts at the front move nothing. Each move of `n` items buys `n` free inserts, so inserting at the front costs a constant amount per insert however long the list is.

Nothing else changed: the free slots in front are the same `off` that `pop(0)` leaves, so freeing the list, `push` (which moves the items back when the end is full), copying a shared list and every read work as they did. Shorter lists keep moving their items, which is cheap.

## Numbers

Release build, cloud machine, median of three:

| program | before | after | `ahsare run` | Python 3.13 |
|---|---|---|---|---|
| 50,000 × `xs.insert(0, i)` | 330 ms | 3 ms | 171 ms | 210 ms |

## Checked

- 200 random programs that use a list from both ends (`insert(0, ..)`, `push`, `pop(0)`, `pop()`, an insert in the middle, reads of the second and the second-to-last item, slices, sorting, a second name sharing the list and changing it, a bad position under `try`) with lists of 40 to 3,000 items: built and interpreted output the same.
- 30 of them and the timing program built with ASan, UBSan and leak detection: clean.
- The 40 queue programs of round forty-seven: the same output.
- The `aot` lang tests and `scripts/native_equivalence.py`.
