# Ahsare 0.4: the Python an agent writes without a second thought

> **Türkçe özet:** Sık yazılan Python kalıplarından 487 küçük program denendi; aynı sonucu verenler 308'den 419'a çıktı.
> - `:=`, desenli `match`, `a, *b = xs`, sınıfın ortak değişkenleri, `@x.setter`, `__bool__`, `__contains__`, `__call__`, `@dataclass(order=True)`, tuple gibi davranan `namedtuple`, `getattr`, `logging` ve başkaları geldi.
> - `.py` dosyalarında `fn`, `secret`, `ve`, `yaz` gibi kelimeler artık sıradan ad.
> - Kalanlar: bytes, 64 bitten büyük tam sayılar, `decimal`, `asyncio`, sonsuz üreteçler, `setattr`.

## Why

In the agent experiment (`bench/agent`) every extra turn of the Ahsare side began with Python it could not read. `bench/idioms` lists such idioms; this round works through them.

## What

- **Names.** `:=` in `if`, `while`, a comprehension and brackets; `a, *b = xs`, `(a, b), c = ..`, nested names in `for`. In a Python file Ahsare's own words (`fn`, `var`, `secret`, `ve`, `yaz`) are names, inside f-strings too; `fn name(..)` at the start of a line still declares a function.
- **`match`** takes a value apart: sequences with `*rest`, maps, classes by field or place, `int(n)`, `|`, `as`, guards. A value no case takes goes on, as in Python; an `.ahs` program still raises.
- **Classes.** An attribute given a value through its class (`Job.made += 1`), or a list or map at the head of a class, is one for all objects (`shared_attributes`, habit_lift.rs). `@x.setter` goes through `__py_store_x`. `__bool__`, `__len__` as truth, `__contains__`, `__call__`, `__post_init__`, `C.__name__`, `issubclass`, `ABC`, `hasattr` and `getattr`. `getattr` with the name of a method is refused: a method is no value here.
- **Records.** `@dataclass(order=True)`, `replace`, and named tuples that are tuples: `p[0]`, `x, y = p`, `_replace`, `_asdict`, `_fields`. The methods are written into the class before it is parsed (`dress_classes`, pylib.rs), and only for programs that use them, so others pay nothing.
- **Errors.** `raise X(a, b)`, `e.args`, `raise .. from ..`, `raise SystemExit(n)`, Python's words for a wrong operator or a missing attribute.
- **Text, maps, library.** `split(sep, n)`, `replace(a, b, n)`, `find(part, start, end)`, `translate`, `startswith((..))`, `dict.update(k=v)`, `popitem`, `fromkeys`, `sum(xs, start)`, `map` over several lists, `~x`, `0xff`, `import collections`, `logging`.
- **`ahsare resume`** also goes on from a run that ended well.

## Checked

- Each idiom alone against CPython: 419 of 487 the same (308 before, three of them by the `round` of #140). 14 print something else; `bench/idioms/README.md` names them.
- `bench/everyday`: 51 of 55 the same, 4 errors, none different. `bench/habits`: 192 of 192.

## Left

Bytes as a kind of their own, whole numbers past 64 bits, `decimal`, `fractions`, `asyncio`, `concurrent.futures`, endless generators and `itertools.count`, `setattr`, `lambda` with defaults, `except SystemExit`.
