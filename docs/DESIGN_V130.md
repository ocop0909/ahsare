# Ahsare 0.4: `for k, v in pairs: f(k, v)` loops on every core

> **Türkçe özet:** Çağrısı hem anahtarı hem değeri okuyan `for k, v in sozluk.items(): sonuc.append(f(k, v))` döngüleri artık bütün çekirdeklerde, yorumlayıcıda da derlenen programlarda da.
> - **Yapılan.** Yüz yirmi sekizinci ve yüz yirmi dokuzuncu turlardan beri çağrı yalnız değeri okuyorsa döngü dağıtılıyordu; anahtarı da okuyorsa tek çekirdekte kalıyordu. Artık çift bütün olarak döngünün öğesi sayılıyor: çağrı çiftin iki parçasından önceden hesaplanıyor, her çiftin bir kopyası saklanıyor, bir değer ancak döngünün o turdaki çifti hâlâ aynı iki değeri taşıyorsa alınıyor. Gövde ilerideki bir çifti değiştirirse o turda çağrı yeniden yapılıyor.
> - **Ölçülen.** 4 çekirdekli makinede 3000 belgeyi adı ve metniyle puanlayan yeni ölçüm programı (`bench/parallel/kv_loop.py`): yorumlayıcıda 487 ms'den 189 ms'ye (Python 235 ms), derlenmiş halinde 68 ms'den 38 ms'ye.
> - **Sınır.** Yalnız iki parçası da sayı, metin ya da mantık değeri olan çiftler önceden hesaplanıyor; parçası liste olan çiftler tek çekirdekte kalıyor.

Not released yet: in `main` after 0.4.0-alpha.13.

## Why

Rounds one hundred and twenty-eight and one hundred and twenty-nine spread `for k, v in d.items(): out.append(f(v))`: the call reads only the value, so the list of values is worked over. A call that reads both, `score(name, text)`, was refused, because `k` and `v` are set on every pass and the analysis counted the key as a name that changes.

## How

The front end writes `for k, v in pairs:` over a list as

```text
for __for_item in pairs:
    k = __unpack(__for_item, 2)[0]
    v = __unpack(__for_item, 2)[1]
    ...
```

When the value-only form of round one hundred and twenty-eight finds nothing, `loop_fit` tries the pair whole: the loop variable is the element, the body after those two lines is the rest, and `k` and `v` are *derived* names (`LoopFit::derived`), which the call may read. The loop is marked `ValuesFrom::Pair`. The element functions get `k` and `v` replaced by their `__unpack` reads (`with_derived`), so a worker computes `score(__unpack(p, 2)[0], __unpack(p, 2)[1])` from the pair alone. A call that holds a comprehension is not taken.

Interpreter: `__par_pre` mode 3 takes a part only when every element in it is a pair of plain values (numbers, Bools, texts, `()`), copies each pair into a new list and works out ahead over the copies; `__par_ok` compares a pair part by part. The rest is round one hundred and twenty-nine's: the value is taken only while the loop's pair is the same as its copy.

Built programs: the loop's own list is worked over (no list of values beside it). `ahs_par_ready_pairs` refuses the whole loop when any element is not a pair of values a thread may read; `ahs_par_snap_pairs` copies the pairs a part was worked out from and `ahs_par_same_pair` compares a pair with its copy (texts by content, since the copy shares the text but a body may swap it for an equal one).

## Measurements

4-core cloud machine, clang 18, ms, five runs each: `bench/parallel/kv_loop.py` interpreter previous main 487 to 581, this build 189 to 228 (Python 235 to 263); built previous main 68 to 77, this build 38 to 43.

## Checks

- `v130_tests.rs`: a map's pairs appended and summed under an `if` on the key; a list of pairs whose later pairs the body changes part by part and whole; pairs that hold a list; an error in the middle: the interpreter prints what it prints with the analysis switched off, and a built program prints the same on four threads forced and on one.
- 200 random programs (`gen6`: maps of numbers, texts and mixed values walked by `items()` or as a list of pairs held in a name; calls on the key and the value with and without an `if`; bodies that set values, pop keys, change or pop pairs and stop with errors): interpreter on one thread, forced on four and with defaults the same; interpreter against built program the same; built on one thread, four threads forced and the previous main the same.
