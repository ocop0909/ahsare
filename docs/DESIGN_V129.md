# Ahsare 0.4: the interpreter's loops that append their results, on every core

> **Türkçe özet:** Yorumlayıcı da artık `for t in metinler: sonuc.append(puan(t))` ve `for k, v in sozluk.items(): ... f(v)` döngülerini bütün çekirdeklere dağıtıyor.
> - **Yapılan.** Yüz yirmi beşinci ve yüz yirmi sekizinci turlarda derlenen programlara gelen kural yorumlayıcıya da taşındı: önceden hesaplanan her değer, hesaplandığı öğeyle birlikte tutuluyor ve döngünün o turdaki öğesi aynıysa kullanılıyor. Yol üstünde ana kodda da olan iki takılma giderildi: uzun bir döngünün içindeki küçük döngü her turda büyük bir çalışma alanı ayırıyordu; önceden hesaplama reddedildiğinde döngü her turda yeniden soruyordu. Çok ucuz çağrılar (çağrı başına 2 mikrosaniyeden kısa), birkaç turluk döngüler ve her turda büyüyen listeler artık önceden hesaplamayı denemiyor.
> - **Ölçülen.** 4 çekirdekte: sonuçları listeye ekleyen ölçüm programı 604 ms'den 175 ms'ye (Python 405 ms), `items` döngüsü 475 ms'den 197 ms'ye; bütün ölçüm programlarının toplamı 12,4 s'den 11,6 s'ye. Uzun döngü içinde küçük döngü olan bir rastgele program ana kodda 40 saniyeden uzun sürüyordu, şimdi 0,24 saniye.
> - **Sınır.** Ahsare'nin kendi `for k, v in m` döngüsü (sözlüğü anahtarlarıyla dolaşan) yorumlayıcıda alınmıyor; derlenen programlarda alınıyor.

Not released yet: in `main` after 0.4.0-alpha.13.

## Why

A model's first run of a program is the interpreter's. Rounds one hundred and twenty-five and one hundred and twenty-eight (`docs/DESIGN_V125.md`, `docs/DESIGN_V128.md`) put `out.append(f(x))` loops over a list held in a name, and `for k, v in d.items()` loops, on every core in built programs only. In the interpreter `bench/parallel/append_loop.py` ran 606 ms on one core and on four, against Python's 405.

## How

`rewrite_loops` now calls `loop_fit` with `checked` set, as built programs do. A loop it takes gets a mode:

- 0: as before (a range, a list made on the loop line, or a body that changes nothing in place).
- 1: a list held in a name and a body that changes values in place.
- 2: the second of each pair the loop walks (`for k, v in pairs:` and `items()`).

In modes 1 and 2 `__par_pre` gets a seventh argument and gives `[values, elements]`: the values worked out ahead and the elements (or pairs' seconds) they came from, held apart in `__par_v_N` and `__par_e_N` after each refill. A pass takes `__par_v_N[i]` only when `i < len(__par_v_N)` and `__par_ok(__par_e_N, i, element)` holds (the same kind and value: `1` and `1.0`, or `True` and `1`, are not the same), else it makes the call itself. Elements and captured values must be plain, as before.

Three limits keep the asking cheap:

- A part that comes back empty sets `__par_on_N` false and the loop stops asking (before, a refused part was asked for again on every pass, and a long loop made a long list of elements on every pass only to hear no).
- `__par_pre` gives no part of fewer than 8 elements (`PRE_MIN_PART`), and `rewrite_loops` leaves alone a loop whose elements are written out fewer than 8 (`range(2)`, `[a, b, c]`).
- In modes 1 and 2, calls under 2 µs each (`CHECKED_MIN_NS`, judged on the calls made before threads start) give no part: the check on every pass would cost more than the threads save.

And `par_map` keeps the slots it runs items in on the calling thread between calls (`PAR_STACK`; every call leaves its slots empty): a small loop inside a long one asked for a fresh stack of 8192 values on every pass of the long one.

## Measurements

4-core cloud machine, interpreter (`AHSARE_NATIVE=0`), ms:

| program | previous main, 4 threads | this build, 1 thread | this build, 4 threads | Python |
|---|---:|---:|---:|---:|
| `bench/parallel/append_loop.py` | 604 | 606 | 175 | 405 |
| `bench/parallel/items_loop.py` | 475 | 438 | 164 to 197 | |
| a cheap call appended in a loop over 400,000 texts | | 145 | 117 | |
| random program `p1012` (a two-pass loop inside a loop of millions) | > 40,000 | 237 | 237 | |

All 327 bench programs on the interpreter, previous main against this build (fastest of 3): the same output, 12,408 ms against 11,634 ms in all; of the programs that looked slower, those checked run the same instruction count (none of them takes a loop this round adds).

## Checks

- `v129_tests.rs`: appends over a named list, slots changed ahead, `items()` and a list of pairs with pairs changed ahead, errors in order, loops of a few written passes not taken; four threads forced against the same program with its functions refused.
- 650 random programs (`gen3`, `gen5`, the earlier `gen3` set): one thread, four forced and four by the clock print the same; the only difference is a stack overflow that main has too, whose message names the thread.
