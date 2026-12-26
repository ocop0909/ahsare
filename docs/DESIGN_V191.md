# Ahsare 0.4: deep trees, macOS and number functions for recursive calls side by side

> **Türkçe özet:** Derlenen programlarda kendini iki yarı için çağıran işlevlerin çağrıları (docs/DESIGN_V184.md) üç sınırını kaybetti.
> - **Yapılan.** İş parçacıkları artık her derinlikteki liste ve kayıt ağaçlarını okuyabiliyor (en çok birkaç milyon değer); eskiden yalnızca üç kat derinliğe kadar okuyabildikleri için büyük bir ağacın üst katları tek çekirdekte kalıyordu. Özellik macOS'ta da açık: oradaki iş parçacıklarının her biri kendi değerlerini tutuyor, programın kendi iş parçacığı da çağrılar sürerken kendi kopyasını kullanıp sonra geri alıyor. Ahsare'nin kendi kurallarıyla yazılmış, yalnızca sayıyla çalışan işlevler (fib gibi) de birden çok çekirdekli makinede bölünüyor; tek çekirdekli makinede eskisi gibi en hızlı tek çekirdek yolunda kalıyor.
> - **Ölçülen.** 4 çekirdekte, derlenmiş: 300.000 düğümlü bir ağacın toplamı (`bench/parallel/deep_tree.py`) 96–118 ms'den 58–64 ms'ye (Python 892 ms); Ahsare'de fib(35) 75–83 ms'den 29–35 ms'ye.
> - **Sınır.** Tek iş parçacığına sınırlanan bir çalıştırmada (`AHSARE_THREADS=1`) Ahsare'nin sayı işlevleri artık yaklaşık %15 daha yavaş (79'dan 91 ms'ye), çünkü programın sayı yolu değil genel çalışma zamanı kullanılıyor; program o makinede derlenirken tek çekirdek görülürse sayı yolu korunuyor. macOS'taki ölçüm GitHub'daki macOS denetimleriyle sınırlı.

Not released yet: in `main` after 0.4.0-alpha.13.

## Deep trees

`ahs_par_ready_all(v)` (aot_runtime.c) walks `v` with a stack of its own: numbers, booleans, texts (counted now, as `ahs_par_ready` does), and lists and records of them to any depth, at most 4,194,304 values; a map or any other value says no. Two calls side by side check their captured values with it (`ParSite::whole`), where comprehensions and loops keep `ahs_par_ready_deep(v, 3)`. Each call side by side walks what it hands over; there are few of them (one per idle thread and level), and the walk costs a fraction of the work it hands over.

## macOS

`AHS_FORK_OK` is now `AHS_PAR_OK`. Under `AHS_TLS_SLOW`, each thread kept for calls side by side sets `ahs_hot_mine` to values of its own when it starts; the thread that starts calls side by side (the fork that takes `ahs_fork_active` from 0) copies the program's values (`ahs_hot_main`) to a copy of its own before `ahs_par_on`, and when it ends them (it ends last, since every call it handed over ends first) takes back the root stack, as `ahs_par_spread` does for a comprehension.

## Number functions in Ahsare programs

`par::aot_rewrite` now leaves a function of plain numbers in a program of Ahsare's own rules as written only when the machine that builds it has one core (`available_parallelism`, or `AHSARE_THREADS`): the typed backend is about 15% faster on one core, the calls side by side about 2.5 times as fast on four.

## Measurements

4-core cloud machine, four runs each, ms, built: `bench/parallel/deep_tree.py` 96 to 118 (previous main) against 58 to 64, one thread 93 to 119; fib(35) in Ahsare 75 to 83 (typed) against 29 to 35, one thread 86 to 94; Python 892 for the tree.

## Checks

- `v191_tests.rs`: whole trees checked; a tree twelve levels deep with texts in it and lists of lists of texts print what the interpreter prints, forced onto four threads and on one; fib in an Ahsare program goes side by side where there is more than one core and prints the same.
- 120 random Ahsare programs of recursive number functions (some failing on some inputs), and 270 random Python programs of trees, sorts and counts: built against the interpreter, forced onto four threads, the same; the same again with the runtime compiled as on macOS (`AHS_TLS_SLOW`).
- ThreadSanitizer on the tree program forced onto four threads, as on Linux and as on macOS: only the plain read of a reference count beside another thread's atomic change, the pattern comprehensions on threads show too.
