# Ahsare 0.4: calls under nested `if`s and on the `else` side, on every core

> **Türkçe özet:** Çağrısı iç içe `if`'lerin altında ya da bir `if`'in `else`/`elif` tarafında duran döngüler de artık bütün çekirdeklerde, yorumlayıcıda da derlenen programlarda da.
> - **Yapılan.** Yüz on yedinci turdan beri yalnız tek bir `if` altındaki çağrı önceden hesaplanıyordu. Artık üç kata kadar iç içe `if`'ler ve `else`/`elif` tarafı da alınıyor: koşullar `and` ile birleştirilip (else tarafı `not koşul` olarak) çağrıyla birlikte önceden hesaplanıyor, çağrı yalnız döngünün de yapacağı yerde yapılıyor.
> - **Ölçülen.** 4 çekirdekli makinede yeni ölçüm programı (`bench/parallel/nested_if_loop.py`): yorumlayıcıda 131 ms'den 84 ms'ye, derlenmiş halinde 104 ms'den 57 ms'ye (Python yaklaşık 900 ms).
> - **Sınır.** Bir döngüde yine tek bir çağrı önceden hesaplanıyor: `if/elif/else`'in iki ayrı dalındaki iki farklı çağrıdan yalnız ilki alınıyor. Koşul gövdenin değiştirdiği bir adı okuyorsa döngü alınmıyor.

Not released yet: in `main` after 0.4.0-alpha.13.

## Why

Round one hundred and seventeen let a loop's call sit under one `if` whose condition is steady: the condition is worked out ahead with the call, and the call only where it holds. Two common shapes were left on one core:

```python
for r in readings:
    if r % 2 == 0:
        if r % 3 != 1:
            kept.append(score(r))

for r in range(n):
    if r % 5 == 0:
        skipped += 1
    else:
        total += score(r)
```

## How

`fit_with` now asks `guarded_call`, which walks the body's `if`s in order up to three deep. For each `if` with a steady condition it looks first for a call made on every pass of its `then` side, then inside the `if`s of that side, then on its `else` side (directly or inside its `if`s, which is how an `elif` is written). The guard is the chain of conditions joined with `and`, an `else` side as `not cond`, so a worker works out exactly the conditions the loop would, with the same short cuts, and makes the call only where the loop would. Everything after that is the machinery of rounds one hundred and seventeen to one hundred and twenty-nine: interpreter `__par_cond_N`, built `__par_lcond_N`.

## Measurements

4-core cloud machine, clang 18, five runs each, ms: `bench/parallel/nested_if_loop.py` `ahsare run` previous main 130 to 137, this build 82 to 122; built 103 to 132 against 54 to 61; Python 800 to 1015. With the machine-code layer off a probe of the same shape ran 387 against 135 ms in the interpreter.

## Checks

- `v137_tests.rs`: two and three `if`s deep over a range and a named list, the `else` side, an `elif`, a condition that reads what the body changes (not taken), an error under the inner `if`: the interpreter prints what it prints with the analysis off; a built program prints the same on four threads forced and on one.
- 300 random programs (`gen7`: list and range loops whose call sits two or three `if`s deep, on the `else` side or under an `elif`, with errors, breaks, `continue` and bodies that change the list): interpreter on one thread, forced on four and with defaults the same apart from cases that differ on the previous main too; interpreter against built program differs on exactly the same programs as the previous main; built on one thread, four threads forced and the previous main the same.
