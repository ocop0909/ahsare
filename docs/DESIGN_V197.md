# Ahsare 0.4: counted `while` loops walk the places of their list

> **Türkçe özet:** Sayaçlı `while` döngüleri (`i = 0`, `while i < len(xs):`, sonda `i += 1`) artık `for i in range(len(xs))` gibi listenin yerleri üzerinden dağıtılıyor.
> - **Yapılan.** Böyle bir döngü eskiden bir aralık döngüsüne çevriliyordu ve listenin tamamı her parçada iş parçacıklarına yeniden denetlenerek veriliyordu; bu yüzden dört çekirdek tek çekirdeğin ancak biraz önüne geçiyordu. Artık sayaç 0'dan başlıyorsa döngü, çağrının okuduğu listenin yerleri üzerinden yürüyor; başka bir sayıdan başlıyorsa eskisi gibi aralık üzerinden. Bitişi `len(xs)` değil de bir ad olan `for` döngüleri de (`for q in range(n): f(xs[q])`) artık aynı yolu kullanıyor.
> - **Ölçülen.** 4 çekirdekte `bench/parallel/while_loop.py` yorumlayıcıda 108–132 ms'den 61–68 ms'ye (Python 98–117 ms; eskiden Python'un gerisindeydi), derlenmiş hâli 21–23 ms'den 10–12 ms'ye.

Not released yet: in `main` after 0.4.0-alpha.13.

## From 0, over the places

`par::while_as_for` (docs/DESIGN_V176.md) wrote a counted `while` as `for k in s..n` with `s` the count's value before the loop, a name. `at_place` (docs/DESIGN_V156.md) only takes a range from the literal 0, so such a loop was worked out ahead over the range, the list it reads handed to the threads as a captured value and checked whole with every part. Now the loop is written twice under the same guard: `if s == 0: for k in 0..n` and otherwise `for k in s..n`. The first is a range from 0, which `at_place` takes.

## Any end

`at_place` took only `range(len(xs))` (Ahsare's `0..xs.len`), to find `xs`. It now takes any end when the call and its condition read exactly one sequence at the place (`xs[k]`): the values are worked out as far as `xs` reaches (the interpreter's `__par_pre` over the places, the built `ahs_par_upto` that clamps to the list's length), and a place past it is the call's own, which fails as on one core. So `for q in range(n): f(xs[q])` and a `while j < n` with `n = len(xs)` earlier walk the places too.

## Measurements

4-core cloud machine, ms, previous main against this note: `bench/parallel/while_loop.py` run 108 to 132 against 61 to 68 (Python 98 to 117), built 21 to 23 against 10 to 12.

## Checks

- `v197_tests.rs`: a `while` from 0 to the length, to a name, from 3, and a `for` to a name, and an end past the list that fails part way, print what one core prints in the interpreter and built; the built program walks the places (`ahs_par_upto`). `v176_tests.rs` and `v179_tests.rs` now count each loop in its two forms.
- 300 random programs of counted whiles (`pargen/gen17.py`) and 250 of `range(len(xs))` loops (`pargen/gen12.py`) in the interpreter, one core, forced onto four threads and default: the same. Built against the interpreter, forced onto four threads: the same as with the previous main, apart from two programs where the built program now names a caught error `TypeError`, as Python does, where it said `Exception`.
- The full set of tests of the language crate.
