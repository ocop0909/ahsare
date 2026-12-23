# Ahsare 0.4: Python's bytes are a kind of their own

> **Türkçe özet:** `.py` dosyalarında `bytes` ve `bytearray` artık metin değil, Python'daki gibi ayrı bir tür.
> - `b"ab"[0]` 97 verir, `print(b"ab")` `b'ab'` yazar, `"é".encode()` iki bayttır. Önceden bunlar sessizce farklı sonuç veriyordu.
> - `"rb"` ve `"wb"` ile açılan dosyalar, `read_bytes`, `text=True` verilmemiş `subprocess`, `hashlib`, `base64`, `int.from_bytes` ve `to_bytes` bayt alıp verir.
> - `.ahs` dosyalarında bir şey değişmedi: `encode` metin verir.
> - Sınır: baytı metne çevirmeden kullanan bir program `ahsare build` ile derlenmez, `ahsare run` ile çalışır.

Not released yet: in `main` after 0.4.0-alpha.10.

## Why

Bytes were kept as the text they hold (DESIGN_V64). That is right for `s.encode()` on the way into a digest and wrong without a word everywhere else: `b[1]` was a letter, `len` counted characters, `print` left out the `b''`, and a file that is not UTF-8 could not be read. Of 487 idioms run beside CPython, 14 printed something else, most of them through bytes.

## What

- A list has a shape (`list.rs`: list, tuple, bytes, bytearray, the lines of a binary file). Bytes are a list of whole numbers with that shape, so indexing, `len`, loops, slices and `in` with a number are the list's own.
- `b"..."` is read as a call that makes the bytes (`lexer.rs`); no part of the language behind the lexer knows a new literal.
- `pybytes.rs`: how one is shown, the methods, `encode` / `decode` (utf-8, ascii, latin-1; `strict`, `ignore`, `replace`, `backslashreplace`) with Python's error texts, `bytes(..)`, `bytearray(..)`, `hex`, `fromhex`, `from_bytes`, `to_bytes`.
- A text and bytes are never equal and never join. `hashlib` and `b64encode` refuse a text, as Python does.
- `subprocess` gives bytes unless `text`, `encoding`, `errors` or `universal_newlines` is given.
- Bytes are keys of maps and members of sets, and are kept on the tape of `ahsare resume`.
- A text's method on a value that may be bytes asks first, and only in programs where bytes can come up; other programs are read as before.
- `md5(s.encode()).hexdigest()` and `b64encode(s.encode()).decode()` go from the text to the text, in built programs too.

## Measured

Each beside CPython, before (0.4.0-alpha.10) and after, the whole numbers without a top of DESIGN_V89 included:

| | Same | Error | Something else |
| :--- | ---: | ---: | ---: |
| 487 idioms, 0.4.0-alpha.10 | 419 | 54 | 14 |
| with bytes | 431 | 50 | 6 |
| with bytes and V89 | 435 | 46 | 6 |

`bench/everyday`: 52 of 55 the same, 3 errors, none different. `bench/habits`: 192 of 192.

## Limits

- `ahsare build` refuses a `.py` program that uses bytes in any other way than the two lines above. Before this change it built some of them, with bytes as text. `ahsare run` interprets them.
- Not there: `f.read(n)` on a binary file, `re` on bytes, `struct`, `memoryview`, `io.BytesIO`, `sys.stdout.buffer`, other encodings. Each stops with an error.
- `b[0] = 1` on `bytes` is not refused, as with tuples.

## Afterwards: the last idioms that differed without a word

- `x = ()` in a short file that uses none of the words the reading of Python looks for was `None`; it is an empty tuple.
- `e.args` of a `KeyError` holds the key, not its text in quotes. `type(int)` is `<class 'type'>`.
- `print(range(3))`, `str(range(3))` and `f"{range(3)}"` write `range(0, 3)`. A name that holds a `range` is still shown as a list.
- A class's `__format__` is asked by `f"{x}"`, `f"{x:spec}"` and `format(x, spec)`.
- `f"{x!s:8}"` formats the text of `x`: `!s` was read and left out, so a number stood on the right.
- `casefold` is Unicode's (`"Straße"` gives `strasse`).
- The text of a `KeyError` writes the key as Python does (`"it's"`, `'a\nb'`).

Measured after these: 442 of the 487 idioms the same, 45 errors, none different.
