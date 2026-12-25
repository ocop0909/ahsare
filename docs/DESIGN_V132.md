# Ahsare 0.4: loops that raise, in machine code

> **Türkçe özet:** İçinde `raise` satırı olan döngüler artık makine koduna geçiyor ve `raise ValueError("...")` satırı hata metnini yardımcı fonksiyon çağırmadan kuruyor.
> - **Yapılan.** Makine kodunun maliyet kuralı, yorumlayıcıya devredilen her satırı her turda çalışıyor sayıyordu; bu yüzden içinde `raise` olan bir döngü, hata nadiren atılsa bile hep yorumlayıcıda kalıyordu. Artık `raise` satırının devri ücretsiz sayılıyor: hata atmak, devretmekten çok daha pahalı ve hata atan tur zaten yakalayıcıya gidiyor. Ayrıca `raise K("yazı")` ve `raise K(f"...")` satırları, hata metnini (`K: yazı`) her seferinde bir yardımcı fonksiyonu çağırarak değil, olduğu yerde kuruyor.
> - **Ölçülen.** `bench/pyspeed/try_loop.py` (ana kodda `except` satırını tek adımda karşılaştıran PR 191 zaten varken): 30 ms'den 20 ms'ye (Python 57 ms), işlemci talimatı 240 milyondan 161 milyona.
> - **Sınır.** Mesajı yazı olduğu kesin olmayan `raise` satırları (`raise ValueError(x)`) yardımcıyı çağırmaya devam ediyor.

Not released yet: in `main` after 0.4.0-alpha.13.

## Why

`bench/pyspeed/try_loop.py` (300,000 passes, `raise ValueError("x")` every tenth) ran 1.4 times Python's time. `docs/DESIGN_V131.md` matches the error to its `except` line in one step (30 ms against Python's 57 on this machine); two costs were left:

- The loop never got machine code. `bans` (vmjit_cg.rs) counts every instruction as run on every pass, and an instruction handed to the interpreter (`Op::TreeSt`, here the `raise`) as costing `HAND_OVER` on every pass: the loop's score went below zero and the whole loop stayed on the instruction list, though nine passes in ten never reach the `raise`.
- `raise ValueError("x")` raises `__py_raised("ValueError", "x")` (`docs/DESIGN_V26.md`), a helper call through the tree walker on every raise: about 2,000 instructions to make `"ValueError: x"`.

## How

- `bans`: a stretch handed over that is one `Op::TreeSt` whose statement is a `raise` (`VmCode::st_raises`) is worth 0. A raise costs thousands of instructions (the error, its text, the handler) against the hand-over's tens, and its pass leaves for the handler, which the interpreter runs until the loop's next entry. Errors inside machine code already went to the interpreter's handlers.
- `error_kinds` (habit_calls.rs): `__py_raised(kind, m)`, which is `kind + ": " + str(m)`, becomes the text `"kind: m"` when `m` is written text, and `"kind: " + m` when `m` is an interpolated text (`f"..."`): `str` of a text is the text. Any other message keeps the helper.

## Measured

`try_loop.py`, median of 11 wall runs on a 4-core cloud machine, main c0c9750 → this change: 29.9 → 20.1 ms (Python 3.13: 56.9 ms); instructions (callgrind, compiling on the running thread) 239.7M → 161.0M. Survey of 304 bench programs: the same output, no other program moved beyond noise.

## Checked

- `vmjit_tests::loops_that_raise_get_machine_code`: a loop raising every tenth pass gets machine code and prints what Python prints, at every threshold and compiled on the second core; `raise` with an f-string, an empty text and a `KeyError`'s `repr`.
- 4,600 generated try/raise programs (`ahsare-dream/whole-jit/tools/exc_gen.py`), main against this change, without machine code, with machine code from the first and second pass: the same output; built programs the same.
