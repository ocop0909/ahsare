# Ahsare 0.4, twenty-sixth round: handlers that tell kinds of error apart

> **Türkçe özet:** Python'da bir `try` birden çok `except` satırı taşır ve her biri bir hata türünü yakalar: `except ValueError as e:` ile `except KeyError:` ayrı işler. Ahsare'de bir `try` yalnızca bir yakalama bloğu alıyordu ve o blok her hatayı yakalıyordu; ikinci bir `except` satırı programı durduruyordu.
> - **Yapılan.** Bir `try` artık birden çok `except` satırı alır; her satır adını verdiği türü ve o türden gelenleri yakalar (`LookupError` hem `KeyError` hem `IndexError` yakalar, `Exception` hepsini). Hiçbir satır almazsa hata yoluna devam eder. Programın kendi hata sınıfları (`class NotFound(AppError):`) de tür sayılır. `try` .. `except` .. `else`, blok içinde tek başına `raise` (aynı hatayı yeniden fırlatır) ve `raise X(..) from e` de yazıldığı gibi çalışır. Yakalanan hatanın metni Python'un yazdığı gibi: `list index out of range`, `invalid literal for int() with base 10: 'zz'`, `'b'`.
> - **Kural.** Türleri ayırma, `.py` dosyalarında ve iki `except` satırlı bir `try` taşıyan programlarda (bu önceden hataydı) geçerli. Böyle olmayan bir `.ahs` dosyasında tek `except` eskisi gibi her hatayı yakalar.
> - **Yol üstünde düzelen.** Bir fonksiyonun içinde aynı adla yazılmış iki iç fonksiyon (`def f` iki ayrı dalda) hep ilkini çağırıyordu; artık her kullanım kendinden önce yazılanı çağırır.
> - **Ölçülen.** Modellerin yazdığı 30 tam Python programından değişmeden çalışan 14'ten 15'e çıktı; yeni dört alışkanlık programı Python'la aynı çıktıyı veriyor.

Not released yet: in `main` after 0.4.0-alpha.9.

## Why

A model writes error handling the way Python has it:

```python
try:
    v = parse(s)
except ValueError as e:
    print("bad value:", e)
except KeyError:
    print("missing")
```

Before this round a `try` took one handler, which took every error, and the second `except` line stopped the program with `Expected end of line`. Of the 30 whole programs sessions wrote, one stopped there (the calculator, which raises its own `EvalErr` and catches `SyntaxErr` and `RecursionError` apart). A single `except ValueError as e:` ran, but caught a `KeyError` as well, and printed `e` as the bare message.

## What changes

| Written | Read as |
| --- | --- |
| `except ValueError as e:` / `except (TypeError, KeyError):` / `except mod.Error:` | the handler takes errors of those kinds and of the kinds below them |
| several `except` lines | the first that takes the error runs; none, and the error goes on |
| `except:`, `except Exception:`, `except BaseException:`, `except e:` | every error |
| `raise ValueError("x")`, `raise NotFound("x")` | an error whose text is `ValueError: x`, so a handler can tell its kind; `e` in the handler is `x` |
| `raise` alone in such a handler, `raise e` | the same error again, with its kind |
| `raise X("..") from err` | `from` and what follows go (Python keeps the cause; nothing here reads it) |
| `try:` .. `except ..:` .. `else:` | the `else` block runs when the `try` block raised nothing, outside the handlers |
| `e.msg`, `e.message`, `e.args` of a caught error | its text; `[text]` |

The kinds of the language's own errors: division by zero is `ZeroDivisionError`, an index out of range `IndexError`, a missing key `KeyError`, a text that is not a number `ValueError`, the call depth `RecursionError`, a missing file `FileNotFoundError`, a wrong kind of value `TypeError`, a missing method or field `AttributeError`, an unknown name `NameError`; the rest are `Exception`. The parents are Python's: `KeyError` and `IndexError` under `LookupError`, `ZeroDivisionError` under `ArithmeticError`, `FileNotFoundError` under `OSError`, `RecursionError` under `RuntimeError`, all under `Exception`, and `Exception` under `BaseException`. A class of the program whose base is an error (`class NotFound(AppError):`) is a kind under that base. `IOError` and `EnvironmentError` are `OSError`.

A caught error's text is written as Python writes it for the common cases (`list index out of range`, `division by zero`, `invalid literal for int() with base 10: 'zz'`, `could not convert string to float: 'x'`, `pop from empty list`, `maximum recursion depth exceeded`, `[Errno 2] No such file or directory: 'name'`, a missing key as `'b'`); the others keep the language's words.

## The rule

Telling kinds apart changes what a program with one `except ValueError as e:` does when something else goes wrong, and what `e` holds. So it holds only where the program says it is Python: in a file read by Python's rules (a `.py` file or one with the line `# ahsare: python`, docs/DESIGN_V25.md), and in a program with a `try` that has two `except` lines, which stopped with an error before. Everywhere else a `.ahs` file runs as it did: one handler, every error, the bare message.

## How

The token pass (`habits.rs`) decides once per program (`tells_kinds`). In such a program every `except` line carries the kinds it takes as a text after its name (`except e "ValueError,KeyError":`, `""` for all), and `raise Kind(msg)` of a known kind becomes `raise __py_raised("Kind", (msg))`. The parser reads the `except` lines of one `try` into one handler that holds the error under a hidden name and runs the first block whose kinds take it (`__py_caught`), binding the name with `__py_message`; none, and it raises the hidden name again. The tree pass (`habit_calls.rs`) gives `raise` of the program's own error classes the same form, hands the handlers the table of those classes and their bases, and reads `e.msg` and `e.args`. The helpers are plain functions of the language (in `PRELUDE`), so every engine runs such a program: the interpreter, its machine code and `ahsare build`.

On the way: two inner functions of one name in one function (`def f` in two branches of `compile_expr`) were both reached as the first. A use now names the one written last before it (`habit_lift.rs`).

## What does not change

- A `.ahs` file without a `try` of two `except` lines: the comparers below show no difference.
- An object is still a value: two names for one object do not share changes; Int and tuple map keys, `*args`, `|` on sets and `re` are the next pieces.

## Measured

- Habit programs (`bench/habits`): four new ones for this round (`except_kinds`, `except_else_raise`, `error_class_kinds`, `inner_same_name`), 178 in all. Before: 162 the same as Python, 3 printing something else, 13 stopping (the new four among them). Now: 166, 2, 10; the 10 that stop are the pieces still to come (`*args`, Int and tuple keys, `|`, `defaultdict`, `Counter`, `re`, `nonlocal`).
- 30 whole Python programs sessions wrote, unchanged, against their hidden cases: 14 → 15 (the calculator, `rep-w-calc`, now passes all 18; it needed both several `except` lines and the inner functions of one name). Of the 15 left, 3 give other output because two names for one object do not share changes; the rest stop at Int and tuple keys, `-` on sets, `fractions`, slice assignment, or `import desk`.
- Old build (`main` 274a1c2) against new, every engine as `ahsare run` picks it: 98 programs of the repository, 0 different; 3708 programs for the new paths of earlier rounds, 0 different; 2000 random programs, 0 different; 14,928 programs at the limits, 0 different.
- Language tests 418 passed, the browser build's 153 checks, `scripts/native_equivalence.py` 0 mismatched.
