# Ahsare 0.4: built loops over a list on every core

> **Türkçe özet:** Derlenen programlarda yalnız `for i in range(..)` değil, `for x in liste:` döngüleri de artık bütün çekirdeklerde.
> - **Yapılan.** Yetmiş dokuzuncu turdan beri derlenen programlar, bir aralık üzerinde dönen döngüde her turda yapılan ve hiçbir şeyi değiştirmeyen çağrıyı önceden, bütün çekirdeklerde hesaplıyordu. Liste üzerinde dönen döngü (`for t in texts: s = score(t)`) tek çekirdekte kalıyordu. Artık aynı iş liste döngüsünde de yapılıyor; çağrı bir `if` altındaysa koşul da önceden hesaplanıyor. Ayrıca bir metnin harflerini okuyan küçük yardımcı her zaman satır içine alınıyor.
> - **Ölçülen.** 4 çekirdekli makinede 3000 metni puanlayan yeni ölçüm programı (`bench/parallel/score_loop.py`) 55 ms'den 30 ms'ye; tam sayı işi yapan bir liste döngüsü 562 ms'den 153 ms'ye (3,7 kat). Tek çekirdekte fark gürültü düzeyinde.
> - **Sınır.** Gövde bir listeyi yerinde değiştiriyorsa (örneğin `sonuc.append(..)`) ve döngü bir isimde duran listeyi dolaşıyorsa çağrı alınmıyor: çağrının okuduğu bir öğe gövdede değişmiş olabilir.

Not released yet: in `main` after 0.4.0-alpha.13.

## Why

Round seventy-nine (`docs/DESIGN_V79.md`) taught built programs to work a loop's call out ahead on every core, but only for `for i in range(..)`. A model writes loops over the data it has far more often: `for row in rows:`, `for path in files:`, `for t in texts:`. The interpreter already took those (`docs/DESIGN_V38.md`); built programs, which are meant to be the fast ones, did not.

## How

`par::aot_loops` no longer skips a loop whose iterable is not a range: the same `loop_fit` decides, with the same rules as the interpreter. A body that changes values in place keeps its call only when the loop walks a list made on its own line and the call reads nothing but the element and plain names.

In `aot_dyn.rs`, `par_loop_setup` takes the elements as `ParElems` (a range start, or the list `ahs_iter` made) and the count as C text. A list loop builds the same context as a list comprehension (`items` is the list the loop walks), and the line at the top of each pass refills the part worked out ahead from the pass number `k`:

```c
if (use && k - base >= pre.u.l->len) { AV w_ = ahs_par_window(it.u.l->len, k, ahs_pw_0, &px, &use); ... }
```

The rest is round seventy-nine's machinery unchanged: the window grows with the pass number, the first passes run one at a time until the clock says threads pay, an error stops the window at the first failing pass and the loop then makes that call itself, so it raises in order.

`ahs_str_char` is now always inlined. With the call in a function of its own (`__par_loop_N`) clang stopped inlining it into `ahs_iter`, and a loop over the letters of a text ran 16% more instructions on one core; forced inline the same program is within 3% of the previous build on one core.

A list loop works ahead only when every element is a number, a Bool or a text (`ahs_par_ready_items`, the test a list comprehension already made). The first version of this round left that out: a body that changed, in place, a list the loop reached later (`for x in list(rows): ... rows[i][0] = 7`) got the call worked out on the old contents. The interpreter passes the same rule to `__par_pre` as its "plain values only" flag, and was right.

## Measurements

4-core cloud machine, clang 18, fastest of 7 runs, ms.

| program | previous main | this build, 1 thread | this build, 4 threads |
|---|---:|---:|---:|
| `bench/parallel/score_loop.py` (3000 texts scored in a list loop) | 55 | 53 | 30 |
| a list loop calling an integer function, 400 elements | 562 | 539 | 153 |

All 301 bench programs that build, previous main against this build (fastest of 3, default threads): the same output, the same total time; the programs that looked slower run the same instruction count (code placement noise).

## Checks

- 300 random programs written to hit list loops (calls on the element, under an `if`, with errors, with bodies that change lists): interpreter against built program, no new difference (29 differ on the previous main in the same way: whole numbers past 64 bits).
- 159 of them built: one thread, four threads forced on every site (`AHSARE_PAR_EAGER=1`) and the previous main's build print the same.
- ThreadSanitizer on 17 of them with four threads forced, half with the macOS layout (`AHS_TLS_SLOW`): no warning. ASan and UBSan clean.
- `v118_tests.rs`: list loops taken and printing what one core prints; a loop whose body changes a list the call may read is not taken.

## Not done

- Loops over the keys or items of a map (`for k, v in d.items()`) are not taken yet.
- A body that appends its results to a list still blocks a loop over a list held in a name, even when the elements are plain numbers or texts that cannot be changed in place.
