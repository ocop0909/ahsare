# DESIGN V201: `getattr` and `hasattr` of values that are no objects

> **Türkçe özet:** Python kurallarıyla okunan programlarda `getattr(x, "ad", varsayılan)` ve `hasattr(x, "ad")`, `x` bir sayı, metin, liste, demet veya `None` olduğunda Python gibi cevap veriyor: türde olmayan bir ad için `hasattr` False, `getattr` varsayılanı veriyor; varsayılan yoksa Python'un `AttributeError` sözleri. Eskiden program durup "yalnız sınıf nesnelerini okur" diyordu.
> - **Ölçülen.** Alanlarında bazen nesne, bazen sayı veya `None` duran sınıflarla 400 rastgele programda Python'dan farklı çıktı 77 → 16.
> - **Sınır.** `__` ile başlayan adlar ve türde olan bir adın değeri (`getattr(5, "real")`) eskisi gibi.

Not released yet: in `main` after 0.4.0-alpha.13.

## What was wrong

`pysys.rs` answers `hasattr` and `getattr` for the program's own objects and for namespaces.
Any other value stopped the program: `getattr(b.p, "x", None)` where `b.p` held `5` or
`None`, a common way to probe a field that may hold an object or not, failed with
"`getattr` reads the objects of the program's own classes, found Int". Python answers
`None`; `hasattr` answers `False`.

## What changed

`builtin_has` knows the attributes of Python's `int` (and `bool`), `float`, `str`, `list`,
`tuple` and `NoneType`. For a name the type does not have, `hasattr` is `False`, `getattr`
with a default gives the default, and `getattr` without one raises
`AttributeError: 'int' object has no attribute 'x'` in Python's words, which `except
AttributeError` takes. For a name the type has, `hasattr` is `True`; `getattr` of it, and
any name of the `__` kind, stop as before.

## Checked

- 400 random programs of classes whose fields hold records, numbers, texts and `None`
  (`stability`-style, with `getattr(..., None)` in their reports): output that differs
  from Python's 77 → 16, the same in all three engine modes; none that matched before
  differs now. The 16 left set a field a class's `__init__` did not set (`t.z = 7`), which
  Python allows and Ahsare does not.
- `v201_tests.rs`: each kind of value, with and without a default, and the error's words.
