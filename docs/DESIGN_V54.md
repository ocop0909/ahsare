# Ahsare 0.4, fifty-fourth round: whole-number map keys without `printf` or allocation in built programs

> **Türkçe özet:** `ahsare build` ile derlenmiş programda sayı anahtarlı sözlük, örneğin bir küme gibi kullanılan `seen[k] = true` ve `k in seen`, yorumlayıcıdan yavaştı: 200.000 ekleme ve 200.000 arama 106 ms sürüyordu (yorumlayıcı 67 ms, Python 58 ms). Sebebi her aramada anahtarın `printf` ile metne çevrilmesi ve bellekte yeni bir metin açılmasıydı. Artık anahtar bir tabloyla yazılıyor ve arama için yığında tutuluyor: 40 ms.

Not released yet: in `main` after 0.4.0-alpha.9.

## What was slow

Map keys that are no texts are kept as texts (`docs/DESIGN_V30.md`): a whole number is the byte 0, `i`, and 16 hex digits. In built programs every `m[k]`, `k in m`, `m.get(k, d)` and `m[k] = v` with a number `k` called `ahs_key_owned`, which wrote the digits with `snprintf("%016llx")` into a new text, searched, and freed the text. Profiling the set program showed `printf` internals and `malloc`/`free` taking more than half the time.

## What changed

- `ahs_hex16` writes the 16 digits from a table; `ahs_key_int` and the Float key use it.
- `ahs_key_borrow` writes the key of a whole number (an Int, a Bool, or a whole Float, exactly as `ahs_key_enc` would) into a buffer on the caller's stack, as an immortal text, so releasing it does nothing. Lookups (`ahs_index`, `ahs_place_index`, `ahs_m_get`, `contains`) use it; any other key still goes through `ahs_key_owned`.
- A borrowed key never goes into a map: when `m[k] = v` finds no entry, `ahs_place_index` makes an owned key for the new entry.

## Numbers

Release build, cloud machine, median of three:

| program | before | after | `ahsare run` | Python 3.13 |
|---|---|---|---|---|
| 200,000 `seen[k] = true`, then 200,000 `i in seen` | 106 ms | 40 ms | 67 ms | 58 ms |

## Checked

- 250 random programs that set, read (with `else`, `get` and `try`), test, count into and remove keys that are Ints (0, ±1, the largest and smallest), whole and other Floats (1.0, -0.0, 1.5, 9e18, 1e300), Bools, texts, lists and `()`, and change a copy of the map: built and interpreted output the same, including about 530 caught "Key ... not found" messages.
- 25 of them built with ASan, UBSan and leak detection: clean.
- An uncaught missing key stops the built program with the interpreter's message.
- The `aot` lang tests and `scripts/native_equivalence.py`.
