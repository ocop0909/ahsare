# Ahsare 0.4: built programs spread calls that take records

> **Türkçe özet:** Derlenen programlar artık alanları sayı ve metin olan nesneleri (Python sınıfları, Ahsare kayıtları) alan çağrıları da bütün çekirdeklere dağıtıyor.
> - **Yapılan.** İş parçacıkları şimdiye kadar yalnızca sayı, mantık değeri ve metin okuyabiliyordu; `[it.score(2) for it in items]` ya da `obj.score(x)` gibi bir nesne alan her çağrı tek çekirdekte kalıyordu. Artık alanları bu tür değerler (ya da yine böyle nesneler) olan nesneler de iş parçacıklarına veriliyor; yalnızca önceden hesaplama ile kullanım arasında hiçbir şeyin bir nesneyi yerinde değiştiremediği yerlerde: liste kavrayışlarında ve gövdesi hiçbir değeri yerinde değiştirmeyen döngülerde.
> - **Ölçülen.** 4 çekirdekli makinede yeni ölçüm programı (`bench/parallel/objects.py`): derlenmiş program yaklaşık 87–137 ms'den 41–47 ms'ye (Python yaklaşık 720 ms).
> - **Sınır.** Gövdesi bir şeyi yerinde değiştiren döngüler (`out.append(score(p))`) ve listeli ya da sözlüklü nesneler hâlâ tek çekirdekte; yorumlayıcıda değişiklik yok.

Not released yet: in `main` after 0.4.0-alpha.13.

## Why

A thread of a built program may read only numbers, booleans and texts (`ahs_par_ready`): anything else might be changed by the program while the threads read it. So a call that takes an object, `[it.score(2) for it in items]`, `sum(value(p) for p in people)`, or a call on an object the loop does not walk, `[ref.score(k) for k in ks]`, stayed on one core, though the interpreter spread the same comprehensions.

## How

A record whose fields are plain values, or records of them, three levels down, is read by threads without writing to it: a field is found by name and its value retained, and retaining is atomic while threads run. What could go wrong is the program changing a record between the work ahead and its use. Nothing runs between them in a comprehension, and nothing changes a record in place in a loop whose body changes no value in place. So those sites, and only those, check the values they hand threads with `ahs_par_ready_deep` (captured values and names the functions read) and `ahs_par_ready_items_deep` (the elements). `par::aot_rewrite` now tells the backend which loops change values in place (`AotRewrite::in_place`); those keep reading only plain values. In a loop over records a value worked out ahead is taken while the element is the same record (`ahs_par_same_deep`), which nothing can change in such a loop.

## Measurements

4-core cloud machine, clang 18, five runs each, ms: `bench/parallel/objects.py` built 78 to 137 (previous main) against 41 to 47; Python 715 to 731; `ahsare run` 171 to 194 (unchanged). A comprehension of method calls on one object: 81 to 31; a loop adding up a function of each object: 72 to 26.

## Checks

- `v157_tests.rs`: a comprehension, a sum, a loop that adds up, a call on a record the loop does not walk, loops whose bodies change the records in place (only plain values go to threads), a record that holds a list, an error in order: built on four threads forced and on one prints what the interpreter prints.
- 200 random programs of classes with number, text and record fields, pure and changing methods, comprehensions, sums and loops over lists of objects, bodies that change the objects or put another object in the list: built the same as the interpreter, and built on one thread, forced on four and the previous main the same.
- ThreadSanitizer with every site forced: the only report is the known one of every captured value, the plain read of a count before its atomic change (the program holds the record throughout).
