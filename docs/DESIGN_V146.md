# Ahsare 0.4: work for a later run at the lowest priority

> **Türkçe özet:** `ahsare run` uzun süren bir programı ilk çalıştırırken arkada makine koduna derlemeye başlar; bu derleme artık en düşük öncelikte çalışıyor.
> - **Yapılan.** Arkadaki derleme (C derleyicisi dahil) ve ispat işi, sonraki çalıştırmalar için yapılan işler; ama aynı anda bütün çekirdekleri kullanan bir programdan işlemci alıp ilk çalıştırmayı yavaşlatıyordu. Artık işletim sistemine en düşük öncelikle başlatılıyorlar: boşta çekirdek varsa aynı hızda bitiyorlar, yoksa yorumlayıcıya yol veriyorlar.
> - **Ölçülen.** Önbellek boşken ilk çalıştırma: `bench/parallel/primes.py` 843 ms'den 710 ms'ye (yalnız yorumlayıcı 700 ms), `kv_loop.py` 233'ten 215'e; 19 programın toplamı 5,8 s'den 5,6 s'ye. İkinci çalıştırma yine derlenmiş programla (primes 228 ms).
> - **Sınır.** 100 ms'den kısa programlar zaten derlemeye girmiyor; onlarda değişiklik yok.

Not released yet: in `main` after 0.4.0-alpha.13.

## Why

A program still running after 100 ms on the interpreter is built in a second process (`__build-cache`, `docs/DESIGN_V14.md`), which runs `clang`. The build takes 0.5–5 s, so on a first run the interpreter nearly always finishes first; the build is for the next run. On four cores, a program whose interpreter uses all four (`bench/parallel/primes.py`) lost a core to `clang` for most of its run: 700 ms alone, 820–840 ms with the build beside it.

## How

`spawn_builder` and `spawn_prover` (run_auto.rs) start their process through `in_background`: on Unix `setpriority(PRIO_PROCESS, 0, 19)` between fork and exec (on Linux the priority belongs to the thread, which is the new process's only one, and `clang` inherits it); on Windows `IDLE_PRIORITY_CLASS`, which the processes it starts inherit. With free cores the build runs as fast as before.

## Measured

First run with an empty cache (`AHSARE_CACHE_DIR` fresh each time), median of 3, main d7405c7 → this change, 4 cores: primes 843 → 710 ms, kv_loop 233 → 215, grid 31 → 27; the other 16 programs of `bench/parallel` and the long `bench/pyspeed` programs within noise; total 5,787 → 5,618 ms. The built program is still in the cache for the second run (primes 228 ms, montecarlo 30 ms).

## Also measured, left for later

Building takes 1–5 s (`pyspeed/dates.py` 5.3 s with `ahsare build`, 3.8 s for the run cache at `-O2`), nearly all of it in `clang`'s optimiser and code generator, half of it on the runtime's own functions, which every program compiles again.
