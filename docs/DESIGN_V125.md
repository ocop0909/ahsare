# Ahsare 0.4: built loops that append their results

> **Türkçe özet:** Derlenen programlarda `for t in metinler: sonuc.append(puan(t))` biçimindeki döngüler de artık bütün çekirdeklerde.
> - **Yapılan.** Gövde bir listeyi yerinde değiştirdiğinde (en sık: sonucu bir listeye eklemek) döngü ancak döngü satırında yapılan bir listeyi dolaşıyorsa alınıyordu. Artık bir isimde duran listeyi dolaşan döngü de alınıyor. Önceden hesaplanan değer, döngünün o turda okuduğu öğe hesaplandığı öğeyle aynıysa kullanılıyor; gövde listenin bir yerine başka bir değer koyduysa çağrı o turda yeniden yapılıyor.
> - **Ölçülen.** 4 çekirdekli makinede 3000 metni puanlayıp sonuçları listeye ekleyen yeni ölçüm programı (`bench/parallel/append_loop.py`) 55 ms'den 31 ms'ye. Tek çekirdekte fark yüzde 2 komut.
> - **Sınır.** Çağrının okuduğu fonksiyon, gövdenin değiştirdiği bir listeyi okuyorsa (örneğin `len(gorulen)`) döngü alınmıyor. Yalnız derlenen programlarda; yorumlayıcı eski kuralla çalışıyor.

Not released yet: in `main` after 0.4.0-alpha.13.

## Why

The commonest loop a model writes over data is a map written out:

```python
scores = []
for t in texts:
    scores.append(score(t))
```

Round one hundred and twenty (`docs/DESIGN_V120.md`) took built loops over a list, but `loop_fit` refused this one: the body changes a list in place (`scores.append`), and when a body changes values in place a loop was taken only over a list made on its own line (`fresh_list`), so that no change in the body could reach the elements the calls read.

## How

Two things could make a value worked out ahead wrong when the body changes lists in place: an element changed in place, or another value put into a slot of the list the loop walks (`xs[k] = 7`, `xs.insert(..)`, `xs.pop(..)`).

- Elements: a built list loop works ahead only when every element is a number, a Bool or a text (`ahs_par_ready_items`, round one hundred and twenty), and those cannot be changed in place.
- Slots: when `ahs_par_window` works out a part, `ahs_par_snap` keeps the elements it was worked out from (retained, so a text cannot be freed and its address reused). On each pass the value worked out ahead is taken only when the loop's element (the call's first argument) is the same one (`ahs_par_same`: the same number or Bool, or the same text object); otherwise the loop makes the call itself.

So `loop_fit` takes a `checked` flag: built programs pass `true` and may walk any list; the call must still read nothing but the element and plain names (a function that reads the list the body appends to is refused). The interpreter passes `false` and keeps its rule.

## Measurements

4-core cloud machine, clang 18, fastest of 21 interleaved runs, ms.

| program | previous main | this build, 1 thread | this build, 4 threads |
|---|---:|---:|---:|
| `bench/parallel/append_loop.py` (3000 texts scored, results appended) | 55 | 52 | 31 |

One core: 777M instructions against 764M (1.7%).

## Checks

- `v121_tests.rs`: append loops taken with the element check; slots changed, popped and inserted, a list that grows while it is walked, an error in the middle: the same output on four threads forced and on one; a call that reads the list the body changes is not taken.
- 150 random programs (`gen3`: loops over lists held in names with bodies that append, pop, set slots and grow the list): interpreter against built program, no new difference.
- The same programs built: one thread, four threads forced on every site and the previous main print the same.
