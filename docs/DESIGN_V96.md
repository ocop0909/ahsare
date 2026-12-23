# Ahsare 0.4: what still stopped an agent

> **Türkçe özet:** Altı işlik deneyde ajanı durduran ya da yanıltan yazımlar düzeltildi.
> - **Sessiz hata:** `if m and (t := int(m.group(2))):` satırında `:=` değeri, `m` sorulmadan hesaplanıyordu. Artık Python'daki gibi sırasını bekliyor (`and`, `or`, `x if c else y`).
> - **`decimal`:** `Decimal`, `quantize`, yuvarlama biçimleri, `getcontext().prec`, `localcontext`, `InvalidOperation`. Python'un sonuçlarıyla rastgele değerler üzerinde karşılaştırıldı. NaN ve sonsuz yok: açık hata verir.
> - **Zincir:** `1 <= int(x) <= 12` ortadaki değeri bir kez hesaplar.
> - **Döngü:** `for _, _, files in os.walk(d)`.
> - Varsayılan değer artık bir ifade olabilir: `def f(x, n=LIMIT)`.
> - `conn = None` ve ardından `if conn: conn.close()` yüzünden program baştan reddedilmiyor.
> - **Sessiz hata:** `nesne == 1` sınıfın `__eq__` yöntemine sormadan `False` diyordu.
> - Bir sınıfın `__int__`, `__float__`, `__abs__`, `__round__`, `__pow__` yöntemleri ve `"%s" % nesne`; tekli `+x`.

First released after 0.4.0-alpha.12.

## Why

Six small jobs were given to an agent, once with Python and once with Ahsare (`bench/agent/README.md`). With Ahsare it took more turns, and part of the turns were spent on forms of Python that Ahsare did not read. These are those forms, and what was found while they were put right.

## What

- **`:=` waits its turn.** A name given by `:=` was given on a line before the statement, wherever it stood in it. Where it stands in the right side of `and` / `or`, or in a value of `x if c else y`, that asked for a value that was not to be asked for: `if m and (t := m["k"])` stopped on `None`, and `f(0) and (t := f(5))` called `f(5)`. The whole is now a hidden name set by an `if` (`Given::When` in `parser.rs`). In a comprehension the name stands for its value, as before.
- **A call in the middle of a chain.** `a < f(x) < c` reads `f(x)` once, and `c` only when the first comparison holds. A middle that costs nothing to read twice stays as it was. In `.ahs` files the message stays.
- **One name for several skipped values** in `for` and in comprehensions: the last one is kept.
- **`decimal`** (`pylib.py`): the number is a whole number and an exponent, so sums and products are exact and rounded once to `getcontext().prec`. A `Decimal` in a list, a set or a dict key is told apart by its value (`Decimal("1.0")` is `Decimal("1.00")`); beside an Int or a Float in a list it is compared as a number, and lists of them sort. As the key of a dict or a member of a set, `Decimal(1)` and `1` are two keys, unlike in Python. `ahsare build` refuses a program with `decimal`; it runs in the interpreter.
- **Numbers of a class.** `int(x)`, `float(x)`, `abs(x)`, `round(x)`, `x ** y`, `map(float, xs)` and the formats of `"%s %.2f" % ..` go through the class's own method when a class of the program has one.
- **Defaults.** `def f(x, n=LIMIT, now=time.time())`: any expression, worked out once where the function stands.
- **A line that never runs stops nothing.** `conn = None`, then `if conn: conn.close()`: a Python file was refused before it ran, because None has no `close`. It is now an `AttributeError` of the line, when the line runs.
- **An object beside a number.** `m == 1` asks the class's `__eq__`; before, the answer was `False` without asking.
- The library's classes are shown by Python's names (`type(d).__name__` is `Decimal`, `timedelta`).

## Not there

`NaN`, `Infinity`, `ln`, `exp`, `log10`, powers that are not whole (0.5 is), signals and traps. Each stops with an error that says so.

## Checked

`python3 bench/everyday/decimal_fuzz.py <seed> <rounds>` runs the library's text beside CPython's `decimal`: 37 questions a round, precisions of 6, 28 and 50 and eight ways of rounding. Over 277,500 answers the only differences were `0 ** -n` (Infinity in Python, an error here) and the group mark `_` in a format, which this Python's `decimal` refuses. `v96_tests.rs` runs a program through the language itself against CPython's output.
