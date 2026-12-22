# Ahsare 0.4: Python programs built to machine code

> **Türkçe özet:** `.py` dosyaları artık `ahsare build` ile makine koduna çevrilebiliyor; önceden hiçbiri çevrilemiyordu (`__py_order` desteklenmiyor hatası). Çevrilen program Python'un yazdığını yazıyor: ondalık sayılar (`0.30000000000000004`, `1e+16`), `None`, tırnaklar, sözlüklerin ekleme sırası, data class satırları. `ord`/`chr`, kümelerde `| & ^ -`, `open(.., "a")`, `sys.exit` de çevriliyor. `ahsare run` aynı programı ikinci çalıştırışta bu ikili dosyadan çalıştırıyor. Sınıflı banka döngüsü 10 ms (Python 59), Dijkstra 32 ms (Python 60), ızgara araması 32 ms (Python 107). Yolda yorumlayıcıda bulunan bir hata da düzeldi: sıfır baytıyla başlayan bir metin anahtarı, hızlı yolda yazılırken kayboluyordu.

Not released yet: in `main` after 0.4.0-alpha.10.

## Why

A `.py` file runs through the Python habit passes and then the interpreter. `ahsare build` refused every one of them: the passes put a call to `__py_order()` at the top (maps keep the order keys came in, as Python's do) and the native runtime knew no such built-in. So the fastest engine Ahsare has was closed to the programs models write most.

## What

The native runtime (`aot_runtime.c`, `aot_fast.c`) learns the built-ins the habit passes emit:

- `__py_order()` switches maps to insertion order: no sort before printing or walking, and a removed key leaves the others in place.
- `__py_str`, `__py_repr`, `__py_out`, `__py_err` lay values out as Python does: `None`, `True`, quoted texts with Python's choice of quote and escapes, floats in Python's `repr` (fixed form for exponents from -4 to 15, `d.ddde±XX` otherwise), lists, maps in order, data classes as `Name(field=value, ...)` in the order the class gives its fields. `print(.., file=sys.stderr)` flushes the normal output first.
- `__py_ord`, `__py_chr` (whole Unicode range), `__py_append` (`open(path, "a")`), `__py_exit` (`sys.exit` with a number, or a message on the error stream and status 1), `__py_now`, `__py_bor`/`__py_band`/`__py_bxor` (`| & ^` on whole numbers, Bools, sets, and `|` on maps) and set difference `a - b`.
- `__py_lib("order")` is the only library call taken; any other is refused at build time with its name.

Keys: a list used as a map key (a Python tuple) is encoded into a reused buffer instead of a fresh text per lookup. A text key that itself begins with the mark byte used for encoded keys now goes the ordinary, encoding way on every fast path, in built programs and in the interpreter. Before, `freq[c] = ...` with `c == "\0"` in a loop that had machine code passed the check for a text key and then stored nothing.

Still refused by the native build, and run by the interpreter as before: `json`, `re`, reading standard input, `sys.argv`, slice assignment.

## Measured

Median of 7 runs, ms, Python 3.13 / `ahsare run` with the interpreter (`AHSARE_NATIVE=0`) / built:

| program | Python | interpreter | built |
|---|---|---|---|
| bank accounts, a class in a loop | 59 | 70 | 10 |
| grid search with a deque | 107 | 139 | 32 |
| Dijkstra with heapq | 60 | 137 | 32 |
| letter counts in a text | 32 | 23 | 10 |
| floats, sin and a mean | 16 | 11 | 4 |
| number text joined and split | 61 | 50 | 40 |
| palindromes in text slices | 62 | 73 | 38 |
| matrix transpose and sums | 53 | 90 | 50 |
| set of seen numbers | 43 | 51 | 42 |
| memoised recursion | 47 | 68 | 57 |

`ahsare run p10.py` (the Dijkstra program): 137 ms the first time, 49 the second (the build made in the background is used), 40 after.

## Checked

- Built against the interpreter, output, error line and exit status: 1,700 generated programs (loop names, heaps, tuple keys, text loops, aliases, mixed) and 180 of the 192 `bench/habits` programs that build: the same, apart from the order in which one program's normal and error lines interleave (the built program flushes as Python does).
- The ten programs above print what Python prints, except that a tuple prints as a list (`['a', 1]`), as it does in the interpreter.
- Every `.py` and `.ahs` program of the repository prints the same in the interpreter as before; `bench/habits` 191 of 192 and `bench/everyday` 47 of 55 as before; library tests of ahsare-lang pass, new tests in `v67_tests.rs`.
