# Ahsare 0.4, forty-fifth round: a built program adds to a text in place

> **Türkçe özet:** `ahsare build` ile derlenmiş programlarda `out += "..."`, `s = s + "x"` ve `t = "{t}y"` her seferinde metnin tamamını yeni bir yere kopyalıyordu: 400.000 parçayla metin kuran `bench/textmap/concat` 3,49 sn sürüyordu (yorumlayıcı 0,028 sn). Tek sahibi olan bir metin artık yerinde büyüyor, yeri dolunca iki katına çıkıyor; aynı program 0,009 sn.

Not released yet: in `main` after 0.4.0-alpha.9.

## Why

A built text (`AStr`) was made once and never changed, so `x += v` on a text always made a new text of the whole length and let the old one go. Building a text piece by piece cost time in the square of its length: `bench/textmap/concat` (400,000 pieces) took 3.49 s built and 0.028 s interpreted, and 200,000 one-character `s += "x"` took 0.94 s.

## What changed

- `AStr` keeps how much room its bytes have (`cap`).
- `x += v`, `x = x + v` (when `v` cannot change `x`) and `x = "{x}..."` (when the other parts cannot change `x`) on a name held in a C variable of its own go through `ahs_append_place` / `ahs_text_append_place`. When `x` is a text that only it owns, the new bytes are written after the old ones, the room doubling (at least 32 bytes) when it runs out; the character count is kept up to date and the position marks of round forty-three are dropped. In every other case (a shared or literal text, a number, a list, a value of another kind, `x += x`) the statement does what it did before: `x + v`, or the interpolation, stored in `x`, with the same errors.
- A caller's value lent to a function (`(*a0)`) is never grown in place.

## Measured

Built with clang 18 on the cloud machine:

| Program | before | after | interpreter |
| :--- | ---: | ---: | ---: |
| `bench/textmap/concat` | 3.49 s | 0.009 s | 0.028 s |
| `s += "x"`, 200,000 times | 0.94 s | 0.004 s | |
| `s = s + "x"` and `t = "{t}y"`, 100,000 times each | 0.42 s | 0.005 s | 0.16 s |

## Checked

- 250 random programs that add texts, numbers, Floats and lists to names with `+=`, `x = x + v` and `x = "{x}..."` in loops, under `if`, after `keep = x` (so the text is shared) and inside `try`/`except` blocks: built and interpreted printed the same output and the same first error line, 121 of them stopping on an error on purpose. The 5 others hit the interpreter's memory limit where the built program stops at its 40,000,000-byte text limit, a difference older than this round. 40 of them, and the three timing programs, built with AddressSanitizer, UndefinedBehaviorSanitizer and leak detection ran clean.
- `scripts/native_equivalence.py`: 54 programs matched (the 2 others use what `build` refuses, as before). The `aot` lang tests (30) and `run_native_cli` (14) passed.
