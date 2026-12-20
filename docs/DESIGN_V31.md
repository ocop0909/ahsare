# Ahsare 0.4, thirty-first round: a `.py` file walks its maps in insertion order

> **Türkçe özet:** Python'da bir sözlük anahtarların eklendiği sırayla gezilir; `print(d)`, `for k in d`, `d.items()` ve `json.dumps(d)` bu sırayı izler. Ahsare ise sözlüğü anahtar sırasıyla geziyordu, bu yüzden Python gibi yazılmış bir program aynı değerleri başka sırayla yazıyordu; modellerin yazdığı envanter programı bekleyen siparişleri bu yüzden yanlış sırayla listeliyordu.
> - **Yapılan.** Python kurallarıyla okunan bir programda (`.py` dosyası) sözlükler artık eklenme sırasıyla geziliyor: yeni anahtar sona gider, değeri değişen anahtar yerinde kalır, silinip yeniden eklenen sona gider. Sözlük yazımı (`{"b": 1, "a": 2}`) ve `json.loads` metindeki sırayı korur. `.ahs` dosyaları eskisi gibi anahtar sırasıyla gezer.
> - **Nasıl.** Sözlük zaten anahtarları eklendiği sırayla bir dizide tutuyordu; her girişin yanına geliş numarası eklendi. Silme Python'daki gibi tek adımda kalıyor (20.000 anahtardan 10.000'ini silmek 16 ms, Python 20 ms); gezme sırası gerektiğinde bir kez hesaplanıyor.
> - **Yol üstünde.** Liste sıralaması, `[anahtar, sayı]` gibi listeleri artık öğelerini kopyalamadan karşılaştırıyor: 200.000 çiftin sıralanması 357 ms'den 217 ms'ye indi (Python 245 ms).
> - **Ölçülen.** Modellerin yazdığı 30 tam programdan değişmeden çalışan 19'dan 20'ye çıktı (envanter programı 12 durumun hepsini geçiyor); 186 alışkanlık programında Python'la aynı çıktı 179.
> - **Sınır.** Python kuralıyla okunan bir programda anahtar sırasıyla gelen bir sözlüğü sıralamak artık gerçekten sıralama işi; `mapbuild` gibi 200.000 anahtarı `sorted(m.items())` ile gezen bir program bu yüzden 369 ms'den 568 ms'ye çıktı (Python 438 ms).

Not released yet: in `main` after 0.4.0-alpha.9.

## Why

Python's `dict` has kept the order its keys came in since 3.7, and programs lean on it without saying so: they print a map, list its keys, or take the first item and expect the one added first. Ahsare walks a map in key order. That was written in the reference, and in a `.ahs` file it stays: a fixed, sorted order is easy to read and to test. In a `.py` file it was the last silent difference the habit programs and model programs still hit after the thirtieth round: `wish-5-inventory` printed its waiting orders as `o10 o11 o8 o9` where Python prints `o8 o9 o10 o11`.

## What changes in a `.py` file

| Written | Python's order, in every engine that runs it |
| --- | --- |
| `d = {"b": 1, "a": 2}`, `{k: v for ..}`, `json.loads(text)` | the order written or read |
| `d[k] = v` for a new `k` | at the end |
| `d[k] = v` for a `k` that is there, `d[k] += 1` | where it was |
| `del d[k]`, `d.pop(k)`, then `d[k] = v` again | at the end |
| `print(d)`, `str(d)`, `for k in d`, `d.keys()`, `d.values()`, `d.items()`, `list(d)`, `json.dumps(d)`, `max(d, key=..)` | that order |

Two maps with the same entries are equal whatever their order, as in Python.

## How

A map (`dict.rs`) already kept its entries in an array in the order they were added, with a hash index over it, and made the key order only when the map was walked. Now each entry also carries the number of its arrival. A program read by Python's rules starts with an internal call (`__py_order`, put in front by `habit_py.rs`) that sets the walking order of the maps of the thread running it; a new run sets it back. Walking in insertion order reads the array directly while nothing has been taken out; after a removal (which moves the last entry into the hole, as before, so it stays one step) the order by arrival is made once, on the next walk, and kept until the next change. Changing values in place (`values_mut`) puts the entries back in arrival order first.

`__py_order` runs in the interpreter only, like the other built-ins that write values the Python way; such a program was already answered by the interpreter and its machine code, not by `ahsare build`, so a built program never walks a map in another order than `ahsare run`.

The sort of a list of lists now compares two lists of values item by item in place, where it used to copy each item before comparing it.

## What does not change

- An `.ahs` file and every program not read by Python's rules: the comparers below show no difference.
- Maps built inside one run share the order rule of that run, so a map handed from Python-style code to an `.ahs` module imported by it walks in insertion order too.
- Tuples still print as lists.

## Measured

- Habit programs (`bench/habits`): two new ones (`dict_insertion_order`, `json_keeps_order`), 186 in all. `main` before this round (298a776): 177 the same as Python, 3 printing something else (the two new ones and `{:.1f}` at a half), 6 stopping. Now: 179, 1, 6.
- 30 whole Python programs sessions wrote, unchanged, against their hidden cases: 19 → 20 (`wish-5-inventory` passes all 12).
- Old build (`main` 298a776) against new: 104 programs of the repository, 3708 programs for the new paths of earlier rounds and 14,928 programs at the limits, 0 different; 2000 random programs, 0 different apart from the one that runs out of memory in both.
- Removing 10,000 of 20,000 keys in a `.py` file: 16 ms (Python 20 ms). Sorting 200,000 `[text, number]` lists: 357 → 217 ms (Python 245 ms).
- Language tests 450 passed (with a randomized check of insertion order against a model of Python's dict), the browser build's 153 checks, `scripts/native_equivalence.py` 0 mismatched.
