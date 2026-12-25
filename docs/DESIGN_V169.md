# Ahsare 0.4: the whole expression around a call, worked out ahead

> **Türkçe özet:** Bir döngünün önceden hesapladığı çağrı artık içinde durduğu ifadenin tamamına genişliyor: `cost(a) + cost(b)` gibi iki çağrı, `f(x) % 10`, `str(f(x))` ya da `max(f(x), f(2 * x))` bir bütün olarak bütün çekirdeklerde hesaplanıyor, yorumlayıcıda da derlenen programlarda da.
> - **Yapılan.** Şimdiye kadar yalnızca ilk çağrı önceden hesaplanıyordu; aynı ifadedeki ikinci çağrı her turda tek çekirdekte yapılıyordu. Artık her turda hesaplanan ve hiçbir şeyi değiştirmeyen en büyük ifade alınıyor.
> - **Ölçülen.** 4 çekirdekli makinede yeni ölçüm programı (`bench/parallel/two_calls.py`): `ahsare run` yaklaşık 32 ms'den 21 ms'ye, derlenmiş halinde 35 ms'den 21 ms'ye (Python yaklaşık 390 ms). İki nesnenin puanını toplayan bir döngüde yorumlayıcı 74 ms'den 40 ms'ye, derlenmiş 100 ms'den 56 ms'ye.
> - **Sınır.** İfadede ekrana yazan ya da bir şeyi değiştiren bir çağrı varsa (`f(x) + noisy(x)`) yalnızca ilk çağrı alınıyor; `and`/`or`'un ikinci yanı ve liste kavrayışları ifadeye katılmıyor.

Not released yet: in `main` after 0.4.0-alpha.13.

## Why

A loop worked out ahead the first call of the program's own functions it makes on every pass. In `out.append(cost(p[0]) + cost(p[1]))` that is `cost(p[0])`; `cost(p[1])` was made on every pass, on one core, so the loop could at best halve its time.

## How

`par::always_called` now lists, besides the calls, the operations (`a + b`, `-a`) made on every pass, inner before outer. `par::grown` takes the call found and walks outward to the largest of them, or of the calls (builtins too), that holds it, changes nothing and reads only what the call may (`steady`), with no comprehension and no hidden call inside. That expression is what the loop works out ahead and where it reads the value; the rest of the machinery is unchanged, so a value is still checked against its element where the loop walks a list, and an error in either call stops the loop at the same pass as on one core.

## Measurements

4-core cloud machine, clang 18, five runs each, ms (other checks running beside): `bench/parallel/two_calls.py` `ahsare run` 29 to 37 against 21 to 22 (first run 38); built 32 to 39 against 21 to 22; Python 375 to 399.

## Checks

- `v169_tests.rs`: two calls in one expression, builtins around a call, a condition, `max` of two calls, a call that prints (stays where it is), errors in order from either call; the interpreter prints what it prints with the analysis off, a built program the same on four threads forced and on one.
- 200 random programs (742 loops taken) of expressions such as `f(x) + f(x + 1)`, `bad(x) + bad(x + 1)`, `f(x) if x % 2 else f(x + 3)`, `f(x) + noisy(x)`, `f(x) + grow(x)`, `f(x) and bad(x)`, `f(f(x) % 20)`, over numbers, objects and rows of objects, with bodies that change the list or the objects: interpreter on one thread, forced on four and with defaults the same; one thread the same as the previous build.
