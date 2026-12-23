# Ahsare 0.4: `pow(base, exponent, modulus)`

> **Türkçe özet:** Üç bağımsız değişkenli `pow` geldi.
> - `pow(3, 200, 10**9 + 7)` gibi modüler üs artık çalışıyor; önceden program "pow 2 bağımsız değişken ister" diyerek hiç başlamıyordu.
> - Her Int için tam: ara çarpımlar 128 bitte, sonuç modülün işaretini taşıyor; eksi üs tersini alıyor (`pow(2, -1, 7)` 4).
> - 3.000 rastgele çağrıda (en büyük ve en küçük Int'ler, eksi modüller, hatalar) yorumlayıcı ve derlenmiş program Python'la aynı. Ahsare programlarında da var.

Not released yet: in `main` after 0.4.0-alpha.10.

## Why

Modular powers are everywhere in the programs models write: hashing, number puzzles, inverses modulo a prime. `pow` took two arguments only, and the checker refused a program with `pow(a, b, m)` before it ran. Writing `a ** b % m` instead overflows an Int for any real exponent.

## What

- stdlib.rs `power_mod`: square and multiply with each product in 128 bits, so every Int works; a negative exponent takes the inverse by Euclid's steps; the result has the sign of the modulus, as `%` gives it. Bools count as whole numbers. Python's errors: `pow() 3rd argument cannot be 0`, `base is not invertible for the given modulus`, `pow() 3rd argument not allowed unless all arguments are integers`.
- The checker takes three arguments for `pow`; built programs call the runtime's `ahs_f_pow_mod`, which multiplies modulo `n` in one 64-bit product when both numbers fit in 32 bits and by doubling otherwise, so it needs no 128-bit numbers from the C compiler.

## Checked

- 3,000 random calls (0, 1, -1, primes, 2^31 - 1, 2^32, 2^61 - 1, 2^62, the largest and smallest Ints, random Ints up to 10^18, exponents up to 2^63 - 1 and down to -2^63, Floats and Bools): interpreter and built programs print what Python 3.13 prints, errors included.
- `v87_tests.rs`; the crate's tests, clippy, `scripts/native_equivalence.py`.
