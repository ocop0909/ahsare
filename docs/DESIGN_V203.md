# Ahsare 0.4: built word counts without a list of words and with one search

> **Türkçe özet:** Derlenen programlarda kelime sayma iki kat hızlandı.
> - **Yapılan.** `for w in metin.split():` döngüsü artık önce bütün kelimelerin listesini kurmuyor; kelimeleri döngü ilerledikçe tek tek üretiyor, bir geçişte bırakılan kelime bir sonraki üretilmeden gidiyor. `d[w] = d.get(w, 0) + 1` satırı sözlüğü iki kez değil bir kez arıyor. Metin bölünürken ASCII karakterler çözülmeden tanınıyor.
> - **Ölçülen.** 200 dosyalık kelime sayımı (`bench/parallel/wc.py`), derlenmiş: dört çekirdekte 0,31–0,39 s'den 0,15–0,16 s'ye, tek çekirdekte 0,79–0,97 s'den 0,27–0,34 s'ye (Python 0,55 s). Komut sayısı 380 milyondan 195 milyona.

Not released yet: in `main` after 0.4.0-alpha.13.

## Words one at a time

A built `for w in text.split():` (no separator) holds the text (`ahs_split_src`, which stops as `split` does on a value that is no text) and takes the next word from a position (`ahs_split_next`) at the top of each pass. A text never changes, so the words are the ones the whole split gives, and the loop's count, `break`, `continue` and the loop limit (checked once a word is found, as the list loop checks once an element is there) behave as before. Without the list, the word a pass drops is freed before the next is made, so the allocator hands the same block back: the list of 30,000 words per file was most of what the program spent in `malloc` and `free`. A loop whose call is worked out ahead on threads keeps the list (`find_par_loop`).

## One search

`d[k] = d.get(k, dflt) + add`, with names or literals for `k`, `dflt` and `add`, is one call, `ahs_map_bump`: on a map no other value holds, one search; found, the value plus `add` is stored in place; not found, `dflt` plus `add` goes in under a key of its own. Anything else, a map with a second holder or a value that is no map, runs the `get`, the sum and the store as written, with the same errors.

## Splitting

`ahs_ws_at` answers a byte below 0x80 without decoding it (space and `\t` to `\r`), for the loop and for the whole `split()`; other characters go through `ahs_is_ws` as before.

## Measurements

4-core cloud machine, built, seconds: `bench/parallel/wc.py` four threads 0.31 to 0.39 against 0.15 to 0.16, one thread 0.79 to 0.97 against 0.27 to 0.34; `wc_loop.py` four threads 0.34 to 0.37 against 0.14 to 0.15, one thread 0.64 to 0.65 against 0.30 to 0.34; Python 0.55 and 0.68. Ten of the files, one thread, instructions (callgrind): 380 million against 195 million.

## Checks

- `v203_tests.rs`: the built program takes words one at a time and counts in one step; white space of every kind, `break`, `continue`, a name the loop sets, nested loops, counts of texts, numbers, Floats and added texts, a map with a second name, sums past 64 bits, and the errors of a value with no `+ 1`, a list with no `get` and a number with no `split`, print what the interpreter prints, on one thread and forced onto four.
- 200 random programs of split loops and counts (`pargen/gen20.py`): built against the interpreter forced onto four threads, the same, and under AddressSanitizer and UndefinedBehaviorSanitizer the same; the interpreter against Python, the same.
- The runtime compiles with `-Wall -Werror` as on Linux, as on macOS (`AHS_TLS_SLOW`) and on one thread (`AHS_PAR_OFF`).
- The full set of tests of the language crate.
