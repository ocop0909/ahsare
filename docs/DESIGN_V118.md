# Ahsare 0.4: a comprehension on its own becomes machine code

> **Türkçe özet:** Tek başına duran büyük bir liste ya da sözlük kavrayışı artık kendi
> geçişleri sırasında makine koduna geçiyor; sayı aralığı üzerindeki kavrayışın adımı da
> makine kodunun içinde yapılıyor.
> - Talimat sayısı: `pyspeed/dict_comp` %16, `tuple_sort` %12, `pairs` %8 azaldı.
>   Süre: `pairs` 70 → 67 ms, `dict_comp` 110 → 107, `tuple_sort` 59 → 54.
> - Çıktılar değişmedi. Makine koduna geçmesi kazandırmayan kavrayışlar (her geçişte
>   yorumlayıcıya dönen) eskisi gibi talimat listesinde kalıyor.

Not released yet: in `main` after 0.4.0-alpha.13.

## Why

A comprehension did not ask for machine code itself (DESIGN_V42): a compilation stopped the
program for 1 to 3 ms, more than one comprehension usually gains. So a script whose work is
one large comprehension (`pairs = [(i, i % 7) for i in range(300000)]`, `names = {i: str(i)
for i in range(500000)}`) ran it to the end as instructions. Since DESIGN_V116 a list is
compiled on a second core while the program runs on, so asking costs the program nothing.

When a comprehension inside a loop was machine code, every step of it was still a call of
the instruction list's own step (`fast`), also over a range.

## What changed

- **A comprehension asks.** `CompMore` counts its passes as a loop's end does (the range's
  next number or the list's next position, every `tick` passes) and asks for machine code
  with the loop's heat. The body of a comprehension (`CompMore`'s target) is a place where
  machine code can start, so it takes over in the middle of the passes.
- **Steps over a range in machine code.** `CompNext` and `CompMore` over a range compare
  and count in registers when the next number and the end are known whole numbers;
  `CompPrep` of a range tells the code generator so. Over anything else they stay `fast`.
- **The cost rule** (`bans`) counts a comprehension's own instructions (`CompNext`,
  `CompMore`, `CompSplit`, `CompPush`, `CompPut`, `CompKey`) as gaining nothing, as it
  does texts and methods: they are the same work as machine code. A comprehension whose
  passes hand back to the list (a filter on values of unknown kind) stays a list.
- A place compiled again (after a wrong guess) that still gets no start there stays with
  the instruction list, as a place compiled for a second time already did: one compilation
  fewer for `textmap/wordfreq`.

## Measured

Instructions (callgrind, compiling in place), main / new: `pyspeed/dict_comp` 427.6M /
358.6M, `tuple_sort` 335.4M / 295.3M, `pairs` 476.6M / 440.3M. Wall time, interleaved,
median of 15: `pairs` 69.9 → 66.9 ms (Python 67), `dict_comp` 110.5 → 107.5 (Python 92),
`tuple_sort` 58.6 → 54.3 (Python 53), `wordfreq` 52.9 → 53.5. The whole survey (296
programs incl. bench/parallel, interleaved, median of 3): 9,812 → 9,494 ms, same outputs;
the programs that came out slower were measured again and were noise.

## Checked

With every compilation on the compiling thread (`AHSARE_JIT_BG=1`): 3,000 random programs
whose hot parts are comprehensions (`comp_gen.py`), 600 method and 600 text/map programs
against main, run as is, from the first pass and without machine code; `jitcmp.py` on the
3,708 edge programs and 1,000 generated ones. No difference. `vmjit_tests.rs`:
`comprehensions_alone_get_machine_code` (pairs, a map, a filtered map, an error in the
middle of the passes, items that change kind).
