# Ahsare 0.4, twenty-fifth round: a `.py` file is read by Python's rules

> **Türkçe özet:** Python gibi yazılmış bir program çoğunlukla çalışıyordu ama bazı yerlerde hiçbir şey söylemeden başka sonuç veriyordu: `7 / 2` 3 veriyor, `-7 % 3` -1 veriyor, `ad or "yok"` true/false veriyor, `'a\n'` ters bölüyü olduğu gibi bırakıyor, `print(True)` true yazıyordu.
> - **Yapılan.** Adı `.py` ile biten bir dosya (ya da `# ahsare: python` satırını taşıyan bir program) artık bu yerlerde Python'un sonucunu veriyor: `7 / 2` 3.5, `-7 % 3` 2, `a or b` değerlerden birini verir, tek ve çift tırnaklı metinler Python'un kaçışlarını tanır ve süslü parantezi metin sayar (`f"..."` dışında), `print`, `str` ve f-metinler değeri Python gibi yazar (`True`, `None`, `3.0`, `['a', 'b']`), `json.dumps` Python'un aralıklarıyla yazar.
> - **Kural.** `.ahs` dosyaları ve bu satırı taşımayan programlar eskisi gibi; satır, dosyanın sonuna eklenir ve hiçbir satırın numarası değişmez. Hepsi program çalışmadan önce yapılır; yalnızca değeri Python gibi yazan iç işlev yorumlayıcıda çalışır, derlenmiş program bunu reddettiği için `ahsare run` yorumlayıcıya (ve onun makine koduna) döner.
> - **Ölçülen.** 174 küçük alışkanlık programından Python'la aynı çıktıyı verenler 156'dan 162'ye çıktı; Python'dan başka çıktı veren 8 programdan 6'sı düzeldi. Modellerin yazdığı 30 tam programdan 14'ü değişmeden çalışıyor (önce 13).
> - **Sınır.** Sözlük hâlâ anahtar sırasıyla gezilir (Python ekleme sırasıyla), demet liste gibi yazılır (`(1, 2)` yerine `[1, 2]`), tamsayının 64 bit sınırı var, `{:.1f}` yarımda başka yuvarlayabilir, aynı nesnenin iki adı birbirinin değişikliğini görmez.

Not released yet: in `main` after 0.4.0-alpha.9.

## Why

After the twenty-fourth round, 8 of the 174 habit programs ran to the end and printed something else than Python, and of the 30 whole programs sessions had written, the ones that ran but gave other output did so for the same reasons: `7 / 2` is `3` in Ahsare, `-7 % 3` is `-1`, `a or b` is a Bool, single quotes are raw, braces in a string put in a value, `print(True)` writes `true`, `print(2.0)` writes `2`, `print(['a'])` writes `["a"]`. Each was said in the reference, and each was silent where it happened: the worst kind of difference for a model that writes Python and trusts the result.

These are not spellings that were errors, so the rule of the twenty-first round ("only a program that was an error reads differently") cannot take them. They need a decision per program. The file's name is that decision: a program in a file named `.py` was written as Python and is read as Python wherever the two languages differ in silence.

## What changes in such a program

| Written | Python's result, in every engine |
| --- | --- |
| `'a\n'`, `"tab\t"`, `'\x41'`, `'\u00e9'`, `'\0'`, `'\d'` | Python's escapes in both quotes; an escape Python does not know keeps its backslash |
| `"{name}"`, `'{}'` without `f` | the braces are text; `f"{x}"`, `f'{x}'` put the value in, `{{` / `}}` are braces |
| `r'\d+'`, `b'..'`, `u'..'` | raw text; bytes read as text; plain text |
| `"{} has {:>3}".format(a, n)` | the fields are found in the text |
| `7 / 2`, `x /= 2` | `3.5`: the divisor is made a Float (`2` → `2.0`, a name → `n * 1.0`) |
| `-7 % 3`, `k %= m` | `2`: `((a % b) + b) % b`, for a divisor that reads the same twice |
| `name or "anon"`, `xs and xs[0]` | one of the two values, the second worked out only when it is chosen; in the condition of an `if` or a `while` they stay as they were, since only the truth counts there |
| `print(x)`, `str(x)`, `repr(x)`, `f"{x}"`, `map(str, xs)` | Python's text: `True`, `False`, `None`, `3.0`, `1e+16`, `['a', "it's"]`, `{'k': 1}`, a record as `P(x=1, y=2)`; a class's `__str__` comes first |
| `json.dumps(x)` | `[1, 2]`, `{"a": true}`, non-ASCII as `\uXXXX` |

How: `ahsare` adds the line `# ahsare: python` at the end of a `.py` file when it reads it (`lexer::source_for_path`; no line moves, and a program may carry the line itself). The lexer reads strings by Python's rules when the line is there and puts a mark after the end of the tokens; the parser takes the mark off and the tree pass (`habit_py.rs`) rewrites `/`, `%`, `and`, `or`, `print`, `str`, `repr` and `json.dumps` into what the language has. Two new internal built-ins (`__py_str`, `__py_repr`, `__py_json` in `pyrt.rs`) write values as Python does; like the other internal built-ins they run in the interpreter only, so `ahsare build` refuses such a program and `ahsare run` answers from the interpreter, which still makes its own machine code.

## What does not change

- A program without the line, and every `.ahs` file: the comparers of the earlier rounds show no difference (below).
- Maps are walked in the order of their keys (Python: the order of insertion), a tuple is a list and prints as one, whole numbers stop at 64 bits, `"{:.1f}".format(2.55)` rounds the written decimal (Python rounds the binary value: `2.5`), two names for one object do not share changes.

## Measured

- Habit programs (`bench/habits`): 156 → 162 the same as Python, 8 → 2 printing something else (map order in `json.dumps`, the rounding above), 10 stop (`*args`, Int and tuple keys, `|` on sets and maps, `defaultdict`, `Counter`, `re`, `nonlocal`).
- 30 whole Python programs sessions wrote, unchanged, against their hidden cases: 13 → 14.
