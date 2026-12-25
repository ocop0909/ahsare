# Ahsare 0.4: Ahsare's own `for k, v in m` loops on every core in the interpreter

> **Türkçe özet:** Ahsare'nin kendi `for anahtar, deger in sozluk:` döngüsü, çağrı değer üzerindeyse, yorumlayıcıda da artık bütün çekirdeklerde.
> - **Yapılan.** Yüz yirmi sekizinci turdan beri bu döngü yalnız derlenen programlarda dağıtılıyordu; yorumlayıcı onu tek çekirdekte bırakıyordu. Artık yorumlayıcı da sözlüğün değerlerini sırayla bir parçaya alıp çağrıyı önceden hesaplıyor; bir değer ancak döngünün o turdaki değeri hesaplandığı değerle aynıysa alınıyor.
> - **Ölçülen.** 4 çekirdekli makinede 3000 belgeyi sözlük döngüsüyle puanlayan yeni ölçüm programı (`bench/parallel/map_loop.ahs`): 398 ms'den 129 ms'ye.
> - **Sınır.** Yalnız sayı, metin ve mantık değerleri önceden hesaplanıyor; değeri liste olan sözlükler ve anahtarı okuyan çağrılar tek çekirdekte kalıyor.

Not released yet: in `main` after 0.4.0-alpha.13.

## Why

Round one hundred and twenty-nine took the interpreter's `for k, v in d.items()` (a list of pairs) and left Ahsare's own `for k, v in m` to built programs: the front end writes it as `for item in m: k = item; v = m[item]`, and `__par_pre` worked only over lists.

## How

`rewrite_loops` gives such a loop (`ValuesFrom::Map`) mode 4. `__par_pre` then takes the map itself as the loop's elements: its length is the map's, and a part is the values at those places in the map's order. The rest is round one hundred and twenty-nine's: only plain values are worked out ahead, the part comes back as `[values, elements]`, and `__par_ok` takes a value only while the loop's `v` on that pass is the value it was worked out from. The call reads only `v` (a call that reads the key is refused by `loop_fit`), so a value that matches is right whatever key it sits under: a body that sets or removes keys, or a map walked in another order than its values, gets the call made again where a value differs, never a wrong one.

Ahsare's `for k, v in m` is written as two loops, one for a map and one for a list of pairs, so both are rewritten and one of them runs.

## Measurements

4-core cloud machine, five runs each, ms: `bench/parallel/map_loop.ahs` previous main 339 to 418, this build 124 to 146.

## Checks

- `v143_tests.rs`: a map of numbers, values the body sets ahead of the loop, list values and a call on the key (left alone): the interpreter prints what it prints with the analysis off.
- 200 random Ahsare programs (`gen9`: maps of numbers, texts, mixed and lists under number or text keys, calls on `v` with and without an `if`, bodies that set the current key, push and count, errors under `try`): one thread, four forced and defaults the same; the same as the previous build on one thread.
