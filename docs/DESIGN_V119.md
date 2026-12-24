# Ahsare 0.4: sets with the hashes members already have; clear() in place; keys of a defaultdict worked out once; `global` wherever the script sets the name

> **Türkçe özet:** Kümelerde kesişim, birleşim, fark ve simetrik fark artık her üyenin karmasını yeniden hesaplamıyor ve sonucu tek seferde ayrılan bir tabloya yazıyor.
> - 300 bin ve 200 bin sayılık iki kümeyle yapılan ölçüm 326 ms'den 227 ms'ye indi. Python 106 ms, yani hâlâ iki katı.
> - `sorted`, `min`, `max` ve `sum` bir kümenin üyeleri tam sayıysa onları önce Python'un dolaşma sırasına dizmiyor; o sıra sonucu değiştirmiyor.
> - Python'un dolaşma sırası, son tabloda iki üye aynı yere düşmüyorsa her üye için ayrı ayrı yerleştirme yapılmadan bulunuyor.
> - `xs.clear()` artık listeyi, sözlüğü ya da kümeyi yerinde tek adımda boşaltıyor (önce anahtarlar tek tek siliniyordu). Önbelleğini her turda boşaltan bir program 59 ms'den 43 ms'ye indi (Python 33). Derlenmiş programlarda da aynı.
> - `defaultdict` ve `Counter`'da `d[i % 1000].append(i)` gibi hesaplanan bir anahtar artık bir kez hesaplanıyor; döngü makine koduna geçebiliyor. Sayı anahtarlı listeye ekleme de yerinde. Örnek program 55 ms'den 26 ms'ye indi (Python 42); `int_keys` 83 ms'den 54 ms'ye indi (Python 80).
> - Hata düzeltmesi: Python programında `global n` ile değiştirilen bir ad, betik onu ilk satırda değil de daha sonra, bir bloğun içinde ya da yalnızca bir fonksiyonda kuruyorsa çalışmıyordu (`Cannot apply + to Unit and Int`). 600 rastgele `global` programının önce 56'sı, şimdi hepsi Python'la aynı sonucu veriyor.
> - 2.000 rastgele küme programında çıktı (yazılan sıra dahil) önceki sürümle aynı; 500 rastgele `clear` programında ve 600 rastgele `defaultdict` programında çıktı önceki sürümle aynı.

Not released yet: in `main` after 0.4.0-alpha.13.

## Why

Sets were the largest gap left against Python among the probes of DESIGN_V113 to V118: `a & b`,
`a | b` and `a - b` of sets of a few hundred thousand whole numbers took 2.6 times Python's
time. A set is a map whose keys are texts (DESIGN_V30), and each operation worked out every
member's hash twice (once to ask the other set, once to add it to the result), searched the
result for each new member, and grew the result's table step by step.

## What changed

- `Dict::keys_hashed` walks the members in the order a walk gives, each with the hash the map
  already keeps. `&`, `|`, `-` and `^` ask the other set with that hash (`contains_hashed`)
  and add a member they know is new with no search (`push_absent`).
- The result's lists and table are made once at the size the operation can reach
  (`reserve_empty`): `a | b` and `a ^ b` at `len(a) + len(b)`, `a - b` at `len(a)`.
  `set(items)` makes its table at the number of items and searches each member once.
- CPython's walk order (DESIGN_V71) is worked out without placing the members in every
  table the set had on its way when no two members share a home place in the last table:
  that table's size hangs only on the number of members, and each member then sits at its
  home. Otherwise the members are placed one by one as before.
- `sorted`, `min`, `max` and `sum` of a map whose keys are all whole numbers read the keys as
  they are kept: their answers do not hang on the walk order, so none is made.
  `sorted` of a list of whole numbers sorts the numbers.
- A whole-number key is read eight hex digits at a time (`hex_int`).

The members of each result, and the order Python would walk them in, are what they were.

### Keys of a `defaultdict` and a `Counter`

