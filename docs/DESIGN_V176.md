# Ahsare 0.4: counted while loops on every core

> **Türkçe özet:** `ahsare run`'da sayaçlı bir `while` döngüsü (`i = 0`, `while i < len(xs):`, gövdenin sonunda `i += 1`) artık `for` döngüsü gibi bütün çekirdeklerde çalışıyor.
> - **Yapılan.** Şimdiye kadar yalnızca `for` döngüleri birden çok çekirdeğe dağılıyordu; birçok programın listeyi gezmek için yazdığı sayaçlı `while` tek çekirdekte kalıyordu. Böyle bir döngü, sayacı ve sonu tam sayıysa sayacın geçtiği aralık üzerinde bir `for` olarak çalışıyor; değilse (örneğin sayaç `0.5`) yazıldığı gibi. Döngüden sonra sayaç `while`'ın bıraktığı yerde kalıyor: bir tur yapıldıysa sonda, hiç tur yoksa değişmeden, hata çıktıysa hatanın çıktığı turda. Yolda bir hata da düzeltildi: ilk satırı `i = k` olan ve çağrısı hem `i`'yi hem döngünün kendi adı `k`'yı okuyan bir `for`, birden çok çekirdekte `k`'nın döngüden önceki değerini kullanıp yanlış sonuç veriyordu.
> - **Ölçülen.** 4 çekirdekte yeni `bench/parallel/while_loop.py` (iki sayaçlı `while`, kelime başına puan): `ahsare run` 133 ile 186 ms arasından 109 ile 115 ms arasına (Python 80 ile 101 ms arası; bu programda yorumlayıcı tek çekirdekte Python'dan yavaş).
> - **Sınır.** Gövde döngüden çıkamaz (`break`, `return`), sayacı `continue` ile atlayamaz, sayacı ya da sonun okuduğu adları değiştiremez, programın bir şey değiştiren işlevlerini çağıramaz; son bir sayı, bir ad ya da bir adın `len`'i olmalı. Derlenen programlar bu döngüyü henüz tek çekirdekte çalıştırıyor.

Not released yet: in `main` after 0.4.0-alpha.13.

## Why

Many programs, AI-written ones among them, walk a list with a counter: `i = 0`, `while i < len(xs):`, `.. xs[i] ..`, `i += 1`. Every core was used only for `for` loops, so these stayed on one.

## How

`par::while_as_for`, in `par::rewrite_loops`: a `while i < n` or `while i <= n` whose body ends with `i += 1` (or `i = i + 1`), where

- `n` is a whole-number literal, a name, or `len` of a name;
- nothing in the rest of the body leaves the loop (`break` and `return`, outside inner loops), skips the count (`continue`), sets `i` or a name `n` reads, changes such a name in place (`xs[k] = ..`, a method of it, a call handed it whole), or calls one of the program's functions that changes anything;

and whose loop as a `for` is one [`loop_fit`] takes, becomes

```text
__while_s_N = i
__while_n_N = n            (n + 1 for `<=`)
if __par_ints(__while_s_N, __while_n_N):
    for __while_k_N in __while_s_N..__while_n_N:
        i = __while_k_N
        ..                 (the body without the count)
    if i < __while_n_N:
        i = __while_n_N
else:
    while i < n: ..; i += 1
```

The `for` is then worked out ahead as any loop. `n` is read once: nothing in the body can change it, so the `while` would read the same value on every pass. `i` ends as the `while` leaves it: at the end after a pass (the `for` leaves it one before, set after the loop), unchanged with none (the start is at or past the end), at the failing pass's count after an error. The new builtin `__par_ints` keeps the `while` as written for counts that are not whole numbers (`0.5`, `True`): `range` would refuse them.

Found on the way: `loop_fit` read `for k in ..: i = k` as a loop over `i` even when the call read `k` too, which the made function then got as a captured name with its value before the loop: four threads summed the wrong values (`for k in range(len(xs)): i = k; out.append(work(xs[k]))`). The alias is now taken only when the rest reads `i` alone. Built programs refused that program before (`unknown symbol`); they now build it.

## Measurements

4-core cloud machine, five runs each, ms: `bench/parallel/while_loop.py` `ahsare run` 133 to 186 (previous main) against 109 to 115; Python 80 to 101; built 29 to 32 (unchanged).

## Checks

- `v176_tests.rs`: `while` to a list's length, to a name, with `<=`, with `i = i + 1`, inside a function; no pass, a start past the end, a count of `0.5`; an error part way; the alias case above: the interpreter prints what it prints with the analysis off, and built programs what the interpreter prints. A `while` with `continue`, one that grows the list it counts to and one that moves its count are left as written.
- 300 random programs (471 loops taken) of counted `while` loops with starts of `0`, `0.0`, `True`, past the end, ends of names, lengths and of the list the body grows, `continue`, `break`, counts moved in the body, steps of 2, failing calls and calls that change a global: one thread, forced and default the same; one thread the same as the previous main; against Python, no difference the previous main does not have.
