# Ahsare 0.4: `any` and `all` of a generator stop at the first answer

> **Türkçe özet:** Python kurallarıyla okunan programlarda `any(f(x) for x in xs)` ve `all(...)` artık Python'daki gibi sonucu belirleyen ilk elemanda duruyor; kalan elemanlar için `f` çağrılmıyor. Hem yorumlayıcıda hem derlenmiş programda.
> - **Ölçülen.** bench/pyspeed/gen_take.py yorumlayıcıda 400 → 100 ms, derlenmiş 276 → 34 ms (Python 223). Yan etkili 120 rastgele programda Python'la aynı çıktı 15 → 115.
> - **Sınır.** Çağrı deyimde ilk çalışan yerdeyse (`x = any(...)`, `if all(...)`, `while any(...)`, `return`, tek başına deyim, `not`, `and`/`or` sol tarafı, `print`'in ilk değeri). `a or any(...)` gibi sağ tarafta kalan çağrılar eskisi gibi bütün elemanları hesaplıyor.

Not released yet: in `main` after 0.4.0-alpha.13.

## Why

The parser reads a generator as the list of its elements: `any(f(x) for x in xs)` worked out `f(x)` for every element and then looked for a true one. Python takes the elements one by one and stops at the first true one (`all` at the first false one). Two things followed. A program whose `f` prints, appends or raises did something different from Python: in 120 random programs with such calls, 105 printed something else in the interpreter and built. And the work grew with the whole list: `bench/pyspeed/gen_take.py` tests each number with `all(n % p for p in found if p * p <= n)`, where Python stops at the first divisor; the interpreter took 400 ms and the built program 276 ms, against Python's 223.

## How

The parser marks the line of a call of `any` or `all` whose one argument is a generator written without square brackets (`ast::LAZY_CALL_LINE`, Python programs only). `any([f(x) for x in xs])` makes the whole list first in Python too, and keeps it.

A new pass, `habit_anyall::lazy_any_all`, runs after the other Python passes. Where a marked call over a comprehension of one name is worked out first in its statement (the condition of an `if`, the value of `x = ...`, `return ...` or a statement of its own, or what each of these works out first: the left side of an operator, the first value of a `print`, a list or `__py_str`, the condition of `a if c else b`), it becomes a loop just before the statement:

```text
__lazy_1 = False                       # True for all
for x in xs:
    if cond:                           # the generator's `if`, when it has one
        if f(x):                       # `if not f(x):` for all
            __lazy_1 = True            # False for all
            break
```

and the call is `__lazy_1`. For the condition of a `while` the loop goes at the head of the body, followed by `if not cond: break`, and the condition is `True`. A generator inside the item or condition of such a generator is taken the same way inside the loop. A loop's name belongs to its loop, as a generator's name does, so a name of the program with the same spelling keeps its value. The pass then takes the mark out of every line. Every engine reads the result as it reads any loop; nothing else changed.

## Measured

cpu ms, least of 3: gen_take interpreter 400 → 100, built 276 → 34, Python 223.

## Checked

- 120 random programs (`stability/ag.py` + `run3.py`): `any`/`all` over ranges, lists, texts, maps and empty lists, items and conditions that append to a list, nested generators, every position above plus `while`, `elif`, loops, `a or any(...)` and errors raised by an item, run by Python, by the interpreter without and with machine code, and built. Same as Python: 15 → 115; the other 5 have the call on the right of `or` (as before). No program that agreed with Python before differs now.
- 94 bench programs and 246 habit and everyday programs print the same in the interpreter as before; the 10 bench programs that call `any` or `all` print what Python prints in all engines.
- `v193_tests.rs`: the interpreter and the built program (under ASan and UBSan) print Python's output for a program of these shapes.
