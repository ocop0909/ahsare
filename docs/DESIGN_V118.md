# Ahsare 0.4: functions that hold a value are called straight

> **Türkçe özet:** Başka bir fonksiyonun içinde yazılıp dışarı verilen ve bir değer tutan fonksiyonlar (kapanışlar) artık dağıtıcıdan geçmeden doğrudan çağrılıyor.
> - Böyle 500.000 çağrı 102 ms'den 59 ms'ye indi (Python 49). Yorumlayıcıda da makine kodunda da.
> - Sözlüğe yeni anahtar eklemek daha az iş: dict_comp 86 ms'den 80 ms'ye indi (Python 73).
> - `try` içinde sık yakalanan hatalar daha ucuz: hatanın türünü bulan yardımcılar artık makine koduna çevrilmeye çalışılmıyor. Her onuncu turda hata yakalayan döngü 64 ms'den 52 ms'ye indi (Python 36).
> - 600 rastgele kapanış programı ve 900 sınıf programı eski sürümle aynı çıktıyı ve hata raporlarını veriyor.

Not released yet: in `main` after 0.4.0-alpha.13.

## Why

A program read by Python's rules turns a function written inside another and given out into a
value `["__py_n_f_2", k]`: the lifted function's name and the values it holds. A call `f(x)`
through such a value goes to the dispatcher `__py_call1(f, x)` (habit_lift.rs), which asks
`type(f)` twice, reads `f[0]`, compares it with each name and reads `f[1]`, then calls the
function: two calls and about fifteen instructions per call. `Op::CallVal` (DESIGN_V66) had
skipped the dispatcher only for plain functions named by text.

## What changed

- **Arms for functions that hold one value.** `carry_arms` reads the dispatcher's
  `if type(f) == "List":` branch for arms `if f[0] == "name": return name(f[1], a1, .., an)`.
  `CallVal` keeps them beside the plain arms.
- **The frame made ready.** For such an arm the arguments move up one place and the held value
  goes before them (`CallVal::pick_ready`), and the function is called at `base + 1`. The
  function value stays where it is until the call is over, as for plain arms, so the slow
  paths and error reports that look at it find the same function. A frame with no room left
  goes to the dispatcher.
- **Machine code** asks `ahs_ready` to make the frame ready and calls the function as it calls
  any other. When the call has to be handed to the instruction list (the function has no
  machine code yet, or the stack is deep), `ahs_unready` first puts the arguments back, so
  that the instruction is run once, as written. A first try that handed the instruction over
  with the frame already made ready moved the arguments twice; random programs with machine
  code at every first pass found it.
- **Adding a key to a map** (`Dict::push_new_hashed`): the three cached walks are let go only
  when there are any, and the test that keeps a map's keys in order compares keys of 8 to 32
  bytes 8 bytes at a time instead of through `memcmp`.

- **Error helpers stay instructions.** The library's helpers that name an error a `try` took
  (`__py_kind`, `__py_known`, `__py_parent`, `__py_no_name`) read texts only. Machine code
  for them guessed numbers, missed on the first text and was made again, six times per
  helper, each compilation about 1.7 ms. They are never compiled now.

## Numbers

Release build, cloud machine, median of 15 runs, ms (`bench/pyspeed`, times in
`dictmake.json`):

| program | before | after | Python 3.13 |
|---|---|---|---|
| `closures.py` | 101.7 | 58.8 | 48.9 |
| `dict_comp.py` | 85.7 | 80.0 | 73.2 |
| `funcval.py` | 54.2 | 54.7 | 74.5 |
| `try_loop.py` | 63.5 | 51.9 | 36.2 |

All 382 bench programs, fastest of 3 each: 6537 ms before, 6427 ms after; none moved by more
than 8%. With the error helpers left to the instruction list, 383 programs: 6450 ms before,
6447 ms after, none moved by more than 8%.

## Checked

- 600 random programs of functions holding a value (one or two arguments, numbers, texts,
  lists, Bools and Floats held, errors inside them caught), beside plain functions, lambdas and
  functions holding two values: the same output and error reports as before, also with
  machine code at every first pass, and the same output as Python 3.13.
- 900 random programs of classes, each also with machine code at every first pass and with
  every comprehension on threads: the same as before.
- 3,276 programs, also with machine code at every first pass: no crash. 1,400 random Python
  programs: the same as before.
- The library tests and three new ones in `v118_tests.rs` (the interpreter, machine code at
  every first pass, built programs); two new tests of key order and key equality in `dict.rs`.

## A later step: the arm picked without copying the name

Every call through a function value asks `CallVal::pick` (vm.rs) which arm takes it; machine
code asks twice (`ahs_pick`, then `ahs_ready`). For a function that holds a value, `pick`
copied the pair's first item (the name, a text) out of the list and compared it with each
arm's name through `memcmp`. It now reads the name where it is (`Items::item`) and compares
the few bytes in line (`same_name`). Nothing a program sees changes.

`closures.py`: 55.9 ms before, 40.2 after (Python 3.13: 47.7), median of 9. The 390 programs
of `bench/` print the same; only `closures.py` moved more than 8%. 1,000 random programs of
functions holding values (as above, with machine code at every first pass too) and 1,400
random Python programs: the same as before.
