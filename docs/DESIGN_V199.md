# Ahsare 0.4: lists of `True` and `False` held as bytes in built programs

> **Türkçe özet:** Derlenen programlarda yalnız `True`/`False` tutan, sadece yerinden okunup yazılan, `len` ile ölçülen ya da `for` ile gezilen betik listeleri (eleme dizileri, ziyaret işaretleri) artık eleman başına 16 baytlık kutu yerine 1 baytlık dizi olarak tutuluyor. Kavrayışların listeye ekleme adımı da satır içine alındı.
> - **Ölçülen.** loops/sieve.py derlenmiş 82 → 13.6 ms (yorumlayıcı 33, Python ~1000); bellek 48 MB → 3 MB.
> - **Sınır.** Yalnız betiğin en üstünde `[True for i in range(n)]`, `[False] * n` gibi doldurulan listeler. Liste yazdırılır, dilimlenir, bir fonksiyona verilir ya da başka bir yolla kullanılırsa eskisi gibi tutuluyor; fonksiyonların kendi yerel listeleri bu ilk adımda yok.

Not released yet: in `main` after 0.4.0-alpha.13.

## Why

`bench/loops/sieve.py` built took 82 ms against 33 ms in the interpreter. Its three million flags were 16-byte values: 48 MB to fill and walk, and the time went to the memory, not to instructions (`callgrind`: 320 million instructions; the comprehension's push alone 90 million).

## How

**Pushes in place.** A comprehension's element goes into its list through `ahs_q_push_move` (aot_fast.c), which stores in place while the list has room and calls `ahs_list_push_move` otherwise.

**Byte lists.** Before emitting, `packed_bool_names` (aot_dyn.rs) picks the script names that can be held as bytes:

- every value given the name is a fill, `[b for i in range(s, e)]` or `[b] * n` with `b` a literal `True` or `False`, in a statement of the script's top level;
- every use reads an element (`xs[i]`), sets one with a value that is always `True` or `False` (a literal, a comparison, `not`, `and`/`or`/`a if c else b` of such values, an element of another such list), takes `len(xs)` or walks it with `for x in xs`;
- no function gives the name a value or has a name of that spelling (parameter, loop name, local), and no function that `par` made reads it.

Such a name is `static uint8_t *pk_<name>` and `size_t pk_<name>_n`. A fill allocates and sets the bytes (`ahs_pk_fill`, with the checks of a range or of `*`); a read is `pk[i] != 0`, a `Bool`; a write stores the truth of the value; positions go through `ahs_pk_at`, which takes any position below the length at once and otherwise asks `ahs_resolve_index`, so a negative position, a `Bool` position and the errors (`list index out of range`, `list assignment index out of range`, a non-number) are those of a list. A function reading the name checks first that the script has bound it, as for any script name. A count that is not a plain whole number makes the list as before and copies it into bytes. Nothing changes for any other list.

## Measured

Built, cpu ms (least of 7) and instructions, against main 7d14173: sieve 82.2 → 13.6 (instructions 0.29), binary 0.23 of its size. The other bench programs build to the same output and time.

## Checked

- 200 random programs (`stability/pg.py`): fills by range and by `*` (with negative and `True` counts), reads and writes at negative and out-of-range places inside `try`, `Float` and `Bool` places, `for` with `break`/`continue`, `while`, `len`, functions that read the list and functions that set it through `global`, refills, a sieve, and lists used in other ways: Python, the interpreter without and with machine code and the built program print the same for all 200; 52 of a sample of 60 held their list as bytes.
- `v199_tests.rs`: which names become bytes, and built output under ASan and UBSan equal to the interpreter's.
