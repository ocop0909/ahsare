# Ahsare 0.4, twenty-ninth round: Python-style programs at speed

> **Türkçe özet:** Python alışkanlığıyla yazılmış üç tür döngü Ahsare'de Python'dan 1,5 ile 4,5 kat yavaştı: `class` nesnesinin yöntemini döngüde çağırmak, sözlükteki fonksiyonları `ops[ad](a, b)` diye çağırmak ve `.py` dosyasında `d[str(i % 100)]` ile sayı saymak.
> - **Yöntem çağrısı.** `acc.deposit(5)` nesneyi artık bütün olarak ödünç veriyor: nesne kopyalanmadan fonksiyona gidiyor, dönüşte yerine konuyor. Önceden her çağrıda nesnenin yolu tek tek çözülüyordu.
> - **Fonksiyon değeri.** `ops[ad](a, b)` artık ara dağıtıcı fonksiyondan geçmeden doğrudan doğru fonksiyonu çağırıyor; `return a + b` gibi tek satırlık gövdeler makine koduna girip çıkma bedeli ödemeden çalışıyor.
> - **`.py` kalanı.** `.py` dosyasında `i % 3` Python'un kuralıyla (sonuç bölenin işaretini alır) üç komut yerine tek komut; makine kodu da bu komutu alıyor.
> - **`str` ve `type`.** `.py` dosyasındaki `str(i)` ve her dosyadaki `type(x)` döngünün içinde, genel çağrı yolu olmadan yanıtlanıyor. İki metnin karşılaştırılması (`a < b`, `a == b`) yerinde yapılıyor.
> - **Ölçülen** (15 çalıştırmanın ortancası, ms, eski / yeni / Python 3.13): yöntem çağrısı 299 / 73 / 84; sözlükle sayma 73 / 43 / 76; fonksiyon değeri 443 / 128 / 98. Metin kesen `tokens` 150 → 120 ms. Diğer döngü programları değişmedi.
> - **Sınır.** Fonksiyon değerli döngü 3,5 kat hızlandı ama Python'dan hâlâ yaklaşık 1,3 kat yavaş: döngünün kendisi makine koduna girmiyor (metin listesi, metin anahtarlı sözlük ve değer çağrısı henüz makine kodunda yok).

Not released yet: in `main` after 0.4.0-alpha.9.

## Why

The release thread of 0.4.0-alpha.9 timed habits of Python programmers on a release-style build and found three loops far behind Python (programs in `bench/pyspeed`):

| Program | Ahsare | Python |
| :--- | ---: | ---: |
| `classloop.py`: `acc.deposit(i % 7)` on a `class` object, a million times | 336 ms | 96 ms |
| `funcval.py`: `ops[names[i % 3]](s, i % 5)` with lambdas in a map | 457 ms | 101 ms |
| `dictc.py`: `d[str(i % 100)] = d.get(k, 0) + 1` in a `.py` file | 151 ms | 81 ms |

The same counting loop written as `.ahs` took 56 ms, so the third one was the Python spelling, not the map.

## What changed

### A method call lends the object itself (`vm.rs`, `eval.rs`)

A `class` becomes a `model` and its methods functions that take the object first and change it (DESIGN_V24). `acc.deposit(5)` is a call that lends `acc`: the function changes the record it is given and the caller gets the changed record back. The instruction list handled a lent place with steps (`xs[i].field`) only through `eval.rs`, and a bare name was such a place too, so every method call left the instruction list, resolved the name, moved the record out and back, and checked its fields.

When the lent argument is a bare local or script name, the function's only lent parameter is that one and the argument is moved (`moved_name`), the call is now `CallMove` with a lend marked `whole`: the record is moved out of its slot into the callee's frame and put back on return (`vm_give_back`). A slot that holds no record, list or map, or a name the script has not bound yet, goes the old way (`lend_moved_name`), so errors read as before. The machine code hands such a call to the instruction list (`lend_direct` refuses `whole`).

### A function value is called directly (`vm.rs`)

`ops[name](a, b)` is rewritten to `__py_call2(ops[name], a, b)`, a generated function that compares the value with every function name of the program and calls the one it names (DESIGN_V24). That made every call two calls plus a chain of text comparisons. The instruction list now reads the dispatcher once when it builds a call to it (`dispatch_arms`): for every arm of the form `if f == "name": return name(a, b)` it keeps the name and the function. The call is `CallVal`: when the value is a text naming one of those functions, the function is called at once with the arguments; anything else (a closure, a built-in, a value that is no function) goes to the dispatcher as before, so error reports and their `called from` lines are unchanged.

One limit moves: a recursion through function values used to count two calls per level towards the limit of 1,000 calls; it now counts one, as a plain call does and as Python does.

A body that is straight-line arithmetic (`return a + b`: no jump, loop or call, at most eight instructions; `VmCode::small`) is run by the instruction list when it is called through a value, without entering its machine code: entering cost more than the body.

### Python's remainder in one instruction (`vm.rs`, `vmjit_cg.rs`)

In a `.py` file `a % k` means the remainder with the sign of `k`, written as `((a % k) + k) % k` (DESIGN_V25). For a whole-number literal `k` from 1 to 2^30 the three steps are now one instruction, `ModK`, which takes `rem_euclid` for a whole number and the three steps for anything else (a Float, or a value `%` refuses), so results and errors are the same. The machine code computes it with a signed remainder and one correction.

### Answers in the loop (`vm.rs`)

`type(x)` and, in a `.py` file, the Python-style `str(x)` of a whole number, a Bool or a text are answered where the call stands (`QUICK_TYPE`, `QUICK_PYSTR`), like `int`, `len` and the others before them. A comparison of two texts compares them in place instead of going through the general comparison.

## Measured

Median of 15 interleaved runs, ms, `ahsare run` with `AHSARE_NATIVE=0`, the build of `main` before the round, this round's build and Python 3.13, on the cloud machine:

| Program | Before | After | Python | After / Python |
| :--- | ---: | ---: | ---: | ---: |
| `classloop.py` | 299 | 73 | 84 | 0.86 |
| `dictc.py` | 73 | 43 | 76 | 0.57 |
| `funcval.py` | 443 | 128 | 98 | 1.31 |

Of the text and map programs `tokens` went from 150 to 120 ms (text comparisons); the eleven loop programs and the other five text and map programs did not move (within 5%).

`funcval.py` is still behind Python. Its loop stays with the instruction list: the machine code does not take an element of a list of texts, a map read by a text key or `CallVal`, and the hand-overs would cost more than the loop gains. What is left is about 1,400 processor instructions a pass spread over twelve instructions.

## Checked

Old and new builds, interpreter, plain error reports: 104 repository programs, 3,708 edge programs, 14,928 limit programs and 2,000 random programs gave the same output (one random program ran out of memory in both, with another byte count in the message); the 178 habit programs printed the same; the browser build passed its 153 checks. Programs written for the round (class methods that raise, methods used from functions, function values that are closures, built-ins or texts, remainders of every sign, of Floats, of texts and of the largest whole numbers, in hot loops with and without machine code) printed the same on both builds. `v29_tests.rs` holds them.
