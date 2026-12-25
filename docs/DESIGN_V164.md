# Ahsare 0.4: halfway Floats printed as Python prints them

> **Türkçe özet:** Tam ortada kalan ondalık sayılar (ör. `1013309916158341.25`) artık Python'daki gibi yazılıyor (`…341.2`, önceden `…341.3`).
> - **Yapılan.** Bir ondalık sayının en kısa yazılışı için iki aday eşit uzaklıktaysa Python çift basamaklı olanı seçer; Ahsare Rust'un kuralıyla yukarıdakini seçiyordu. Yorumlayıcıda, makine kodunda ve derlenmiş programlarda Python kuralı uygulanıyor.
> - **Ölçülen.** 30.000 rastgele ondalık sayıda Python'dan farklı yazılan 552 sayıdan 0'a. Gerçek programlara benzeyen yeni rastgele program setlerinde (7.500 program) makine kodu ile yorumlayıcı arasında hiç fark yok; Python'la kalan farkların hepsi başka kurallardan.
> - **Sınır.** Yalnız Python programlarında; Ahsare'nin kendi programları Rust'un yazılışını korur.

Not released yet: in `main` after 0.4.0-alpha.13.

## Why

A stability round compared, for each of 7,500 new random programs, the interpreter, machine code at three thresholds (`AHSARE_JIT_AT=1` in place, `=2` on the second core, the usual thresholds), built programs and Python 3.13 (generators `ahsare-dream/whole-jit/stability/real_gen.py` for programs shaped like real ones — classes with inheritance and `super`, functions, dicts, lists, strings, exceptions, nested loops — and `hard_gen.py` for values whose kind changes in a loop, numbers past 64 bits, two names for one list, nested lists, lists of objects, `while`, recursion and floats). Machine code and the interpreter agreed everywhere. The one difference from Python inside Ahsare's own reach was the last digit of some floats: `round(b, 6)` of `1013309916158341.25` printed `1013309916158341.3`, Python `1013309916158341.2`.

Both strings read back to the same double, which lies exactly halfway between them. Python's `repr` (David Gay's shortest mode) takes the one with the even last digit; `python_float` (pyrt.rs) took the digits of Rust's `{:e}`, which takes the upper one, and so did `sb_put_py_float` in `aot_runtime.c` (it lays out `sb_put_float`'s digits, which follow Rust on purpose).

## How

`to_even` (pyrt.rs) and `py_float_to_even` (aot_runtime.c): when the last digit is odd and the exact value of `x` has exactly one digit more, a 5 (`halfway_digits`: with `x = m × 2^e`, `m` odd, the exact digits are those of `m × 5^-e` below one, or of the whole number without its trailing zeros), the lower spelling is taken if it reads back to `x`. The test costs a few integer steps, and the rare halfway case one more parse: printing 300,000 floats takes 1.2% more instructions.

## Checked

- `v160_tests.rs`: seven halfway values against Python's spelling, and values that are not halfway untouched; a Python program prints them so.
- 30,000 random doubles (`print(x, -x)`): interpreter and built program against Python, 552 → 0 differences.
- 3,000 hard programs: differences from Python 239 → 227, all 227 Python's limit of 4,300 digits for `str` of an integer (Python stops the program, Ahsare prints the number). Machine code against the interpreter: 0 differences before and after.

## Found, not in this change

- Built programs have no numbers past 64 bits: of 100 hard programs built, 43 stop with `Integer overflow` or `Cannot convert "18446744073709551616" to Int` where the interpreter goes on. `ahsare run` shows the interpreter's result whenever the built program ends with an error, so a run reads right; `ahsare build` alone does not.
- Python's message for `1 // 0` is `integer division or modulo by zero`; Ahsare gives `division by zero` (68 of 3,000 programs that print `str(e)`).
