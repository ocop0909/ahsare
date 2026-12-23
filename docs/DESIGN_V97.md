# Ahsare 0.4: Python's list and dict methods with Python's rules

> **Türkçe özet:** `.py` dosyalarında liste ve sözlük yöntemleri artık Python'un kurallarıyla çalışıyor, hatalar da Python'un metniyle duruyor.
> - `L.index(x, başlangıç, bitiş)`, bir sözlükte `D.pop(k)` (okuyucu onu sözlük olarak tanıyamasa da), `sorted([True, 0, 1])` ve `max`/`min` Python'daki gibi; `sort(reverse=True)` eşit değerlerin sırasını koruyor (`[True, 1, False, 0]`).
> - `KeyError None`, `KeyError (1, 2)`, `pop index out of range`, `pop from empty list`, `list assignment index out of range` (`L[9] = 0` ve `del L[9]`), `min() iterable argument is empty`, `list.remove(x): x not in list` Python'un metniyle.
> - `xs[a:b] = ys` ve `xs[a:b:adım] = ys` artık makine koduna da derleniyor.
> - 9.000 rastgele denemede kalan farklar yalnızca demetin liste olarak görünmesi ve liste anahtarlarının kabul edilmesi (bilinen sınırlar).
> - Rastgele 30 dosyanın 24'ü önce hiç çalışmıyordu, hiçbiri makine koduna derlenmiyordu; şimdi 30'u da çalışıyor ve derleniyor, derlenmiş programlar yorumlayıcıyla aynı yazıyor.

Not released yet: in `main` after 0.4.0-alpha.11.

## Why

A random sweep of list and dict methods (`index`, `count`, `pop`, `remove`, `insert`, `sort`, `sorted`, `min`, `max`, `sum`, `del`, slices and slice assignment, `get`, `setdefault`, `popitem`, `update`, comparisons, on lists of numbers, Bools, texts, tuples and nested lists, and on maps with Int, text, tuple and `None` keys), 30 files of 300 cases each, run against Python 3.13:

- 24 of the 30 files did not run at all: the reader refused `L.index(x, start, end)` and `D.pop(k)` where `D` had held something other than a map literal elsewhere in the file.
- Of the 1,800 cases that ran, 143 printed something other than Python.
- None of the 30 files built: `xs[a:b] = ys` had no C counterpart.

## What

- `L.index(x, start[, end])` searches the slice Python's bounds give (`__py_index_from`), on lists and texts, and says `ValueError: 3 is not in list`.
- `D.pop(k)` of a map the reader cannot tell is one stays the list's call; at run time, under Python's rules, a map that gets it gives up the key (stdlib.rs, `ahs_mm_pop_at`), and the checker lets a Python file call `pop` on a map. `xs.pop(i)` keeps its fast path.
- `True` and `False` sort among numbers under Python's rules, as the numbers 1 and 0 (`rank` and `total_order` in stdlib.rs, `ahs_rank` and `ahs_total_order` in the C runtime).
- `sorted(xs, reverse=True)` without a key sorts the turned-round list and then turns the result round, so equal values (`True` and `1`) keep their first order, as with a key.
- A missing key is shown as Python writes it (`KeyError: None`, `KeyError: (1, 2)`), in the interpreter (`map_keys::shown`) and in built programs (`ahs_key_missing`).
- Errors in Python's words: `pop index out of range`, `pop from empty list`, `list assignment index out of range` for `xs[i] = v` and `del xs[i]` (a read on the way, `xs[i][j] = v` with a bad `i`, stays `list index out of range`), `min() iterable argument is empty`, `list.remove(x): x not in list`, `'<' not supported between instances of 'int' and 'str'`, and `popitem()`'s message without doubled quotes.
- `xs[a:b] = ys` and `xs[a:b:step] = ys` build: `ahs_f___py_setslice` and `ahs_f___py_setstep` in aot_fast.c do what `set_slice` and `set_step` in pyrt.rs do.

## What stays

- A tuple is a list in Ahsare: `sum([(1, 2)])` and `[1] < [(1, 2)]` name `'list'` where Python names `'tuple'`.
- A list is taken as a map key where Python says `TypeError: unhashable type: 'list'`.

## Checked

- The same 30 files (9,000 cases): all run and all build. 307 cases differ from Python, every one a tuple shown as a list (42) or a list taken as a key (265); built programs print exactly what the interpreter prints.
- Focused programs for each change (bounds of `index`, every pop and assignment error, Bool among numbers, missing keys, slice assignment with 400 random bounds and steps), interpreter and built, against Python: no difference.
- `cargo test -p ahsare-lang --lib` (693, among them v97_tests.rs, whose built case runs under AddressSanitizer); clippy.
- `d.pop(k)` in a hot loop of a name that holds a list elsewhere: the interpreter, the JIT and built programs agree.
- A sort with `reverse=True` and no key turns the list round once more: 200,000 numbers 61 → 64 ms in a probe that does little else.
