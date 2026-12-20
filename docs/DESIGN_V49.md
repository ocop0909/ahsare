# Ahsare 0.4, forty-ninth round: a built map loses a key in constant time, and a crash under `try` is gone

> **Türkçe özet:** `ahsare build` ile derlenmiş programda `m.remove(k)` her seferinde haritanın geri kalanını kaydırıyor ve arama tablosunu baştan kuruyordu: 100.000 anahtarlı bir haritadan yarısını silmek bir dakikada bitmedi (Python 0,034 sn). Artık silinen anahtarın yerine son anahtar geçiyor ve tablo yerinde düzeltiliyor: aynı program 0,068 sn. Bu işi sınayan rastgele programlar eski bir çökmeyi de buldu: `try` altında `[k for k, v in m]` gibi iki isimli bir liste kurgusu "internal error: unbalanced value roots" diyerek duruyordu. O da düzeldi.

Not released yet: in `main` after 0.4.0-alpha.9.

## Removing a key

A built map keeps its entries in the order they were added, with a hash table of their positions (linear probing). `ahs_mm_remove` closed the gap with two `memmove`s and threw the table away, so the next lookup hashed every key again. Removing half of a 100,000-key map, one key at a time, cost a full table build per key and did not finish in a minute.

Now a map of more than 64 entries that already has its table removes in constant time (`ahs_map_take`):

1. The key's slot leaves the table by backward-shift deletion: the entries after it in the same run move back when their home slot allows, so no later search stops early at an empty slot.
2. The last entry moves into the gap, and its slot in the table is changed to the new position.
3. The map is marked unsorted unless the removed entry was the last one. Every place that reads a map in sequence already calls `ahs_map_sort`, which puts the entries in key order first, so programs see the same order as before.

Maps of 64 entries or fewer keep the old way (they are searched entry by entry up to 8 entries, and a gap closed by `memmove` keeps them in order, which saves a sort).

## The crash

A comprehension with two names (`[k for k, v in m]`) unpacks each item into a temporary and then declares the two names. Under a `try` (where values are rooted, so a caught error can release them) the end of each round released the temporary first and the names after, while the roots are a stack: the temporary was not on top, and the program stopped with `internal error: unbalanced value roots`. The names now leave first. Both `emit_comprehension` and `emit_range_comp` had the same order.

## Numbers

Release build, cloud machine, clang 18:

| program | before | after | Python 3.13 |
|---|---|---|---|
| 100,000 keys, remove every second | over 60 s | 68 ms | 34 ms |

## Checked

- 250 random programs that fill maps of 70 to 2,000 Int and text keys, remove keys (some missing, under `try`), share a map and change the copy, read keys with `else`, and list keys and values: built and interpreted output the same. Before the crash fix 21 of them stopped with the roots error; afterwards 0 differ.
- 34 of them, and a 200,000-step program that adds and removes keys at random over 10,000 keys, built with ASan, UBSan and leak detection: clean, same output as the interpreter.
- Two new programs in `aot_dyn_fast_tests.rs`: the comprehension under `try`, and removals from a large map with a shared copy.
- The `aot` lang tests and `scripts/native_equivalence.py`.
