# Ahsare 0.4, thirty-fourth round: decorators and `re`

> **Türkçe özet:** Python programlarında sık geçen iki şey daha çalışıyor: süsleyiciler ve düzenli ifadeler.
> - **Yapılan.** Bir `def`'in üstünde `@cache`, `@lru_cache(..)`, `@functools.lru_cache`, programın kendi süsleyicisi (argümanlı `@tekrarla(3)` ve üst üste olanlar dahil) ve iç işlevde `@functools.wraps(f)`. İşlev içinde işlev içinde işlev de artık çalışıyor. `import re` ile `search`, `match`, `fullmatch`, `findall`, `finditer`, `sub` (metinle ya da işlevle), `subn`, `split`, `compile`, `escape`; eşleşmenin `group`, `groups`, `groupdict`, `start`, `end`, `span` yöntemleri; `re.I`, `re.M`, `re.S`, `re.X` bayrakları.
> - **Nasıl.** `@cache` ayrı bir sarmalayıcı yazmaz: işlev başta argümanlarını programın bir sözlüğünde arar, her `return` sonucunu oraya koyar; böylece özyineleme Python'daki kadar derine iner. Başka bir süsleyici, işlevin adını `ad = süsleyici(işlev)` değerine çevirir. `re` için yeni bir kütüphane eklenmedi: Python'un desen yazımını okuyan, geri izlemeli kendi eşleştiricimiz yazıldı (`pyre.rs`), konumları Python gibi karakter olarak sayar.
> - **Ölçülen.** Python'la aynı çıktı veren alışkanlık programı 191 / 192. Rastgele üretilmiş 6.000 desen ve metinde `findall`, `sub` ve `split` 5.999'unda Python'un cevabını veriyor. Düzenli ifade işinin kendisi Python'un hızında (40.000 satırlık metinde üç işlem 54 ms, Python 58 ms). Eski ve yeni sürüm binlerce programda aynı çıktıyı veriyor.
> - **Sınır.** Bir sınıfın içindeki süsleyiciler (`@property`, `@staticmethod`) hâlâ yok. `re` yalnız yorumlayıcıda çalışır; demetler liste olarak yazılır, bu yüzden `findall` grupları `[..]` diye görünür.

Not released yet: in `main` after 0.4.0-alpha.9.

## Why

After the thirty-third round the last habit program that stopped was `re_findall`, and decorators still stopped any program that used one: `@lru_cache` above a recursive function is the most common way models write dynamic programming in Python, and a wrapper decorator the most common way they add logging or retries. Each was an error, so making it run changes no program that ran.

## Decorators

| Written above a `def` of the script | Means |
| --- | --- |
| `@cache`, `@lru_cache`, `@lru_cache(maxsize=None)`, `@functools.cache`, `@functools.lru_cache(..)` | each result kept by its arguments |
| `@deco` with `deco` a function of the program | the name is the value `deco(function)` |
| `@deco(3)` | the name is `deco(3)(function)` |
| several decorators | applied from the lowest up, as in Python |
| `@functools.wraps(f)` above an inner `def` | nothing (it copies a name and a description nothing here reads) |

`@cache` keeps no second function: the function starts by looking its arguments up in a map of the script (`__py_memo_f`, by the one argument or the list of them) and stores what each `return` gives. A call is one frame, as in Python, so a cached recursion goes as deep as Python's default limit allows. Any other decorator renames the function (`__py_d_f`) and sets the name `f` to what the decorator gives, at the place the `def` stands; calls of `f` then go through the function value, which since the thirty-third round takes `*args`, `**kwargs` and named arguments.

A function inside a function inside a function (`def repeat(n): def deco(f): def run(*a): ..`) now carries the names its innermost function reads from the outermost one through the middle one (`lift_nested` in `habit_lift.rs`).

Not there yet: decorators inside a class (`@property`, `@staticmethod`, `@classmethod`), and decorators on an inner `def` other than `@wraps`.

## `re`

`pyre.rs` is a matcher written for Python's pattern syntax: literals, `.`, classes (`[a-z]`, `[^,]`, `\d \w \s` and their capitals), `^ $ \A \Z \b \B`, groups, `(?:..)`, `(?P<name>..)`, `\1`, `(?P=name)`, `|`, `* + ? {m} {m,} {m,n}` greedy or lazy, look-ahead and look-behind, inline flags `(?imsx)`, and `re.I`, `re.M`, `re.S`, `re.X`. It compiles a pattern once per run to instructions for a backtracking machine over the characters of the text, so positions are the ones Python gives. Empty matches follow Python 3.7's rules (after an empty match the next may not be empty at the same place), and a loop whose body took nothing ends after that turn, as in Python. A pattern that backtracks past 200 million steps stops with an error instead of running on.

The token pass reads `re.findall` and the rest as internal names; `habit_calls.rs` puts every argument in its place (positional or named: `flags=`, `count=`, `maxsplit=`) and calls the functions of `pyre.rs`. In a program that uses `re`, the methods of a compiled pattern (`.search`, `.findall`, `.sub`, ..) and of a match (`.group`, `.span`, ..) are read as such; `.split(x)` with a name as its argument checks at run time whether it is a pattern's or a text's. `re.sub` with a function calls it for each match in the program itself, then puts the texts in place.

A match is a map (the text, the place of each group, the names); a compiled pattern a map with its `pattern` and `flags`.

## What does not change

- Every program that ran runs the same: `@` above a `def` and `import re` were errors.
- Tuples still print as lists: `re.findall` with several groups, `m.groups()`, `m.span()` show `[..]`.
- `re` and the cache map are the interpreter's: `ahsare build` refuses such a program by name and `ahsare run` answers it with the interpreter.

## Measured

- Habit programs (`bench/habits`): three new ones (`cache_fib`, `re_tokens`, `own_decorator`), 192 in all. Before: 188 of 192 the same as Python (the three new ones and `re_findall` stopped); now 191 (left: `{:.1f}` at a half, kept on purpose).
- 6,000 random patterns over nine texts, each with `findall`, `sub` and `split` (`re_fuzz_gen.py` in the working files): 5,999 give Python's output; the one left is a pattern of nested empty loops inside a look-ahead.
- Speed: on a text of 40,000 records, `findall` twice and `sub` once take 54 ms, Python 58 ms. (Building that text with `"%d" % i` in a loop takes 142 ms against Python's 24: the `%` format is the next slow spot.)
- Old build (`main` 54c3a9c) against new: 104 programs of the repository, 3708 programs for the new paths of earlier rounds and 14,928 programs at the limits, 0 different; 2000 random programs, 0 different apart from the one that runs out of memory in both.
- Language tests: four new (`v34_tests.rs`) and the matcher's own (`pyre.rs`).
