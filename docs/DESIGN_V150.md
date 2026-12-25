# Ahsare 0.4: `for i, x in enumerate(xs)` loops on every core

> **Türkçe özet:** `for i, x in enumerate(liste):` döngüleri, çağrı `x` üzerindeyse, artık bütün çekirdeklerde; Python programlarında da Ahsare'nin kendisinde de, yorumlayıcıda da derlenen programlarda da.
> - **Yapılan.** `enumerate` döngüsü bir sayaç ve bir yerden okuma olarak yazıldığı için şimdiye kadar hiç dağıtılmıyordu. Artık `x` döngünün öğesi sayılıyor: çağrı listenin değerlerinden önceden hesaplanıyor, bir değer ancak döngünün o turdaki `x`'i hesaplandığı değerle aynıysa alınıyor. Çağrı `i`'yi de okuyorsa döngü alınmıyor.
> - **Ölçülen.** 4 çekirdekli makinede yeni ölçüm programı (`bench/parallel/enumerate_loop.py`): `ahsare run` yaklaşık 88 ms'den 50 ms'ye, derlenmiş halinde yaklaşık 100 ms'den 48 ms'ye (Python 800 ms'nin üstünde).
> - **Sınır.** `zip` ve `while` döngüleri hâlâ tek çekirdekte.

Not released yet: in `main` after 0.4.0-alpha.13.

## Why

`enumerate` is one of the most common loop shapes in programs models write, and none of its forms was spread: Python's is lifted to a loop over the places of the sequence (`for S in [__py_seq(xs)]: for k in 0..len(S): i = k (+ start); x = S[k]`), Ahsare's to a loop over the list with a hidden counter (`i = C; C += 1; x = item`). In both the call reads `x`, which the body sets on every pass.

## How

`loop_fit` knows both forms.

- Python's: a loop over `0..len(S)` where `S` is the lifted sequence, whose body starts with `i = k` (or `k + start`) and `x = S[k]`, declared or set (a script that already has an `i` sets it). The element is `x`; `k` and `i` change on every pass, so a call that reads them is refused. `LoopFit::over` names `S`. The interpreter passes `S` to `__par_pre` in the checked mode of round one hundred and twenty-nine (`[values, elements]`, `__par_ok`), and the pass number is the place. Built programs keep the loop over the range and work out ahead over `S` as a list loop does (`ParElems::List`, `ahs_par_ready_items`, the snapshot and `ahs_par_same`), through `AotRewrite::over`.
- Ahsare's: a loop over the list whose body starts with `i = C; C += 1; x = item`, where `C` is the front end's `__enum_count_N`. The element is `x`, the list the loop's own, and `i` and `C` change on every pass.

## Measurements

4-core cloud machine, clang 18, five runs each, ms (another job running beside them): `bench/parallel/enumerate_loop.py` `ahsare run` previous main 86 to 153, this build 44 to 51; built 94 to 116 against 45 to 53; Python 792 to 1319. An Ahsare probe of the same shape: interpreter 197 to 99, built 220 to 85.

## Checks

- `v150_tests.rs`: Python loops over a named list, with a start, under an `if`, over texts, with places the body changes ahead, a call that reads `i` (not taken) and an error in the middle, and Ahsare's own `enumerate`: the interpreter prints what it prints with the analysis off; a built program prints the same on four threads forced and on one.
- 250 random programs (`gen10`: the loops of `gen8` written with `enumerate`, with and without a start, some calls reading `i`): interpreter on one thread, forced on four and with defaults the same; interpreter against built program the same where both run; built on one thread, four threads forced and the previous main the same.
