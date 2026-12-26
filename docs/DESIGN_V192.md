# Ahsare 0.4: functions that read files on every core

> **Türkçe özet:** Dosya okuyan işlevler artık birden çok çekirdekte çalışıyor.
> - **Yapılan.** `open(yol)` ya da `with open(yol) as f:` ile dosya okuyan bir işlev, eskiden dosya açma yardımcısının döndürdüğü değer "başkasının olabilir" sayıldığı için tek çekirdekte kalıyordu; artık okunan dosyanın yeni bir değer olduğu biliniyor, işlev hiçbir şeyi değiştirmeyen işlevler gibi dağıtılıyor. Bir döngünün içinde bir dosyaya yazılıyorsa (ya da dışarıya başka bir şey yapılıyorsa), dosya okuyan çağrı öne alınmıyor, sırasında çalışıyor.
> - **Ölçülen.** 4 çekirdekte 200 dosyalık kelime sayımı (`bench/parallel/wc.py`) yorumlayıcıda 495–644 ms'den 243–287 ms'ye (Python 552 ms); `wc_loop.py` 590'dan 258–270 ms'ye (Python 682); derlenmiş `wc.py` 0,98–1,23 s'den 0,37–0,40 s'ye.
> - **Düzelen.** Ana kodda, satır satır okuyan bir işlev (`for line in f:`) zaten dağıtılıyordu ve aynı döngü o dosyaya ekleme yaptığında eski içeriği okuyabiliyordu; 300 rastgele programda eski sürüm 7 programda Python'dan farklı yazıyordu, yenisi hiçbirinde.

Not released yet: in `main` after 0.4.0-alpha.13.

## Reading a file makes a new value

In a program of Python's rules, names share their objects, so the analysis of `par.rs` asks of each name whether its value was made in the function (`is_made`). `f = open(path)` is written `f = __py_open(path, "r")`, and a call's value was taken to be anyone's; `f.read()` empties `f` (`__py_fread` pops its lines), so the function changed a value that might be someone else's and was never worked out on another core. `__py_open` in a reading mode makes a new list of the file's lines (texts, plain values), so `is_made` now says so, shallow and deep. A function that opens a file for writing is still refused, as before (`call_safe`).

## A pass that writes keeps the read in order

A loop's call is worked out ahead of the passes before it (docs/DESIGN_V129.md and on). A value of the program is checked when it is taken (`__par_ok`), but a file is not a value of the program: a pass that appends to the file the next call reads would be missed. So `loop_fit` now refuses a fit whose call or condition reaches a capability (`Effects::reach`: a function that uses the file system) when the loop's body reaches outside the program other than by printing (`Effects::touches_outside`: any call `call_safe` refuses, apart from `print`, `log` and the output helpers). Comprehensions and calls side by side are not concerned: they work their calls out at one point, with nothing in between.

This also fixes a fault older than this note: a function that read line by line (`with open(p) as f: for line in f: ...`) was already taken, since it empties no value of its own, and a loop that appended to the file it read could read it early.

## Measurements

4-core cloud machine, ms, previous main against this note: `bench/parallel/wc.py` run 495 to 644 against 243 to 287 (Python 552); `wc_loop.py` 590 to 600 against 258 to 270 (Python 682); built `wc.py` 982 to 1233 against 365 to 400. Five ways of reading files 200 times in a comprehension or loop: `open(p).read()` 707 against 145 to 168, `f = open(p); f.read(); f.close()` 636 against 259 to 267, `readlines()` 224 against 57 to 64, `open(p, encoding=..)` 213 against 69 to 80, line by line already spread (61 against 50 to 73).

## Checks

- `v192_tests.rs`: a comprehension and a loop of calls that read files are taken; a loop that appends to the file its call reads is not, with either way of reading; on several cores, both print what one core prints (the second fails on the previous main).
- 300 random Python programs that write files, then read them in comprehensions, `for` and `while` loops, some writing or appending to the files between passes (`pargen/gen19.py`), forced onto four threads, against Python: the interpreter 0 different (previous main 7), built 0 different.
- The full set of tests of the language crate.
