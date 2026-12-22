# Ahsare 0.4, twenty-eighth round: two names for one object, in a `.py` file

> **Türkçe özet:** Python'da `kova = gruplar.get(k)` ya da `satir = tablo[i]` aynı listeyi adlandırır; `kova.append(s)` gruplar sözlüğünü de değiştirir. Ahsare'de değer değiştirilince kopyalandığı için değişiklik yalnızca `kova`'da kalıyor, program hiçbir şey söylemeden başka sonuç veriyordu.
> - **Yapılan.** Python kurallarıyla okunan bir programda (`.py` dosyası) bir kabın öğesini adlandıran isim (`h = d[k]`, `h = d.get(k)`, `t = nesne.liste`, `d[k] = b`, `h = d[k] = []`) ya da başka bir isim (`b = a`) üzerinden yapılan değişiklik artık asıl nesneye de geçiyor; `for satir in tablo:` içinde satırı değiştirmek tabloyu değiştiriyor. Zincirler de izleniyor: `hesap = hesaplar[ad]`, `ayni = hesap`, `ayni.gecmis.append(x)` üçünü birden değiştirir.
> - **Nasıl.** Dile yeni bir değer türü gelmedi, motorlar değişmedi. Program çalışmadan önce bir geçiş, böyle bir ismi yerinde değiştiren her satırdan sonra öğeyi geldiği yere geri koyan bir satır ekler. Yalnızca ekleyen bir satırdan önce (`append`, `heappush`) kap öğeyi bırakır; böylece liste her seferinde kopyalanmadan yerinde büyür.
> - **Kural.** Yalnızca `.py` dosyalarında; `.ahs` dosyaları değer anlamını korur. İsim, kap ya da anahtar yeni bir değer alınca, ya da kap başka bir yoldan değişince izleme biter; böylece geri koyma hiçbir zaman eski bir öğeyi geri getirmez.
> - **Ölçülen.** 181 alışkanlık programında Python'la aynı çıktı 166'dan 170'e çıktı; modellerin yazdığı 30 tam programdan değişmeden çalışan 15'ten 17'ye çıktı (iki depo programı artık 18 durumun hepsini geçiyor).
> - **Sınır.** Bir fonksiyonun parametresine verilen başka isim (`ys = xs; ys.append(0)`) çağırana geçmiyor; bir fonksiyonun döndürdüğü öğe ve kabın başka bir anahtarla değişmesi izlenmiyor.

First released in 0.4.0-alpha.10. Replaced by docs/DESIGN_V69.md in the same release: names share the object itself.

## Why

After the twenty-sixth round, three of the 15 whole programs that did not pass gave other output for one reason: they take an element out of a container under a name and change it there.

```python
it = items[sku]
it[2] -= q            # Python: items[sku] changes too
bucket = heaps.get(item)
if bucket is None:
    bucket = heaps[item] = []
heapq.heappush(bucket, (q, seq))
```

In Ahsare every value behaves as a value: `it` is a copy the moment it is changed, so `items[sku]` keeps the old stock and the program prints wrong totals without a word. The reference said so (`a = shelf.items[0]` is a copy), and the twenty-fourth round already put back the element of a `for` loop in programs with classes. A model that writes Python does not read that line.

Making lists, maps and records shared objects in the runtime would touch every engine (the interpreter, its machine code, the C runtime of `ahsare build`, the browser build) and the meaning of every `.ahs` program. The places where Python code relies on sharing are few and can be seen in the program text, so this round puts the sharing there instead.

## What changes in a `.py` file

| Written | Read as |
| --- | --- |
| `h = d[k]`, `h = xs[i]`, `t = obj.items` | `h` names that element: after a line that changes `h` in place, `d[k] = h` |
| `h = d.get(k)` / `h = d.get(k, [])` | the same, put back only when `k` is in `d` (Python keeps a default to itself) |
| `h = d[k] = []`, `d[k] = h` | `h` names the element stored |
| `b = a` | each name follows the other (not for a parameter, see below) |
| `acc = accounts[n]; same = acc; same.log.append(x)` | `acc` and `accounts[n]` change too: a write-back that changes a container which is itself such a name is followed by that one's |
| `for row in grid:` with a body that changes `row` | the loop goes over the places and puts each element back (as the twenty-fourth round did for classes) |
| `h.append(x)`, `h.push(x)`, `heappush(h, x)`, `insort(h, x)` on such a name | before the line the container lets go of the element (`d[k] = ()`), so `h` is its only holder and grows in place; the line after puts it back |

A line changes a name in place when it sets an element or field of it (`h[0] = 1`, `h.n += 1`), calls a method that changes it (`append`, `pop`, `sort`, `update`, `add`, ...), or hands it to one of the program's functions or a helper (a function changes what it is given since docs/DESIGN_V5.md). `n += 1` is not such a line: `n = counts[k]; n += 1` leaves `counts` alone, as in Python.

A name stops naming its element when it is given another value, when a name its container or key reads is given another value, or when the container is changed some other way (`d[k] = []`, `d.clear()`): from then on Python's object and the container's element can differ, so nothing is put back. After an `if`, a name keeps its element only if both ways leave it so; a loop body starts without the names it may break.

## How

`habit_alias.rs`, a pass over the program after the calls are read, run only for a program read by Python's rules. It walks each block with the names that hold an element at that point, inserts the write-backs (and the releases before a line that only adds), and drops a name as above. Keys are kept when they read names and constants only (`k`, `word[0]`, `i + 1`, `p.name`), so the key names the same element when the element goes back. Every engine runs the result, since it is ordinary assignments.

Cost: a write-back is one store into the container. The release keeps growth in place: 300,000 `h.append(i)` on `h = d["a"]` take 14 ms (16 ms before this round, where the change was lost; Python 79 ms). The five timed Python habit programs moved within noise.

## What does not change

- An `.ahs` file, and every program not read by Python's rules: the comparers below show no difference.
- A parameter given another name inside a function (`def grow(xs): ys = xs; ys.append(0)`) still changes only `ys`: giving a parameter a new value makes it the function's own (docs/DESIGN_V5.md), and putting `ys` back into `xs` would do that.
- Not followed: an element a function returns (`b = bucket_of(k)`, then `b.append(x)`), a change of the container under another key between taking the element and changing it (the name is no longer followed then).
- Maps are still walked in the order of their keys (Python: the order of insertion); the one model program that still differs on this round's subject (`wish-5`, 11 of 12) prints its waiting orders in that order.

## Measured

- Habit programs (`bench/habits`): three new ones (`alias_element`, `alias_object`, `loop_changes_rows`), 181 in all. `main` before this round: 166 the same as Python, 5 printing something else (the three new ones and `alias_list` among them), 10 stopping. Now: 170, 1 (`{:.1f}` at a half), 10.
- 30 whole Python programs sessions wrote, unchanged, against their hidden cases: 15 → 17 (`rep-r-depot` and `rep-w-depot` pass all 18; `wish-5` goes from 5 to 11 of 12, the last case waits on map order).
- Old build (`main` fc582f0) against new: 98 programs of the repository, 3708 programs for the new paths of earlier rounds, 2000 random programs and 14,928 programs at the limits, 0 different.
- Language tests 426 passed, the browser build's 153 checks, `scripts/native_equivalence.py` 0 mismatched.
