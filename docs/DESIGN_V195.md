# Ahsare 0.4: more errors caught by `except` carry Python's kind

> **Türkçe özet:** Python kurallarıyla okunan programlarda `except Exception as e` ile yakalanan sıralama (`sorted([1, 'a'])`), yineleme (`list(5)`), indeks ve çağrı hatalarının adı artık Python'daki gibi `TypeError`; `int(float('inf'))` `OverflowError`. Hem yorumlayıcıda hem derlenmiş programda.
> - **Ölçülen.** 82 tek hatalı programda Python'la aynı hata adı 53 → 69; 150 rastgele hata yakalama programında Python'la aynı çıktı 111 → 121.
> - **Sınır.** Hata adı hâlâ mesajdan bulunuyor; Ahsare'nin hiç hata vermediği ya da derlemeyi reddettiği durumlar (ör. `range('a')`, `hash([1])`) değişmedi.

Not released yet: in `main` after 0.4.0-alpha.13.

## Why

Ahsare's errors are messages; in a Python program `type(e).__name__` and `except TypeError:` take the kind from the message (`__py_kind` in `habit_calls::PRELUDE`, the same helper in every engine). Several messages were not in its table, so the error was an `Exception`: `except TypeError:` did not take it, and `type(e).__name__` printed `Exception` where Python prints `TypeError`. Found while checking sorts by a key (DESIGN_V190): 37 of 450 random programs printed `Exception` there.

## How

`__py_kind` names as `TypeError` the messages with ` cannot order ` (`sorted`, `sort`, `min`, `max`, `by` of values that do not order), `Cannot iterate over`, `Cannot index into`, `index must be an integer`, `is no function taking` (a lambda called with the wrong number of arguments) and `needs a text of one character` (`ord`), and as `OverflowError` the messages `Cannot convert inf` and `Cannot convert -inf`, before the rule that makes other `Cannot convert` messages a `ValueError`.

## Checked

- 82 programs that each raise one error Python names (`/tmp/s22/ekinds.py`): same kind as Python 53 → 69 in the interpreter without and with machine code and built; the other 13 are errors Ahsare does not raise or refuses to build, as before.
- 150 random programs of `stability`'s `exc_gen.py` (raising and catching): same as Python 111 → 121, none that agreed before differs now.
- `cargo test -p ahsare-lang`: 882 passed.
