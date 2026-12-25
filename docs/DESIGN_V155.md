# Ahsare 0.4: worker threads kept between parallel jobs

> **Türkçe özet:** Paralel işler için iş parçacıkları artık bir kez açılıp saklanıyor, yorumlayıcıda da derlenen programlarda da; böylece kısa işler de bütün çekirdeklere dağıtılıyor.
> - **Yapılan.** Şimdiye kadar her paralel iş (bir döngünün önceden hesaplanan parçası, bir liste kavrayışı) iş parçacıklarını baştan açıp kapatıyordu. Bu, derlenen programlarda iş başına yaklaşık 170 µs, yorumlayıcıda 350 µs tutuyordu; bu yüzden ancak 2 ms'den uzun işler dağıtılıyordu ve bir tabloyu satır satır kuran programlar tek çekirdekte kalıyordu. Artık iş parçacıkları saklanıyor ve bir iş onları uyandırıyor; iş başına maliyet derlenen programlarda yaklaşık 5 µs'ye, yorumlayıcıda 57 µs'ye indi. Dağıtma eşiği de buna göre 0,2 ms'ye (yorumlayıcıda 0,5 ms) düştü.
> - **Ölçülen.** 4 çekirdekli makinede tabloyu satır satır kuran yeni ölçüm programı (`bench/parallel/table_rows.py`): `ahsare run` yaklaşık 266 ms'den 136 ms'ye, derlenmiş halinde 211 ms'den 114 ms'ye (Python yaklaşık 3000 ms).
> - **Sınır.** Çok kısa satırlar (toplamı 0,2 ms'nin altında) yine tek çekirdekte kalıyor.

Not released yet: in `main` after 0.4.0-alpha.13.

## Why

A loop whose call is worked out ahead, or a comprehension, spreads its work as a job: threads start, take blocks, and end. Starting threads with the large stacks Ahsare gives them cost about 170 µs per job in a built program and about 350 µs in the interpreter (most of it in the kernel, mapping stacks), measured with every site forced onto four threads over 2,000 small jobs. So both engines spread a job only when the clock said the rest of it would take at least 2 ms, and a table built a row at a time (`for i ..: row = []; for j ..: row.append(cell(i, j))`), where each row is well under that, stayed on one core.

## How

Built programs (`aot_runtime.c`): the threads a job needs are started once, detached, and kept. A job sets the pool's job and count under a lock and wakes them (`pthread_cond_broadcast`, or a hand-declared `SRWLOCK` and `CONDITION_VARIABLE` on Windows); each worker takes one share, runs `ahs_par_work`, and counts itself done. A worker looks for the next job a few thousand pauses before it sleeps, and the program's thread looks for the end of a job the same way before it waits, since jobs often follow each other closely. Each job starts a worker as a new thread started: no try frame, no roots, nothing being raised, outside any job; what it made for itself is given back at the end of the job, and its scratch sizes are reset with it. The clock's gate now looks after 50 µs and spreads when the rest would take 0.2 ms.

Interpreter (`interpreter.rs`, `mod keep`): kept threads take calls through a channel each. `keep::run` hands out the job's function, erased to an address it keeps valid by waiting for every call before it returns (a panic in any call goes on afterwards, on the calling thread, as `std::thread::scope` did). Each call takes its own worker interpreter as before, sets the thread's map order, kinds and parallel flag, and runs in the thread's kept slots (`ParStack`, which every call leaves empty). The gate looks after 50 µs and spreads when the rest would take 0.5 ms.

## Measurements

4-core cloud machine, clang 18, five runs each, ms (random comparisons running beside them): `bench/parallel/table_rows.py` `ahsare run` previous main 254 to 288, this build 126 to 143; built 204 to 215 against 99 to 120; Python 2688 to 3369. Every site forced onto four threads, 2,000 jobs of 64 small calls: built 386 to 50 ms (one thread 43), interpreter 758 to 174 ms (one thread 59).

## Checks

- `v152_tests.rs`: a table built a row at a time, a comprehension per row, and rows that stop with an error part of the way, caught, between rows that do not, three times in one process: the interpreter prints what it prints with the analysis off; a built program prints the same on four threads forced and on one.
- ThreadSanitizer on built programs with every site forced: no race in the pool.
- Random programs of the last rounds (pair loops, two calls, enumerate, zip, Ahsare map loops; about 1,200): interpreter on one thread, forced on four and with defaults the same; built against interpreter the same as before.
