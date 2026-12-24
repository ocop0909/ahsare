# Ahsare 0.4: grouping in one step

> **Türkçe özet:** `m.setdefault(k, []).append(v)` ile gruplama artık tek adımda yapılıyor.
> - Bu satır eskiden her öğe için bir yardımcı fonksiyon çağrısı, iki sözlük araması ve bir genel yöntem çağrısı demekti. Şimdi anahtarın listesi yerinde büyüyor; yeni anahtar varsayılan listesiyle birlikte ekleniyor.
> - Satırları gruplayan örnek program 153 ms'den 145 ms'ye indi (Python 122). Gruplama döngüsünün komut sayısı yüzde 14 azaldı.
> - `anahtar in sözlük` sınaması sözlüğü yerinde okuyor.
> - 376 programlık taramada çıktı değişmedi, yavaşlayan yok. 2.600 rastgele programın çıktısı eski sürümle aynı.

Not released yet: in `main` after 0.4.0-alpha.13.

## Why

Grouping rows by a key is among the commonest things a model writes:
`groups.setdefault(key, []).append(value)`. Python programs read it as a call of the prelude's
`__py_sd_push(m, k, d, v)` (DESIGN_V30), which tests `k in m` through the general method path,
stores `d` when the key is new and then pushes through `m[k]`: two searches of the map, a
method looked up by name and a call with a frame of its own, for every element.

## What changed

- **`Op::SdPush`.** A call of `__py_sd_push` whose map is a name compiles its key, default and
  value into the call's frame as before, but not the map, then to `SdPush`. For a map that may
  change in place, a text key and a list for the default, it pushes the value onto the key's
  list, or stores the default with the value in it for a new key, in one search, and jumps
  over the call. In every other case (another kind of value under the key, a key that is no
  text, a default that is no list, a map shared under Ahsare's rules) it copies the map into
  the frame and the call does the statement as before, with its own errors. Machine code
  takes it through the fast case, as `MapBump`.
- **`key in map`** with a text key is answered where the method is read (`meth_call`), before
  the general method table.
- `ModK` (`(x % k + k) % k` with a literal `k`, DESIGN_V8) writes out `rem_euclid` for its
  positive `k`: the new arm in `vm_run_from` had made the compiler call it out of line.

## Numbers

Release build, cloud machine, median of 15 interleaved runs, ms:

| program | before | after | Python 3.13 |
|---|---|---|---|
| `bench/pyspeed/group_rows.py` | 153.0 | 145.4 | 121.5 |
| the rows and the grouping alone | 138.5 | 127.8 | 114.8 |

Instructions (callgrind): the rows and the grouping 912M before, 786M after; the rows alone
440M before, 439M after.

## Checked

- The 376 bench programs, before against after: no output changed, none moved by more than 8%.
- 1,200 random programs of `m.setdefault(k, d).append(v)` (maps empty or holding a number or a
  list, keys that are texts, numbers, tuples, Bools and texts beginning with the mark byte,
  defaults `[]`, `[7]`, `set()`, `()` and a named list, names sharing the map, in a function and
  at the top): the same output and error reports as before, also with machine code at every
  first pass and with every comprehension on threads.
- 1,400 random Python programs: the same output and full error reports as before, also with
  machine code at every first pass. 250 random parallel comprehensions: the same.
- The library tests and three new ones in `v112_tests.rs`.
  `v109_tests::functions_hot_on_threads_get_machine_code` now also counts the machine code the
  threads of a parallel comprehension made (it failed now and then when the test thread was
  not the one that compiled).
