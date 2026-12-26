# Ahsare 0.4: recursion counters and bounded sums stay plain numbers in built programs

> **Türkçe özet:** Derlenen Python programlarında, kendini `n - 1` ile çağıran fonksiyonların sayacı ve `while j < n: j += i` gibi döngü koşuluyla sınırlı toplamlar yeniden düz 64 bit sayı olarak tutuluyor; ayrıca 64 bite yakın bir sayıdan başlayan toplamın derlenmiş programı durdurması düzeltildi.
> - **Yapılan.** Bir fonksiyonun kendine geçirdiği `p ± k` çağrı derinliği sınırıyla, bir toplam ise adını başka yerde aldığı değerlerden başlayarak sınırlanıyor; negatif olmayan değerler ve `while j < n` koşulu da hesaba katılıyor.
> - **Ölçülen.** Çok çekirdekli bölme (fork-join) gelmeden önceki main üzerinde fib 12.4 → 9.4 ms (büyük sayılardan önceki hali 9.4 ms); sieve, bubble, sumloop ve diğerleri büyük sayılardan önceki hızında. `x = 9223372036854775000; x += 1` artık Python'un sonucunu veriyor.
> - **Sınır.** Yalnız Python programlarında. İki çağrısını çekirdeklere bölen özyineleme (bugünkü fib) bu kuraldan yararlanmıyor: bölünen çağrının sayacı kutulu değer olarak geçiyor. Fonksiyon sonuçları da hâlâ kutulu.

Not released yet: in `main` after 0.4.0-alpha.13.

## Why

DESIGN_V182 keeps a whole number as a plain `int64_t` only where the emitter can tell it stays below 2^62; anything else is a value that can become a number past 64 bits. Two cases were judged wrongly:

- In `def fib(n): ... fib(n - 1)`, the parameter `n` seemed to grow by one at each pass of the analysis, so it became a boxed value: `fib` took 12.4 ms built, against 9.4 ms before DESIGN_V182.
- A running sum (`x += e`) was taken to stay below 2^(bits(e) + 30), whatever `x` started at. `x = 9223372036854775000` followed by `x += 1` a thousand times was then a plain `int64_t`, and the built program stopped with `Integer overflow` where Python prints 9223372036854776000.

## How

**Running sums start where the name starts.** The reach of a name (`Reps::bits`) is now kept in two parts: the values its other statements give it (`key`), and its running sums (`key~`). A sum `x + e` assigned to `x` reaches `step + 30` bits from a start below `step + 28` bits (at most 2^29 passes add below 2^step each), and one bit past the larger of the two otherwise. The sum's own reach is never part of its start, so the analysis still settles.

**A function's counter.** In `f`, an argument `p ± e` of a call of `f` itself, where `p` is the parameter in that place, is a running sum on that parameter: calls go only so deep. `fib`'s `n` was a plain `int64_t` again; since built fork-join (#235 and after) splits `fib(n - 1) + fib(n - 2)` over cores, its calls go through a made function whose parameters are boxed values, and `n` is one again there. Recursion that is not split (one call, or calls that are not pure) keeps the plain counter.

**Bounded by the loop.** The emitter now knows which Ints are never below 0 (`TV::nonneg`, and `Reps::neg` for names that may be given a value below 0): literals of 0 or more, `len`, a `range` variable from a start of 0 or more, `a % b` with `b` of 0 or more, sums, products and quotients of such values. In the body of `while j < e` (or `<=`), a sum `j += s` before anything else gives `j` a value, with `j` and `s` never below 0, is below `e` before the step and below `e + s` after it: its reach is one bit past the larger of the two, whatever the number of passes. So the sieve's `j = i * i; while j < n: j += i` keeps `j` a plain `int64_t`.

## Measured

Built programs, cpu ms (least of 7) and callgrind instructions, against main 0ec85d9 (before DESIGN_V182), measured before built fork-join reached main: fib 9.4 → 9.4 (1.57; 12.4 after DESIGN_V182), sieve 84.0 → 84.0 (1.000; 131 with the start-bounded sums alone, before the loop bound), bubble, calls, mandel, matmul, records, sumloop, wordcount unchanged; collatz 21.2 → 25.8 and strings 41.9 → 46.3 as after DESIGN_V183. Against main 67a7681 (with fork-join): fib 20.0 → 19.0 cpu ms over its threads (instructions 1.001), the rest the same.

## Checked

- `v186_tests.rs`: a recursive counter and a running sum passed on as arguments are `int64_t` parameters, `acc * 3 + n` stays a value that can pass 64 bits; sums that start near 2^63 go past it as in Python; the sieve keeps `j` plain; built under ASan/UBSan against the interpreter.
- New generators in `ahsare-dream/whole-jit/stability/`: `rec_gen.py` (recursion with counters and growing accumulators, starts near 2^63), `wb_gen.py` (`while j < e: j += s` with starts, bounds and steps of every sign and size). Built against the interpreter and Python, with `big_gen.py` and the 100 hard programs.
