# Ahsare 0.4: sets with a hash index, comprehensions with several `for`s, `var` as a name

> **Türkçe özet:** Yapay zekânın yazdığı türden on Python programı Ahsare'de çalıştırıldı. Üç boşluk çıktı ve üçü de kapandı.
> - **Küme.** Küme bir listeydi: `v in seen` listenin hepsini dolaşıyordu. 150.000 değerlik bir döngü 10.5 s sürüyordu (Python 41 ms). Artık yalnızca `add`, `in`, `len`, `discard` ve `for` ile kullanılan bir küme sözlük olarak tutuluyor: aynı döngü 59 ms. Duvar kümeli bir ızgara araması 60 saniyede bitmiyordu, şimdi 168 ms (Python 65).
> - **İki `for`lu kavrama.** `[v for satir in tablo for v in satir]`, `sum(x*y for x in a for y in b)`, iki `for`lu küme ve sözlük kavramaları hiç okunmuyordu (okuma hatası). Artık okunuyor, yorumlayıcıda da `ahsare build` ile derlenince de.
> - **`var` ve `let` ad olarak.** `var = 3` okuma hatası veriyordu; artık bildirim açmadıkları yerde (`var = 3`, `print(let)`, `for var in xs`) sıradan ad.
> - **Sınır.** Küme başka bir yolla kullanılıyorsa (yazdırılıyor, işleve veriliyor, `|` ile birleşiyor) eskisi gibi liste kalıyor. Sözlük olarak tutulan kümede 2 ile 2.0 aynı değer sayılıyor (Python'daki gibi) ve dolaşırken 2 olarak çıkıyor.

Not released yet: in `main` after 0.4.0-alpha.9.

## Why

Ten Python programs of the kind a model writes (a grid search with a queue, word counts, a memoised recursion, parsing numbers, a matrix transpose, mean and deviation, a bank of accounts, a set of seen values, palindromes, Dijkstra with `heapq`) were run with `python3` and with `ahsare run`. Three of the gaps found are closed here:

1. **A set was a list.** `seen.add(v)` asked `v in seen` and walked the list; `v in seen` walked it again. Filling a set of 150,000 values took 10.5 s (Python 41 ms). A grid search that keeps walls and visited cells in sets did not end in a minute.
2. **A comprehension took one `for` clause.** `[v for row in grid for v in row]`, `sum(1 for row in d for x in row if x >= 0)` and `{(r, c) for r in range(n) for c in range(n)}` stopped with `Expected ']', found for`, in `.py` and `.ahs` files alike. Models write this form often.
3. **`var` was always a keyword.** `var = sum(...)` in a `.py` file, a common name for a variance, stopped with `Expected variable identifier`.

## What changes

### Sets kept as maps (`.py` files; `habit_set.rs`)

Before the calls are rewritten, a pass looks at each name given `set()`, `{a, b}`, `{f(x) for x in xs}` or `set(xs)`. If every use of that name anywhere in the program is one of

- `v in s` / `v not in s`,
- `s.add(v)` as a line of its own, `s.discard(v)`,
- `len(s)`,
- `for x in s:` and `[.. for x in s]`,

and every assignment to it is one of those constructors, the name is kept as a map from each value to `true`: `set()` is `{}`, `{a, b}` is `{a: true, b: true}`, `set(xs)` is `__py_dict([[v, true] for v in xs])`, and `s.add(v)` is `s[v] = true`. A map answers `in` by its hash index, walks its keys in insertion order in a `.py` file (as the list did) and counts them, so the program prints what it printed before. Any other use (printed, passed to a function, returned, `|`, `sorted(s)`) leaves the name a list, as before.

### Several `for` clauses (`parser.rs`, all files)

`parse_comp_tail` reads any number of `for names in iter [if cond]...` clauses (and several `if`s, joined by `and`). One clause is the comprehension it always was. More are nested and joined: `[e for a in A if c for b in B]` is `__flat([[e for b in B] for a in A if c])`. `__flat` is a new built-in (interpreter `stdlib.rs`, checker, native runtime `ahs_f___flat`). Set, map and generator forms share the tail.

### `var`, `let`, `sync` as names (`lexer.rs`)

As `model`, `view` and `route` already did, these open a declaration only as the first word of a statement (at the start of a line, after `;`, or `var` after `sync`) with a name after them; anywhere else they are ordinary names.

## Measured

Python 3.13, release builds, median of 3, ms:

| program | `main` | this round | Python |
| --- | --- | --- | --- |
| 200,000 additions to a set of 150,000 | 10,463 | 59 | 41 |
| grid search, walls and visited cells in sets (200 x 200) | does not parse | 168 | 65 |
| grid search with `sum(1 for row in d for x in row ...)` (300 x 300) | does not parse | 139 | 108 |

## Checked

- 400 random set programs (constructors, `add`, `in`, `not in`, `discard`, `len`, loops, and in some programs a use that keeps the list): output the same as the old interpreter; 397 the same as Python (3 redefine a function, which Ahsare refuses as before).
- 400 random programs with comprehensions of one to three `for` clauses, each with up to two `if`s, over lists, ranges, texts and earlier names, as list, set, generator and `sum`/`any` forms: all print what Python prints; 50 of them as `.ahs` files print the same when built with `ahsare build`.
- 399 programs in the repository: the same output as before.
- `bench/habits`: 191 of 192 the same as Python, as before.
- Library tests of ahsare-lang pass, with new tests in `v59_tests.rs`.
