# Ahsare 0.4: whole numbers past 64 bits in built Python programs

> **Türkçe özet:** `ahsare build` ile derlenen Python programları artık 64 biti aşan tam sayılarla çalışıyor (`2**100`, `a = a * 3 + i` döngüleri, büyük sayılı sözlük anahtarları), yorumlayıcı ve Python ile aynı sonucu veriyor.
> - **Yapılan.** C çalışma zamanına büyük tam sayı türü eklendi: dört işlem, `//` ve `%`, üs alma, `pow(a, b, m)`, `<<` `>>` `&` `|` `^`, karşılaştırma, yazdırma, sözlük anahtarı, `int("...")`, `float`, `round`. Derleyici her tam sayının ne kadar büyüyebileceğini hesaplıyor: döngü sayaçları, uzunluklar, `%` sonuçları ve onlardan çıkan küçük toplamlar düz 64 bit kalıyor; büyüyebilenler taşmada büyük sayıya geçen yoldan gidiyor.
> - **Ölçülen.** 100 zor programın derlenmiş hali: 57 → 100 yorumlayıcıyla aynı. Yeni büyük sayı üretecinden 600 program: derlenmiş hali hepsinde Python'la aynı. 11 döngü programından 9'u eskisiyle aynı hızda (komut sayısı 1.000); gerçekten büyüyebilen sayı taşıyan collatz 21 → 33 ms ve fib 9 → 13 ms (Python 1321 ve 106 ms).
> - **Sınır.** Yalnız Python programlarında; Ahsare'nin kendi programları 64 bitte `Integer overflow` ile durmaya devam ediyor.

Not released yet: in `main` after 0.4.0-alpha.13.

## Why

