# Ahsare 0.4, twenty-fourth round: a function as a value, a function inside a function, `class`

> **Türkçe özet:** Python gibi yazılmış programların çoğu artık üç yerde duruyordu: `class`, başka bir fonksiyonun içinde yazılmış `def` ve fonksiyonun değer olarak kullanılması (`ops[ad](a, b)`, `apply(f, x)`, `f = lambda x: ..`).
> - **Yapılan.** Üçü de artık çalışıyor ve dile yeni bir değer türü eklemiyor: program çalışmadan önce düz fonksiyonlara, kayıtlara (`model`) ve metinlere çevriliyor. Bu yüzden yorumlayıcıda, kendi makine kodumuzda, `ahsare build` ile derlenen programda ve tarayıcıda aynı çalışıyor.
> - **Sınıf.** `class Ad:` bir `model` olur; alanları metotların `self` üstünde verdiği isimlerdir. Metot, kaydı ilk parametre olarak alan bir fonksiyondur. Miras, `super().__init__(..)`, `@dataclass`, `__str__`, `isinstance(x, Ad)` okunur. `for nesne in liste:` içinde değişen nesne listeye geri yazılır.
> - **Fonksiyon değeri.** Değer olarak kullanılan fonksiyon adının metnidir; dış fonksiyondan isim okuyorsa o değerleri de taşıyan bir listedir. `f(x)` çağrısı, programın değer olarak kullandığı fonksiyonları deneyen küçük bir fonksiyona gider.
> - **Koşullar.** Boş değer `()` koşulda yanlış, kayıt doğru sayılır: `if not bulunan:` ve `if dugum:` Python'daki gibi okunur (önceden hataydı).
> - **Blok isimleri.** `def` ile yazılmış bir fonksiyonda blok içinde verilen ve bloktan sonra okunan isim fonksiyonun sonuna kadar yaşar; döngü değişkeni de döngüden sonra okunabilir (önceden bilinmeyen isim hatasıydı).
> - **Ölçülen.** 174 küçük alışkanlık programından Python'la aynı çıktıyı verenler 144'ten 156'ya çıktı; oturumların yazdığı 30 tam Python programından 11 yerine 13'ü değişmeden çalışıyor.
> - **Sınır.** Nesne hâlâ bir değerdir: `a = kutu.liste[0]` bir kopyadır, `a` üstündeki değişiklik kutuya dönmez (yalnızca `for` döngüsündeki geri yazılır). `nonlocal`, sınıf içi dekoratörler, birden çok `except`, sayı ya da demet anahtarlı sözlük yok.

Not released yet: in `main` after 0.4.0-alpha.9.

## Why

After the twenty-second round, 22 of the 174 habit programs still stopped and 13 of them stopped at one of three things: `class` (6), a function used as a value (5), a `def` inside a `def` (2). Of the 30 whole Python programs that sessions had written, 19 did not run unchanged, and the first thing that stopped the larger ones was the same.

The rule is still the twenty-first round's: **a spelling that was an error and has one evident meaning is given that meaning**, before any engine sees the program. Ahsare gains no function value, no closure and no class here. Each is rewritten into what the language has (`habit_lift.rs`), so every engine runs it and a built program gives the interpreter's output.

## What is taken

| Written | Read as |
| --- | --- |
| `def outer(): .. def inner(x): ..` | `inner` becomes a function of the program; the names of `outer` it reads are given to it at every call as leading parameters. A list or a map it changes is `outer`'s, because a function changes what it is given |
| `f = double`, `apply(double, 3)`, `{"sq": square}` | the function's name as a text |
| `return inner`, `lambda x: x + n` (anywhere) | a function of the program; as a value, its name, or a list of the name and the values it reads from where it was written |
| `f(x)` for a name that holds a value, `ops[key](a, b)`, `make()(3)` | `__py_call1(f, x)`: a function written for the program that tries each function the program uses as a value, with its defaults |
| `class Name:` / `class Name(Base):` | a `model`; its fields are the names set at the head of the class and every `self.name = ..` of its methods, each with a first value |
| `def method(self, a, b=1):` | the function `__py_c_Name_method(self, a, b)`; it changes the record it is given, so a method changes its object |
| `Name(a, b)` | with `__init__`: a record with every field at its first value, given to `__init__`. Without: the model's own `Name(a, b)`, fields by place or by name |
| `value.method(a)` | the class's function when one class has a method of that name; otherwise `__py_m_method_1(value, a)`, which looks at the value's type (a class of the program, or a list, map or text with its own method of that name) |
| `super().__init__(..)`, `super().method(..)` | the function of the class above |
| `@dataclass` over a class, `from dataclasses import dataclass` | fields from the `name: type = value` lines |
| `isinstance(x, Name)` | the type of `x` is `Name` or a class that inherits from it |
| `class Missing(Exception): pass`, `raise Missing("text")`, `except Missing as e:` | a kind of error is its message, as before |
| `__str__` / `__repr__` | `print(x)`, `str(x)` and `f"{x}"` go through it |
| `for item in items:` whose body changes `item`, in a program with classes | the loop goes over the places of the list and puts each element back at the end of its turn (before `break`, `continue` and `return` too) |
| `if not found:`, `if node:`, `while node:` | `()` is false and a record is true, in every engine |
| a name set in a block and read after it, in a `def` function or the script of a program with `def` | the function sets the name to `()` at its start, so the name lives to its end |
| `for i in ..:` then `i` after the loop | the loop hands its variable on through a plain name |
| `for i, (name, n) in enumerate(pairs):` | `for i, p in ..` with `name, n = p` as the body's first line |
| `import sys` inside a block | a line that does nothing |
| `threading.Thread(target=main).start()`, `threading.stack_size(n)`, `t.join()` | the call of `main`; nothing; nothing |
| `fn = table.get(name)` | `fn` is a name wherever no function's head follows |
| a function of the program named like a built-in a helper uses (`def fmt(t)`) | the helpers keep calling the built-in |

