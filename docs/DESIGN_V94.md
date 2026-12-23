# Ahsare 0.4: an Int and a Float compare exactly

> **Türkçe özet:** Bir tam sayı ile bir ondalık sayı artık tam olarak karşılaştırılıyor, Python'daki gibi.
> - `2**53 + 1 == 2.0**53` önceden `true` idi (tam sayı önce ondalığa çevrilip yuvarlanıyordu); şimdi `false`, `2**53 + 1 > 2.0**53` de `true`.
> - Yorumlayıcıda, çalışırken üretilen makine kodunda (JIT), `ahsare build` ile derlenen programda, `in`, `.index`, `.count`, liste eşitliği ve sıralamada aynı kural.
> - 2^53'ten küçük sayılarda hiçbir şey değişmedi; bu sayılarda karşılaştırma eskisi kadar hızlı.

Not released yet: in `main` after 0.4.0-alpha.11.

## Why

A Float holds every whole number only up to 2^53. Ahsare compared an Int with a Float by making the Int a Float first, so above 2^53 two different numbers could compare equal: `9007199254740993 == 9007199254740992.0` was true, `9007199254740993 > 9007199254740992.0` false, and `9007199254740993 in [9007199254740992.0]` true. Python compares the two exactly. Programs meet such Ints as timestamps in nanoseconds, hashes, ids and `2**63 - 1` bounds set beside a Float limit.

## What

- `value.rs`: `int_float_cmp` (in `eval_cmp`) and `int_float_eq` compare an Int at least 2^53 in size with a Float by `stdlib::cmp_int_float`, which compares without rounding; `NaN` is unequal to everything as before. The quick paths of the instruction loop (`number_cmp`, `number_op`, `number_plain`) keep the Float comparison while the Int is below 2^53: `number_cmp` tests the Int's Float (`|x| < 2^53` is one instruction less than the test on the Int) and answers larger ones out of line (`far_int_cmp`); `number_op` and `number_plain` leave a comparison with such an Int to `eval_cmp` and test nothing for arithmetic.
- `stdlib.rs`: `in`, `.index`, `.count` and the searches over lists of Ints or Floats use `int_float_eq`.
- `vmjit_cg.rs`: a comparison of an Int with a Float in machine code leaves to the instruction list when the Int is 2^53 or more in size (`iadd` + `icmp` + branch); the instruction list then compares exactly.
- Built programs: `ahs_cmp`, `ahs_py_equal` and the typed comparison of an Int with a Float call `ahs_cmp_if` / `ahs_cmp_fi`, which compare exactly past 2^53.

The change holds in Ahsare programs as well as in Python files: in both, `9007199254740993 == 9007199254740992.0` is now false.

## Checked

- 20 random programs of 300 comparisons each (every operator, Ints near ±2^53, ±2^62 and ±(2^63 - 1), Floats near them, `in`, list equality, `sorted`, and a hot loop long enough for the JIT): the interpreter with and without the JIT gives Python's output in all; built programs too, apart from two whose loop goes past 2^63, which stop with `Integer overflow` and are rerun by the interpreter as before.
- The crate's tests, with three new ones in `v92_tests.rs`.

## Cost

Instructions counted by callgrind, interpreter without the JIT, 800,000 passes: `i * 0.5` as before; `i < lim` (Int against Float) about 6 more instructions a comparison (3%). With the JIT a loop of 8,000,000 such comparisons takes 13.6 ms instead of 11.9 ms. A loop whose Ints are always past 2^53 leaves machine code at its first comparison and runs in the instruction list (3,000,000 passes in 73 ms, Python 207 ms).

## Limits

- An Int above 2^53 divided by `/` can still differ from Python in the last digit (the Int is made a Float first).
