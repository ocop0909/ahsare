# Ahsare 0.4: loops that collect into a list made for them

> **Türkçe özet:** Sonuçlarını kendisi için yapılmış bir listeye ya da sözlüğe ekleyen döngüler (`out = []` ve ardından `for p in kisiler: out.append(puan(p))`) artık öğeleri nesne ya da liste olsa da bütün çekirdeklerde çalışıyor, yorumlayıcıda da derlenen programlarda da.
> - **Yapılan.** `out.append(...)` değerleri yerinde değiştirdiği için böyle bir döngüde iş parçacıklarına yalnızca sayı ve metin veriliyordu; nesne ya da liste öğeleriyle döngü tek çekirdekte kalıyordu. Artık döngüden hemen önce yapılan ve başka hiçbir şeyin tutmadığı bir listeye ya da sözlüğe doğrudan yapılan ekleme ve yazma, çağrıların okuyabileceği hiçbir değeri değiştirmiyor sayılıyor. Derlenen programlarda iş parçacıkları artık sayı ve metin listelerini de okuyabiliyor.
> - **Ölçülen.** 4 çekirdekli makinede yeni ölçüm programı (`bench/parallel/own_rows.py`): `ahsare run` yaklaşık 166 ms'den 62 ms'ye, derlenmiş halinde 58–100 ms'den 20–28 ms'ye (Python yaklaşık 500 ms).
> - **Sınır.** Döngü o listenin içindekileri değiştirirse (`out[-1].yas += 1`), listeyi başka bir adla da tutuyorsa ya da çağrı o listeyi okuyorsa eskisi gibi denetimli kalıyor.

Not released yet: in `main` after 0.4.0-alpha.13.

## Why

`out = []; for row in rows: out.append(score(row))` is the most common loop there is. `out.append` changes a value in place, and a loop that changes values in place hands threads only plain values: a record or a list could be changed between the work ahead and its use. So with rows that are lists, or people that are objects, the loop stayed on one core in both engines.

## How

`par::own_lists`: before a loop, the lists and maps the block made just for it: the last statement before the loop that names `out` sets it to a list or map made there (`[]`, `[0]`, `{}`, a comprehension), so nothing else holds it. `par::with_own`: a loop whose only changes in place are made straight to one of those (a list method on `out` itself, `out[k] = v`, `d[key] = v`), which the loop does not walk and its calls do not read, changes no value the calls could read; it is worked out as a loop that changes nothing in place (`Effects::changes_in_place_but`). A change through it (`out[-1].age += 1`, `out[-1].append(1)`), any other change in place, or a call that changes its arguments keeps the loop as it was.

Built programs: such a loop's threads may read records (docs/DESIGN_V157.md) and now lists of plain values and records too (`ahs_par_ready_deep`), reading a list writes nothing; a list element is the same while it is the same list.

## Measurements

4-core cloud machine, clang 18, five runs each, ms: `bench/parallel/own_rows.py` `ahsare run` 165 to 207 (previous main) against 60 to 99; built 57 to 100 against 20 to 28; Python 460 to 574. `out.append(score(p))` over 2,000 objects and then over 2,000 rows: run 434 to 162, built 124 to 56.

## Checks

- `v158_tests.rs`: records and lists as elements, a map filled in, a list made with a value in it and written to, changes through the filled list, to the walked rows, and through another name for the list, an error in order; the interpreter prints what it prints with the analysis off; built on four threads forced and on one prints the same.
- 200 random programs (records and rows walked, lists and maps made for the loop with and without other names, bodies that change elements through the list, the rows or the records): interpreter on one thread, forced on four and with defaults the same; one thread the same as the previous main; built the same as the interpreter.
- ThreadSanitizer with every site forced on rows and records: no report.