## As fast as the rest of the language

Spellings the twenty-first round read through helper functions written in Ahsare ran slower than Python, while plain `def` and `range` loops ran 12 to 27 times faster. Three are now read as what the engines run in place:

| Written | Read as |
| --- | --- |
| `a // b` for a whole-number literal `b` and an `a` of names, numbers, fields and indexes | `(a - a % b) / b`, less one when the remainder's sign is not the divisor's: exact for Int, overflowing only where the division itself does, and for a Float `a` the steps Python takes. Any other `//` keeps the helper |
| `for i, x in enumerate(xs):`, `enumerate(xs, 1)`, in a `def` function | a loop over the places of `xs`, with no list of pairs; a text is walked by characters and a map by its keys, as `enumerate` does |
| `m[k] = m.get(k, d) + n`, in a `def` function | `m[k] = (m[k] else d) + n`, the store every engine adds to in place |

Also: `[v // 3 for v in xs]` and `n // 2 if odd else n` are divisions (the words after `//` were read as a comment).

Interpreter, release build, best of three, milliseconds, on the micro-programs of the release work (`ahsare-dream/release-alpha9/habits-speed`):

| program | Python 3.13 | before | now |
| --- | --- | --- | --- |
| `s += i // 3`, 3,000,000 times | 161 | 429 | 11 |
| `for i, x in enumerate(xs)`, 2,000,000 | 118 | 686 | 19 |
| `d[k] = d.get(k, 0) + 1`, 500,000 | 53 | 119 | 38 |
| `range(0, n, 2)`, 3,000,000 | 96 | 32 (already) | 26 |
| `xs.append(i)`, 2,000,000 | 91 | 15 (already) | 14 |

## What changed for programs that ran

Two things, both from an error to a value:

- A condition that is `()` was `Expected a condition .. found Unit`; it is false now. A record was the same error; it is true now. `any`, `all` and `not` follow.
- Nothing else. A name that is both a function and a variable stays the variable. A block's name still ends with its block in a function written with `fn`, and where the script has the name. The comparers of the earlier rounds (repo programs, 2,000 random programs, 3,708 edge programs, 14,928 limit programs) show no other difference.

## Not Python

- An object is a value. `a = shelf.items[0]` is a copy, and changing `a` does not change the shelf; only the element of a `for` loop is put back. Two names for one object do not see each other's changes.
- A function value that reads names of the function it was written in carries their values from the moment it was made.
- `nonlocal`, a decorator inside a class (`@property`, `@staticmethod`), a field first set outside the class's methods (`obj.new_name = ..`), `__eq__`, `__lt__`, `__len__`, more than one `except` after a `try`: not there; each says so.
- A method called on a value of another type than its class is not refused when only one class has a method of that name.

## Measured

- Habit programs (`bench/habits`, 174 programs written before the twenty-second round was built): 144 → 156 the same as Python, 8 print something else, 10 stop.
- 30 whole Python programs sessions wrote in earlier trials, run unchanged against their hidden cases: 11 → 13. What stops the others now: escapes in single quotes (2), Int or tuple keys of a map (2), two names for one list (2), more than one `except`, `a or b` as a value, `fractions`, slice assignment, and the seven tool scripts that `import desk`.
- The programs of `v24_tests.rs` give the same output from the interpreter and from the built program.

## Next

- A `.py` file read by Python's rules where the two differ in silence: escapes in single quotes, `7 / 2`, `a or b` as a value, a negative `%`.
- Objects that are shared (`a = b` names one object), kinds of error for `except`, Int and tuple keys.
