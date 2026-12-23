# Ahsare 0.4: a Python line that is only a value shows nothing

> **Türkçe özet:** Python kurallarıyla okunan bir programda yalnız bir değerden oluşan satır (`d.get("a")`, `5 + 5`, açıklama yerine yazılmış bir metin, `print("a") if m else print("b")`) artık ekrana bir şey yazmıyor; Python da yazmaz. Önceden iki motor da değeri yazıyordu (`1`, `10`, metnin kendisi, `()`). Ahsare programlarında değer satırları eskisi gibi gösteriliyor.

Not released yet: in `main` after 0.4.0-alpha.10.

## Why

In Ahsare a line that is only a value shows it (DESIGN_V2): `len(xs)` on a line prints the length. The parser marked such lines in `.py` files too, and `resolve_shows` printed every one that was not a call of a procedure or a list change. So a Python program printed lines Python does not: `d.get("a")` printed 1, a text used as a comment printed itself, and `print("a") if m else print("b")` printed `a` and then `()`. Found while writing the tests of DESIGN_V83.

## What

The parser does not mark a value line of a program read by Python's rules, so it runs for its effects and shows nothing, on the interpreter and in built programs alike. Passes that read the mark (`habit_set`, `habit_calls`, `habit_lift`, the method rewriter) take a line with or without it, as they did for lines inside `print`.

## Checked

- Every `.py` program of the habit, everyday, pyspeed, loop and example sets: output unchanged on the interpreter (none of them had a value line).
- `v84_tests.rs`; the crate's tests, clippy, `scripts/native_equivalence.py`.