A line that changes `d[key]` of such a map is preceded by `if not d.contains(key): d[key] =
default` (DESIGN_V30). A key that was more than a name stood in all three places and was
worked out three times; only keys with a call in them were worked out once, into a name of
their own (`__dk_..`). Now any key that is more than a name or a value written out is: the key
is worked out once, as Python does. With the key in a name, the loop of
`d[i % 1000].append(i)` is machine code; with it in three places the loop had stayed
instructions.

`m[k].append(v)` added to the list in place only when `k` was a text (`Op::PushAt`, in the
interpreter and in machine code); a whole-number key took the slow way through
`mutate_place`. It is now searched for as the text the map keeps it under, written on the
stack (`IntKey`, DESIGN_V114).

### `global` wherever the script sets the name

`global n` in a function of a `.py` file made the script's first `n = ..` a `var` (habits.rs),
and a function then set the script's `n`. That held only when that line was the script's
first statement: after any other line a `var` is an ordinary statement, not one of
`Program::globals`, and the Python pass that gives each function its own names
(`keep_block_names`) took `n` for the function's own. `global n; n += 1` after a line such as
`data = [..]` stopped with `Cannot apply + to Unit and Int`. The pass now takes the names of
the `global` lines themselves (`habits::global_names`): a function sets the script's name
wherever the script first sets it, and a name the script sets only inside a block, or only
functions set, is the script's from the start.

### `clear()`

`xs.clear()` of a `.py` file was the prelude's `__py_clear`, which took the keys out one by one
(or popped the items one by one). On a name it is now the list method `__clear` (stdlib.rs,
`CLEAR`), which changes what the name holds in place, as `heapq.heappush` does (DESIGN_V61): a
map starts again as a new map of its kind, keeping a `defaultdict`'s default; a list is emptied;
a tuple is `AttributeError: 'tuple' object has no attribute 'clear'`, as in Python (the
prelude had emptied it). Built programs have it as `ahs_mm_clear`. `clear()` on anything other
than a name (`self.items.clear()`) still goes through the prelude.

## Numbers

Release build, cloud machine, median of 15 runs, ms (`bench/pyspeed/sets.py`, times in
`dictmake.json`):

| program | before | after | Python 3.13 |
|---|---|---|---|
| `sets.py` | 326.2 | 226.9 | 106.2 |
| `memo_clear.py` | 58.9 | 42.5 | 32.8 |
| `append_by_number.py` | 55.3 | 26.1 | 42.1 |
| `int_keys.py` | 82.9 | 53.5 | 79.9 |

`&`, `|` and `-` of sets of 150,000 and 100,000 numbers: 97 to 72 ms (Python 33).
`set(range(0, 300000, 2))` and `set(range(0, 300000, 3))`: 46 to 39 ms (Python 25).
The 384 programs of `bench/` take the same time and print the same.

## What is left

A member is a text of 18 bytes and a value beside it, 72 bytes where CPython keeps 16, and
each set's walk order is still worked out from those texts. Sets stay about twice Python's
time; a set of whole numbers kept as numbers would close that, and is the next step.

## Checks

- 2,000 random programs of sets (whole numbers, texts, tuples; `&`, `|`, `-`, `^`, the
  methods, `discard`, printing in walk order): the same output as before.
- `v119_tests.rs`: results and walk orders against Python's; a set made with room takes out
  and finds members as one grown step by step.
- `hex_int` against `u64::from_str_radix` for every byte in every place.
- 500 random programs of `clear` on lists, maps, sets, `defaultdict`, `Counter` and `deque`
  (through aliases, a `global` in a function, every few passes): the same output as Python,
  as before, and with machine code from the first pass; the 43 of them that build give the
  same output built.
- 600 random programs of `defaultdict` and `Counter` with keys worked out (arithmetic,
  tuples, texts, elements of a list): the same output as before.
- 600 random programs of `global` lines (names set first, later, in a block, only by
  functions): all 600 give Python's output, against 56 before; 1,400 random programs give the
  same output as before.
- The library tests.
