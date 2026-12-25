# Ahsare 0.4: an `except` line that names a kind, in one step

> **Türkçe özet:** `except ValueError:` gibi tür adı veren bir satırın hatayı alıp almadığı artık tek adımda Rust içinde bulunuyor.
> - Önceden her yakalanan hata için yardımcı Ahsare satırları (metni bölme, tür tablosunu tarama, üst türlere çıkma) yorumlanıyordu: hata başına yaklaşık 16.000 komut.
> - `try_loop` 49 ms'den 21 ms'ye indi (Python 35).
> - Hata metni bir tür adıyla başlamıyorsa (`Division by zero` gibi) eski satırlar aynen çalışıyor; derlenmiş programlar da eski yolu kullanıyor. Hiçbir programın çıktısı değişmedi.

Not released yet: in `main` after 0.4.0-alpha.13.

## Why

A `try` whose handlers name kinds (DESIGN_V26) runs, for each handler, `__py_caught(err,
kinds, table)` of `habit_calls.rs`: Ahsare lines that cut the error's text at `": "`, ask
`__py_known` whether the head names a kind (suffix checks, the program's own classes in
`table`), and climb `__py_parent` until a wanted kind or the top. Interpreted, that is about
16,000 instructions per error taken. `try_loop.py` (an error in one pass of ten) stayed 1.4
times Python's time.

## What changed

- `pyrt.rs`: `__py_catchq(err, kinds, table)` answers 1 or 0 when `err` is a text whose head
  names a kind, by the same steps in Rust (`catches`, `py_known`, `py_parent`), and 2 when it
  is anything else: a text whose head names no kind (`Division by zero`, which `__py_kind`
  reads by its words), a text with letters past ASCII, or a value that is not a text.
- `parser.rs` (`kinds_handler`): each handler first sets a hidden `__py_q<line>` from
  `__py_catchq`; on 2 it asks `__py_caught` as before. The table of the program's classes is
  given to both (`habit_calls.rs`).
- `aot_dyn.rs`: a built program's `__py_catchq` is the constant 2, so built programs ask
  `__py_caught` as they did.

## Numbers

Release build, cloud machine, median of 9 runs (Python of 11), ms:

| program | before | after | Python 3.13 |
|---|---|---|---|
| `try_loop.py` | 48.7 | 20.9 | 35.1 |

The 390 programs of `bench/` print the same; only `try_loop.py` moved more than 8%.

## Checks

- 600 random programs of `try` with one to three handlers naming kinds, tuples of kinds, bare
  `except`, `else`, `finally`, nested `try`, the program's own classes two deep, `raise` of
  each kind with and without a message, and runtime errors (division, index, key,
  conversion, attribute): the same output as before as instructions, with machine code from
  the first pass, and built (120 of them); the same as Python where the old build was.
- 1,400 other random programs: no change.
- `v131_tests.rs`: handlers take the kinds Python takes; `catches` agrees with the written
  helper on kinds, classes of the program, parents, and leaves texts with no kind to it.
