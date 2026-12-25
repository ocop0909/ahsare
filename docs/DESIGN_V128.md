# Ahsare 0.4: built `for k, v in m.items()` loops on every core

> **Türkçe özet:** Derlenen programlarda `for k, v in sozluk.items(): ... f(v)` döngüleri de artık bütün çekirdeklerde.
> - **Yapılan.** `for k in sozluk:` ve `for v in sozluk.values():` döngüleri yüz yirminci turdan beri bütün çekirdeklerde çalışıyordu; `items` döngüsü ve çiftlerden oluşan bir liste üzerindeki `for a, b in satirlar:` döngüsü tek çekirdekte kalıyordu, çünkü `v` her turda çiftten ya da sözlükten okunuyor. Artık döngü başında her çiftin değeri (ya da sözlüğün değerleri) aynı sırada bir listeye alınıyor, `v` üzerindeki çağrı bu listeden önceden hesaplanıyor. Gövde bir çifti ya da sözlükte bir değeri değiştirirse o turda çağrı yeniden yapılıyor.
> - **Ölçülen.** 4 çekirdekli makinede 3000 belgeyi `items` döngüsüyle puanlayan yeni ölçüm programı (`bench/parallel/items_loop.py`) 48 ms'den 29 ms'ye.
> - **Sınır.** Çağrı anahtarı da okuyorsa (`f(k, v)`) döngü alınmıyor. Değerler liste ya da sözlükse önceden hesaplanmıyor.

Not released yet: in `main` after 0.4.0-alpha.13.

## Why

After rounds one hundred and twenty and one hundred and twenty-five a built loop over a list, or over a map's keys or values, works its call out ahead on every core. `for k, v in totals.items(): report.append(fmt(v))` did not: the front end writes such a loop over a map as

```text
for __for_item in m:
    k = __for_item
    v = m[__for_item]
    ...
```

and the call reads `v`, which the body sets on every pass, so `loop_fit` found nothing steady.

## How

`loop_fit` first tries the loop as before. In a built program (`checked`), when that finds nothing and the body starts with `v = m[item]` where `m` is the name the loop walks, it tries again with `v` as the element, the rest of the body after that line, and the loop variable, its alias and `m` counted as names that change on every pass (so a call that reads the key is refused). The loop is marked in `AotRewrite::values`.

Python's `m.items()` is a list of pairs, not the map: the front end writes `for k, v in pairs:` over a list as `k = __unpack(item, 2)[0]; v = __unpack(item, 2)[1]`, and that form is taken too (`ValuesFrom::PairSecond`), for `items()` and for a program's own list of pairs alike.

For such a loop the backend lists the values beside the loop's own list, at the same moment and in the same order: `ahs_m_values` of the map, or `ahs_par_seconds` of the pairs (empty, so nothing is worked out ahead, when any element is not a pair), and works out ahead over that list: `ParElems::List(vals)`. The rest is round one hundred and twenty-five's machinery: only numbers, Bools and texts are worked out ahead, and a value worked out ahead is taken only while `v` (the call's first argument, read from the map on that pass) is the value it was worked out from. A body that writes `m[k + 1] = 5`, pops a key or sets `rows[i][1] = 7` gets the call made on that pass.

## Measurements

4-core cloud machine, clang 18, fastest of 15 interleaved runs, ms: `bench/parallel/items_loop.py` previous main 48, this build 29 on four threads. On one thread it runs 783M instructions against 780M (0.5%).

## Checks

- `v128_tests.rs`: number and text values, results appended and under an `if`, values set and keys popped ahead of the loop, list values, an error in the middle: the same output on four threads forced and on one; a call that reads the key is not taken as a value loop.
- 400 random programs (`gen4`, `gen5`: maps of numbers, texts, mixed and lists walked by `items()` or as a list of pairs held in a name; calls on `v` with and without an `if`; bodies that set values, pop keys, change or pop pairs and stop with errors): interpreter against built program, all the same.
- The same programs built: one thread, four threads forced on every site and the previous main print the same.