The interpreter has had Python's unbounded whole numbers since DESIGN_V89 (`Value::Big`, bigint.rs), under Python's rules only. Built programs had none: the stability round of DESIGN_V164 found that 43 of 100 hard random programs, built, stopped with `Integer overflow` or `Cannot convert "18446744073709551616" to Int` where the interpreter went on. `ahsare run` hid it (it shows the interpreter's result when the built program fails), `ahsare build` alone did not.

## How

**The runtime** (`aot_runtime.c`) has a tag `AT_BIG` beside `AT_INT`: an `ABig` holds a sign and a magnitude in base 2^32, never a value that fits 64 bits (`big_value` turns those back into Ints, so every Int is still `AT_INT`). Addition, subtraction, schoolbook multiplication and Knuth's division give `ahs_big_arith`, which `ahs_arith` reaches only when one side is a Big, or when two Ints overflow in a Python program (`ahs_py_order`); an Ahsare program still stops with `Integer overflow`. Python's `//` and `%` are made of truncating division as before (`ahs_f___py_mod` adds the divisor back for a Big too). The other places a whole number goes: `ahs_neg`, `abs`, `**` (by squaring, on overflow of the 64-bit loop), `pow(b, e, m)` (`big_pow_mod`), `<<` and `>>` (now compiled: `ahs_whole_shift`, `>>` rounding down), `&` `|` `^` (two's complement, `big_bitop`), comparisons with Ints, Floats and Bigs (`big_order_num`, exact against an Int, through the nearest Float against a Float), equality, sorting, `print`/`str`/`repr`/JSON (`sb_put_big`, nine digits per division), map keys (`\0g` and the digits, so a Big key never meets an Int key), `int()` of a long text or a large Float, `float()` (Python's `OverflowError` past the largest), `round`, type name `int`.

**The emitter** (`aot_dyn.rs`) keeps names that only ever hold Ints as plain `int64_t`. Such a name cannot become a Big, so in a Python program every whole-number value now carries how far it can reach (`TV::bits`, `|v| < 2^bits`): a literal its own size, `len` 40 bits, `a % b` the size of `b`, `a // k` the size of `a`, `min`/`max` the larger, a `range` variable within its bounds, a sum one bit more than the larger side, a product the sum of both. A name's reach is the largest value given to it (`Reps::bits`, worked out with the representations in the same passes), and one whose reach grows over three passes grows at each step of a loop: it may go past 64 bits. A running sum `x = x + e` (and `x += e`) is taken to grow by below `2^bits(e)` for at most 2^30 steps. Results within 62 bits stay `int64_t` with the old inline operations; the rest are an `AV` from `ahs_w_add`/`_sub`/`_mul`/`_neg`/`_abs`, which add with an overflow check and go to the Big path only past 64 bits. So a name that can grow is an `AV` (an Int or a Big), and the loop counters, lengths, remainders and bounded sums around it stay plain numbers.

For an `AV` whose kind is known only at run time, Python's `x % k` and `x // k` now have an inline Int case (`ahs_q_floormod`, `ahs_q_floordivk`) before the runtime call.

**The interpreter** got one fix found on the way: `pow(b, e, m)` with a side past 64 bits stopped with `TypeError: pow() 3rd argument not allowed unless all arguments are integers`; it now works by squaring modulo `m` (stdlib.rs `power_mod`).

## Measured

Built programs, cpu ms (least of 7) and callgrind instructions, main 0ec85d9 → this change, Python 3.13 for reference:

| program | before | after | instr | Python |
|---|---|---|---|---|
| bubble | 13.8 | 13.6 | 1.000 | 302 |
| calls | 6.2 | 6.2 | 1.000 | 179 |
| collatz | 21.0 | 33.0 | 2.709 | 1321 |
| fib | 9.2 | 12.6 | 2.300 | 106 |
| mandel | 4.1 | 4.1 | 1.000 | 208 |
| matmul | 10.2 | 11.2 | 1.000 | 205 |
| records | 8.7 | 8.8 | 1.000 | 91 |
| sieve | 80.0 | 82.3 | 1.000 | 839 |
| strings | 41.9 | 46.5 | 1.073 | 136 |
| sumloop | 4.9 | 4.9 | 1.000 | 406 |
| wordcount | 44.8 | 45.6 | 0.998 | 132 |

Over every `.py` program in `bench/` that builds (82): the same output from old and new builds. Besides the four above, two moved by more than wall-time noise: `pyspeed/funcval.py` 36 → 40 ms (instr 1.08; a sum passed through a lambda and back, so its reach grows at each call) and `parallel/small_items.py`, which first lost 24% until the parameters of a function a parallel comprehension calls took the reach of the range (70 → 69 ms, instr 1.03).

`collatz` (`x = 3 * x + 1` in a `while`) and `fib` (the sum of two calls) hold numbers that, as far as the program text tells, can grow past 64 bits: they are `AV`s now, the price of the right answer. `strings` sums `int(parts[1])`, a number read from text.

## Checked

- `v182_tests.rs`: a Python program over Bigs (arithmetic, `//` `%` of negatives, shifts, bit operations, `pow` with a modulus, map keys, sorting, `int()` of text, `float`, `round`) built under ASan/UBSan with leak checks against the interpreter; a bounded sum keeps no `ahs_w_` operation; an Ahsare program still stops at 64 bits.
- 100 hard programs (`hard_gen.py`), built against the interpreter: 57 → 100 the same.
- Crate tests of `ahsare-lang` (854), clippy with `-D warnings`.
- `big_gen.py` (new, `ahsare-dream/whole-jit/stability/`): random expressions over numbers around and far past 64 bits, all operators, mixed with Floats, map keys, loops that grow and fold a number. 600 programs: built and Python the same in all; interpreter and built the same once `pow(b, e, m)` was fixed.

## Left

- A name that can grow past 64 bits is a boxed value at every step, even while it is small: `collatz` takes 2.7 times the instructions. A number held as a plain `int64_t` that moves to a boxed value only when it overflows needs the emitter to keep two forms of the name.
- `pow(b, e, m)` with a negative `e` and a side past 64 bits stops with a `ValueError` in both engines (Python takes the inverse).
- Python's limit of 4,300 digits for `str` of an integer is not copied (DESIGN_V164).
