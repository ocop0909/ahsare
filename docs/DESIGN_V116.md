# Ahsare 0.4: machine code made on a second core

> **Türkçe özet:** Yorumlayıcı, sık çalışan bir listenin makine kodunu artık kendisi derleyip
> beklemiyor: liste ikinci bir çekirdekteki derleyici iş parçacığına veriliyor, program
> aynı anda talimat listesiyle sürüyor, makine kodu hazır olunca onu devralıyor.
> - Bench'teki 293 programın toplam süresi 8.936 ms'den 8.565 ms'ye indi (Python 84.600 ms).
>   `wordcount` 59 → 49 ms, `textmap/joinsplit` 89 → 83, `textmap/slices` 53 → 48,
>   `pyspeed/perms` 38 → 36.
> - Çıktılar değişmedi; tek çekirdekli makinede, test eşiklerinde ve paralel kavrayışın
>   iş parçacıklarında derleme eskisi gibi yerinde yapılıyor.

Not released yet: in `main` after 0.4.0-alpha.13.

## Why

A list that gets hot (DESIGN_V18) was compiled by the thread that runs the program: the
program stopped for the compilation, 1 to 3 ms a list with Cranelift. In a program that
runs for tens of milliseconds those stops are a large part of the time: `textmap/slices`
spent 9.5 ms of its 51 ms in four compilations, `parallel/wc_loop` 12.8 ms in five. The
same cost kept the thresholds high (4096 calls, about 8,000 loop passes; DESIGN_V46).

## What changed

- **A compiling thread.** `vmjit.rs` starts one thread (`ahsare-jit`, 32 MiB of stack) on
  the first list it compiles. When a list asks for machine code, the running thread does
  what needs the running frame, under the module's lock: the checks of before, the count of
  tries, and `Meta::root` (the kinds of the frame's places and the script's names). It
  then marks the list `PENDING`, hands the compiling thread the list and an `Arc` of the
  program, and goes on with the instruction at hand. The compiling thread takes the lock,
  runs the code generator and gives the list its machine code (`cell.code`, `call0`,
  `READY`) as before; a compilation that made nothing leaves the list as it did.
- **While a list is pending** it runs as instructions; asking again costs one load. Any
  other list that wants machine code while the compiling thread holds the module asks on a
  later pass (`try_lock`), so the running thread never waits on a compilation. A wrong
  guess (`missed`) still takes the lock: it is rare.
- **Where it compiles in place, as before:** `AHSARE_JIT_BG=0`; one core; a test's or
  `AHSARE_JIT_AT`'s thresholds (unless `AHSARE_JIT_BG=1`); a thread of a parallel
  comprehension; a list of another program than the interpreter's own; a compiling thread
  that could not be started.
- The compiling thread sets the program's map order (`dict::set_insertion_order`), the one
  thread-local value the code generator reads.

Machine code already starts and stops at any instruction (the hand-overs of DESIGN_V18), so
when it takes over changes nothing a program prints.

## Measured

Wall time, median of 3 runs on 4 cores, the whole bench survey (293 programs with a Python
twin, bench/parallel included): 8,936 ms before, 8,565 ms after; Python 84,600 ms. Four
programs stay behind Python as before (`pyspeed/perms` 36 vs 29 ms, `pyspeed/pairs`,
`textmap/slices`, `parallel/wc_loop` within a few per cent). Interleaved, median of 11:
`loops/wordcount` 59.1 → 48.9 ms, `textmap/joinsplit` 88.6 → 82.5, `textmap/slices`
52.6 → 48.2, `pyspeed/perms` 38.4 → 36.2; the parallel programs and the number loops did not
move. Lowering the thresholds now that a compilation costs the program nothing (1024, 256 and
64 calls) gave nothing on the loop programs, the probes of DESIGN_V46 or the slow ones, so
they stay.

## Checked

`jitcmp.py` with `AHSARE_JIT_BG=1` (every compilation on the compiling thread, at the
thresholds 1, 2, 7 and the usual ones): 3,708 edge programs, the examples, 400 plain and
1,500 generated programs, no difference apart from the known byte counts of out-of-memory
reports. A first version gave the thread a 256 MiB stack: under the comparer's 3 GiB address
limit one generated program then ran out of memory; 32 MiB does not. The tests of
`vmjit_tests.rs` run every program also with the lists compiled away, and
`lists_compiled_on_another_thread_take_over` checks that machine code made there takes over.

## A later step: one compilation for every thread

The threads of a parallel comprehension compile in place, each under the module's lock. A
thread that waited for the lock while another compiled the same list then compiled it
again, and counted a try each time: `pyspeed/objects.py` made 10 compilations where 4 do,
`parallel/primes.py` 4 where 1 does. With enough cores a list could use up its tries
(`MAX_COMPILES`) and stay instructions for the rest of the run. Now `compile` looks again
once it holds the lock: machine code another thread made that starts at this place and has
no known wrong guess is used as it is. Compilations, main / new: `parallel/mandel` 6 / 2,
`primes` 4 / 1, `small_items` 4 / 1, `score_loop` 4 / 2, `primes_loop` 7 / 4,
`pyspeed/objects` 10 / 4. Outputs of bench/parallel are the same with machine code off, at
the second pass and as usual.
