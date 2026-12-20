# Ahsare 0.4, thirty-eighth round: machine code that keeps going

> **Türkçe özet:** Ahsare'nin makine kodu bir döngüde metin, sözlük, fonksiyon değeri ya da class metodu gördüğünde o komutu yorumlayıcıya veriyor, sonra her şeyi unutup baştan okuyordu; bu yüzden böyle döngüleri çoğu zaman hiç makine koduna çevirmiyordu. Bu tur, makine kodunun bütün programı kapsaması yolunda ilk adım.
> - **Unutmadan devam.** Yorumlayıcıya verilen bir komuttan sonra makine kodu yalnız o komutun yazdığı yerleri yeniden okuyor; sayı tutan sayaçlar ve diğer adlar bildiği gibi kalıyor.
> - **Hızlı yardımcılar.** Liste, sözlük ve metin okuma, uzunluk, metin kurma, sözlükte sayaç artırma, sözlüğe ve listeye yazma, listeye ekleme, `str`/`int`/`len` gibi yerleşikler makine kodundan doğrudan, her biri kendi küçük yardımcısıyla yapılıyor; yorumlayıcıya ancak alışılmadık bir durumda (hata dahil) dönülüyor.
> - **Fonksiyon değeri ve class metodu makine kodunda.** `ops[ad](a, b)` adı seçip doğru fonksiyonu makine kodundan makine koduna çağırıyor; `nesne.metot(x)` nesneyi kopyalamadan fonksiyona veriyor ve geri alıyor.
> - **Ölçülen** (7 çalıştırmanın ortancası, ms, eski / yeni / Python 3.13): class metot döngüsü 69 / 18,5 / 77; fonksiyon değeri 121 / 81 / 92; wordcount 47 / 43; kelime sıklığı 70 / 67. Sayı döngüleri değişmedi.
> - **Sınır.** Metin yöntemleri (`split`, `strip`, `replace`…) hâlâ yorumlayıcıda; bunlar sonraki aşama.

Not released yet: in `main` after 0.4.0-alpha.9.

## Why

The machine code of the instruction lists (DESIGN_V18, V19) took number loops to 5 to 80 times Python's speed, but a loop that touched a text, a map, a function value or a method of a `class` object stayed in the instruction list. The generator handed such an instruction to `vm.rs` (`ahs_step`) and then forgot every kind it knew (`kill`): after the hand-over a loop counter was read again as an unknown value. Its cost rule counted 70 units for a hand-over against 10 gained per instruction, so most such loops were never compiled at all. A survey of the 212 benchmark and habit programs on the build of `main` before this round found one program slower than Python (`ops[name](a, b)`, 1.27 of Python's time) and the text and map programs at 0.6 to 0.85 of it.

This round is the first stage of a plan to make machine code cover whole programs, with the interpreter as the fall-back only.

## What changed

### A hand-over forgets only what it touched (`vmjit_cg.rs`)

`kill_after` replaces `kill` after a hand-over: every instruction kind has its effect listed (`effect`): the places it writes, the temporaries it reads (left `()`), and whether it may run a function (which may change script names and places that hold `()`). Only those places become unknown. An instruction kind whose effect is not listed still makes everything unknown. A hand-over of such known instructions costs 45 units in the cost rule instead of 70.

### Fast cases called from machine code (`vm.rs`, `vmjit.rs`)

`AhsareInterpreter::vm_fast` holds the common case of nine instruction kinds: a load of a value, `a[i]` of a list, a map by a text key or a text by position, `len`, `a[i] = v` and `m[k] = v`, `xs.push(v)`, the quick built-ins (`str`, `int`, `float`, `len`, `abs`, `min`, `max`, `type`), making and joining a text, and the map counter `m[k] += n`. Each case does exactly what `vm.rs` does or nothing at all; machine code calls it (`fast`), and when it says no the instruction goes to `vm.rs` with errors and all. Machine code calls a function made for the one kind (`ahs_fast::<K>`), so the case runs without a dispatch. A script name that had no value yet when the list was compiled, and an empty list (it takes the form of its first item), go to `vm.rs` instead, so that the code is compiled again once they hold something.

The depth check before a call is machine code; a list asked for an entry it cannot give (its loop costs more than it gains) is not compiled again for that entry.

### Function values and methods (`vmjit_cg.rs`)

`CallVal` (DESIGN_V29) is machine code: `ahs_pick` tells which arm the value names, and each arm calls its function as machine code calls any function (`call`), the dispatcher last. The value stays in its place until the call is over, so `ahs_call_exit` can tell which function was called when the called body does not simply return.

A method call that lends a whole record, list or map (`CallMove` with `whole`, DESIGN_V29) is machine code too (`call_move_whole`): the value moves into the parameter, the function is entered as for a lending call (it leaves the parameter in place) and the value moves back. Any other end goes to `ahs_lend_exit`, which already gave a whole value back.

## Measured

Median of 7 interleaved runs, ms, `ahsare run` with `AHSARE_NATIVE=0`, the build of `main` before the round, this round's build and Python 3.13, on the cloud machine:

| Program | Before | After | Python |
| :--- | ---: | ---: | ---: |
| `pyspeed/classloop.py` | 69 | 18.5 | 77 |
| `pyspeed/funcval.py` | 121 | 81 | 92 |
| `pyspeed/dictc.py` | 40 | 39 | 70 |
| `loops/wordcount` | 47 | 43 | |
| `textmap/wordfreq` | 70 | 67 | |

Processor instructions (callgrind), before / after: `classloop` 870 / 229 million, `funcval` 1376 / 827, `wordfreq` 0.89, `wordcount` 0.91, `dictc` 0.92, `sieve` and `mandel` 0.95. The other number loops and fill programs within 0.1%. `joinsplit` does 2.7% more: its text-building loop is now machine code whose helpers cost about what the interpreter costs, and it is compiled three times.

## Checked

Machine code off against machine code from the first pass, the second, the seventh and by default; and the build before against this one; exit status, output and error output byte for byte. Details in the pull request.

## Next

The next stages, each to land with its own measurements: method calls on texts (`split`, `strip`, `replace`, `upper`) as instructions with fast cases, so that text loops leave the interpreter; every function compiled on its first calls; and the fast cases of the hottest kinds written as machine code itself.
