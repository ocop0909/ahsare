# Ahsare 0.4: Python programs built to machine code

> **Türkçe özet:** `.py` dosyaları artık `ahsare build` ile makine koduna çevrilebiliyor; önceden hiçbiri çevrilemiyordu (`__py_order` desteklenmiyor hatası). Çevrilen program Python'un yazdığını yazıyor: ondalık sayılar (`0.30000000000000004`, `1e+16`), `None`, tırnaklar, sözlüklerin ekleme sırası, data class satırları. `ord`/`chr`, kümelerde `| & ^ -`, `open(.., "a")`, `sys.exit` de çevriliyor. `ahsare run` aynı programı ikinci çalıştırışta bu ikili dosyadan çalıştırıyor. Sınıflı banka döngüsü 10 ms (Python 59), Dijkstra 32 ms (Python 60), ızgara araması 32 ms (Python 107). Yolda yorumlayıcıda bulunan bir hata da düzeldi: sıfır baytıyla başlayan bir metin anahtarı, hızlı yolda yazılırken kayboluyordu.

First released in 0.4.0-alpha.10.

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

## A later step: map keys in built programs

A whole number, a Float or a tuple used as a map key is written as a text (`map_keys.rs`), and every lookup hashes that text. Three changes in `aot_runtime.c`:

- A key of eight bytes or more is hashed eight bytes a step and then mixed, so the slot depends on every byte; shorter keys (most texts a program uses) keep the byte-by-byte hash. Before, an encoded tuple of two numbers (about 40 bytes) cost forty multiply steps on every lookup.
- A whole number's key is written in one piece, two hex digits a step from a table.
- A key that goes into a map for the first time is looked for once, not three times (look, add, look again).

Built, median of 9, ms, before / after (Python): memoised recursion with tuple keys 61 → 40 (47); Dijkstra 32 → 29 (60); set of seen numbers 39 → 37 (43); letter counts 10 → 10 (32). Instructions on the first: 507 → 375 million.

Checked: 1,600 generated programs built against the interpreter, the same; a program with 200,000 number, tuple and text keys, a third of them removed, the same in both engines; native_equivalence and the library tests pass, a new test in `v67_tests.rs`.

## A later step: a shorter build for `ahsare run`

The program `ahsare run` builds beside a long run is now compiled with `-O2` and no debug information (`set_quick_native_build`, used only by the run cache); `ahsare build` keeps `-O3 -g`. On the eleven loop programs of `bench/loops` (both languages) and the Python programs above, `-O2` runs as fast as `-O3` within the noise of the measurement, while the build of a Python program takes about 0.75 s instead of 1.24 s. A run long enough to switch to the built program switches sooner: Dijkstra on 1,500,000 nodes, first run with an empty cache, 3,764 → 3,166 ms (the interpreter alone 4,722, Python 4,471, the built program alone 2,518).

## A later step: `json.dumps` in built programs

`json.dumps(v)` and `json.dumps(v, indent=, sort_keys=, ensure_ascii=, separators=)` are built in (`ahs_f___py_json` and the `json` operation of `__py_lib` in `aot_runtime.c`, ports of `python_json` in pyrt.rs and `JsonStyle` in pysys.rs): maps in the order of the program, keys that are numbers or Bools written as Python writes them, every character outside printable ASCII as `\uXXXX` (a pair beyond U+FFFF) unless `ensure_ascii=False`, `NaN` and `Infinity` as Python writes them. Of the 247 programs of `bench/habits` and `bench/everyday`, the seven that stopped the build at `json.dumps` now pass it.

Checked: a program with every option prints the same built as in the interpreter and as in Python (`v67_tests.rs`).

## A later step: error fields, `asdict` and `int(text, base)` in built programs

More of the operations of Python's library that work on values alone are built in (`ahs_py_lib_more` in `aot_runtime.c`; the list `BUILT_LIB_OPS` in `aot_dyn.rs`): the fields an error's `__init__` sets on `self`, found again in `except E as e: e.code` (`keep`, `kept`, `kept_or`, the newest 64 as in pysys.rs); `dataclasses.asdict` and the test for a record inside a value that comes with it; `int(text, base)` with Python's prefixes, signs and underscores and its two error messages; the infinity and the not-a-number value that the library itself asks for (`math.isinf`, `math.isfinite`). `csv.reader` and `csv.writer` (the rows of a CSV text, and one row written as Python writes it, with all four quoting rules) and `os.path.isabs` are built in too. Of the 247 programs of `bench/habits` and `bench/everyday`, 205 now build (194 before this step); `bench/habits` gives 191 of 192 the same as Python and `bench/everyday` 47 of 55, as on the interpreter, with the built programs answering.
