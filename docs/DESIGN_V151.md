# Ahsare 0.4: `for a, b in zip(xs, ys)` loops on every core

> **Türkçe özet:** `for a, b in zip(liste1, liste2):` döngüleri, çağrı `a` ve `b` üzerindeyse, artık bütün çekirdeklerde; Python programlarında da Ahsare'nin kendisinde de, yorumlayıcıda da derlenen programlarda da.
> - **Yapılan.** `zip` döngüsü iki gizli liste ve bir yer sayacı olarak yazıldığı için şimdiye kadar hiç dağıtılmıyordu. Artık yer döngünün öğesi sayılıyor; `a` ve `b`, döngü için yapılan ve hiçbir şeyin değiştirmediği iki listeden okunarak çağrı önceden hesaplanıyor.
> - **Ölçülen.** 4 çekirdekli makinede yeni ölçüm programı (`bench/parallel/zip_loop.py`): `ahsare run` yaklaşık 93 ms'den 58 ms'ye, derlenmiş halinde yaklaşık 116 ms'den 50 ms'ye (Python yaklaşık 800 ms). Ahsare'nin kendi `zip`'i: yorumlayıcı 232 ms'den 101 ms'ye, derlenmiş 212 ms'den 81 ms'ye.
> - **Sınır.** İki listenin öğeleri sayı, metin ya da mantık değeri olmalı; `while` döngüleri hâlâ tek çekirdekte.

Not released yet: in `main` after 0.4.0-alpha.13.

## Why

The front end writes `for a, b in zip(xs, ys):` as

```text
__zip_left_N = [item for item in xs]
__zip_right_N = [item for item in ys]
for k in 0..min(len(__zip_left_N), len(__zip_right_N)):
    a = __zip_left_N[k]
    b = __zip_right_N[k]
    ...
```

and the call reads `a` and `b`, which the body sets on every pass.

## How

`loop_fit` knows this form: a loop over `0..min(..)` whose body starts with `a = L[k]` and `b = R[k]`, `L` and `R` the front end's `__zip_left_N` and `__zip_right_N`. The element is the place `k`; `a` and `b` are derived names (`LoopFit::derived`, as for whole pairs in round one hundred and thirty-three), replaced by `L[k]` and `R[k]` in the functions made for the call and its condition, and `L` and `R` join the captured values, first. The two lists are copies made for the loop alone, so nothing the body does changes them and a value worked out ahead is always the call the pass makes.

The captured values of a loop whose body changes values in place must be plain, since a thread could read a list the body is changing. `zip`'s lists are the exception: the interpreter's `__par_pre` takes `plain` as a number of leading captured values that need not be plain, and a built program checks them with `ahs_par_ready_items` (every element a value a thread may read) where other captured values need `ahs_par_ready`. `aot_loops` refuses hidden captured names but `__zip_` ones.

## Measurements

4-core cloud machine, clang 18, five runs each, ms (another job running beside them): `bench/parallel/zip_loop.py` `ahsare run` previous main 83 to 105, this build 53 to 64; built 105 to 124 against 48 to 51; Python 717 to 838.

## Checks

- `v151_tests.rs`: calls on both names and on one, texts, lists of different lengths, under an `if`, a body that changes and grows the lists it zips, an error in the middle: the interpreter prints what it prints with the analysis off; a built program prints the same on four threads forced and on one.
- 250 random programs (`gen11`: the loops of `gen8` written with `zip` against a range, a short range, a list the program changes and a list of numbers, some calls reading the second name): interpreter on one thread, forced on four and with defaults the same; interpreter against built program the same where both run; built on one thread, four threads forced and the previous main the same.
