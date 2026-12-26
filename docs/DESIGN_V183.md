# Ahsare 0.4: whole numbers that can grow run on 64 bits while they are small

> **Türkçe özet:** Derlenen Python programlarında 64 biti aşabilecek bir sayı, küçük olduğu sürece yine düz 64 bit makine işlemiyle hesaplanıyor; bir işlem 64 biti aşarsa o satır büyük sayıyla baştan çalışıyor.
> - **Yapılan.** DESIGN_V182'den beri büyüyebilen sayılar her adımda kutulu değer olarak işleniyordu. Artık yalnız aritmetikten oluşan bir satır (ör. `x = 3 * x + 1`, `if x % 2 == 0`) için iki biçim üretiliyor: sayılar küçükken doğrudan 64 bit işlemler, taşma olursa satırın bugünkü hali.
> - **Ölçülen.** collatz 33 → 25.5 ms (64 bitte duran eski hali 21 ms, Python 1321 ms); öteki döngü programları değişmedi.
> - **Sınır.** Fonksiyonların döndürdüğü büyüyebilen sayılar (fib) hâlâ kutulu.

Not released yet: in `main` after 0.4.0-alpha.13.

## Why

Since DESIGN_V182 a built Python program has whole numbers past 64 bits. A name that, as far as the program text tells, can grow past 64 bits is held as an `AV` (an Int or a Big), and every step on it checks kinds, boxes the result and stores it with reference counts. `collatz` (`x = 3 * x + 1` in a `while`) took 2.7 times the instructions of the 64-bit version, though its numbers never leave 64 bits.

## How

The emitter now knows which `AV` names only ever hold whole numbers (`Reps::wide`: names given the result of an operation on whole numbers, and nothing that is not one). A statement `name = e` or `name op= e`, or a condition, whose `e` is plain arithmetic (whole-number literals, names, `+ - * // %`, comparisons, `-`) on such names and on plain `int64_t` names, is emitted twice:

```c
if (AHS_LIKELY(x.tag == AT_INT)) {
    int64_t t1;
    if (AHS_RARE(__builtin_mul_overflow(3LL, x.u.i, &t1))) goto ahs_slow7;
    int64_t t2;
    if (AHS_RARE(__builtin_add_overflow(t1, 1LL, &t2))) goto ahs_slow7;
    x.u.i = t2;
    goto ahs_done8;
}
ahs_slow7:;
{ /* the statement as before: AV operations that go past 64 bits */ }
ahs_done8:;
```

The fast form reads and writes the Int inside the `AV` (no boxing, no reference counts: an Int holds nothing on the heap). Nothing in plain arithmetic has an effect, so a step that leaves 64 bits (or a division by 0 or -1) can start the statement again from the top as written, which gives the Big, or the error with its usual message. A fast form that would need a value of another kind or a temporary that holds a reference is dropped before it is emitted.

## Measured

Built programs, cpu ms (least of 7) and callgrind instructions against main 0ec85d9 (before DESIGN_V182): collatz 20.9 → 25.5 (1.95; was 33.0 and 2.71 with DESIGN_V182 alone); sumloop, bubble, sieve unchanged (1.000); fib 9.1 → 12.4 and strings 41.7 → 46.2 as with DESIGN_V182 (their numbers come from function results and from text).

## Checked

- `v183_tests.rs`: Collatz steps and numbers that leave 64 bits in the middle of a loop (in a sum, a product, a negation, a condition) and come back below it, built under ASan/UBSan against the interpreter; the C has the fast form. A name also given a text has none.
- 300 programs of `big_gen.py`, 300 hard programs (`hard_gen.py`): built against the interpreter and Python.

## Left

- A name a function returns, or passes on as an argument, is boxed at every step (`fib`).
- One check of the kind per statement: a loop body of several such statements checks each time.
