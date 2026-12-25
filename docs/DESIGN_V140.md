# Ahsare 0.4: a different call on each side of an `if`, on every core

> **Türkçe özet:** `if` dalında bir çağrı, `else` dalında başka bir çağrı yapan döngüler artık iki çağrıyı birlikte bütün çekirdeklerde önceden hesaplıyor, yorumlayıcıda da derlenen programlarda da.
> - **Yapılan.** Yüz otuz yedinci turdan beri bir döngüde yalnız ilk bulunan çağrı önceden hesaplanıyordu; `if ...: a(x) else: b(x)` biçiminde `b` tek çekirdekte kalıyordu. Artık iki çağrı tek bir `a(x) if koşul else b(x)` olarak önceden hesaplanıyor; koşul her turda aynı sonucu verdiği için her tur kendi dalının değerini alıyor.
> - **Ölçülen.** 4 çekirdekli makinede siparişleri iki farklı yolla fiyatlayan yeni ölçüm programı (`bench/parallel/two_call_loop.py`): `ahsare run` 100 ms'den 50 ms'ye, makine kodu katmanı kapalıyken 240 ms'den 103 ms'ye, derlenmiş halinde 73 ms'den 35 ms'ye (Python yaklaşık 710 ms).
> - **Sınır.** İki çağrının her biri yalnız kendi dalında yazılı olmalı; bir tur iki çağrıyı birden yapıyorsa (biri `if`'in dışında) yine yalnız biri alınıyor.

Not released yet: in `main` after 0.4.0-alpha.13.

## Why

Round one hundred and thirty-seven took a call under nested `if`s or on the `else` side, but still one call per loop. A loop that picks one of two functions by a condition kept the second on one core:

```python
for o in orders:
    if o % 3 == 0:
        prices.append(by_weight(o))
    else:
        prices.append(by_distance(o))
```

## How

`guarded_call` now looks at both sides of each steady `if`. When the `then` side makes a call `a` (on every pass of that side, or under its own `if`s) and the `else` side another call `b`, and each is written only on its own side of that `if` (counted over the whole loop body), the two are joined as one expression `a if cond else b`. Its guard is `(cond and guard_a) or (not cond and guard_b)`, or none when both sides make their call on every pass. `LoopFit` carries the places the loop writes the calls (`sites`), and `replace_call` puts the read of the value worked out ahead at each of them in one walk, with the joined expression as the call made when no value is ready.

The condition is steady, so on any pass the loop reaches `a`'s place only where `cond` holds, which is where a worker computed `a`; the value read there is `a`'s. When no value is ready the joined expression is evaluated again at that place, and `cond` again picks `a`. Everything after that is the existing machinery: interpreter `__par_item_N` and `__par_cond_N`, built `__par_loop_N` and `__par_lcond_N`.

## Measurements

4-core cloud machine, clang 18, five runs each, ms: `bench/parallel/two_call_loop.py` `ahsare run` previous main 99 to 104, this build 45 to 56; with the machine-code layer off 228 to 253 against 100 to 109; built 64 to 75 against 34 to 37; Python 688 to 726.

## Checks

- `v140_tests.rs`: two calls over a named list and a range, a number on one side and a text on the other, an `elif` whose two sides call, a nested `if` on one side, the same call on both sides with a call after the `if` (one call taken), an error on one side: the interpreter prints what it prints with the analysis off; a built program prints the same on four threads forced and on one.
- 250 random programs (`gen8`: list and range loops with a different call on each side of an `if`, an `elif` or a nested `if`, with errors, breaks, `continue` and bodies that change the list): interpreter on one thread, forced on four and with defaults the same apart from cases that differ on the previous main too; interpreter against built program differs on the same programs as the previous main; built on one thread, four threads forced and the previous main the same.
