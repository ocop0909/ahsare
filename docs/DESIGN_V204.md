# DESIGN V204: each loop of a script has its own tries at machine code

> **Türkçe özet:** Bir betiğin her döngüsü makine koduna kendi altı denemesiyle derleniyor; önceden bütün betik altı denemeyi paylaşıyordu ve ilk döngü hepsini harcayınca sonraki döngünün yanlış tahminleri her turda yorumlayıcıya düşüyordu. Ayrıca `ljust`, `center`, `zfill`, `title`, `swapcase` gibi metin yardımcıları her harfte değil bir kez karar veriyor.
> - **Ölçülen.** matmul_zip 59,3 → 54,0 ms; name_report 90,0 → 88,0 ms.
> - **Sınır.** Bir döngü kendi altı denemesini bitirirse kalan yanlış tahminleri yine yorumlayıcıya düşer; bir betik toplam 24 denemeden fazla derlenmez.

Not released yet: in `main` after 0.4.0-alpha.13.

## What was slow

A list (a function, or the script) was compiled at most six times (`MAX_COMPILES`). A script
with several loops is one list: its machine code has an entry in each loop, and a wrong
guess in any of them asks for the list to be compiled again. When the first loop used the
tries up, a guess that is wrong in a later loop (the loop had not run when the list was
compiled, so the kinds its places held were left from the loop before) stayed wrong: every
pass left machine code there for the instruction list. `bench/pyspeed/matmul_zip.py` left
machine code about 7,000 times, `name_report.py` 6,700 times, `group_rows.py` 10,000 times.

Separately, `pad` (`ljust`, `rjust`, `center`, `zfill`) found its method's name with
`trim_start_matches`, which builds a text searcher on each call, and `recase` (`title`,
`capitalize`, `swapcase`) compared the method's name with each name at every letter.

## What changed

- `Meta` counts compilations per start (`tries_at`): six for each place a compilation was
  asked to start at, 24 in all for the list (`MAX_COMPILES_IN_ALL`, `vmjit.rs`).
- `pad` takes the name with `strip_prefix` and puts an ASCII fill in as runs of bytes;
  `recase` settles which of its three it is before the letters. Together 58M fewer
  instructions in name_report (180,000 calls).
- More tries cost more compiling: on a second core by default, on the running one in tests
  and with `AHSARE_JIT_BG=0`, where name_report takes 1,266M instructions against main's
  1,201M.

## Measured

Wall ms, median of 15, interleaved, main / this: matmul_zip 59.3 / 54.0, name_report
90.0 / 88.0, group_rows 112.6 / 112.9, montecarlo 114.1 / 114.2.

## Tried and left

Guesses are partly the kinds places held before (`St::hint`). Dropping those for temporaries
in three ways (at a start, when `vm.rs` writes one, when a call empties one) took
name_report from 1,201M instructions to 977M and matmul_zip from 1,102M to 795M, but made
`pyspeed/pairs.py` 43% and `keys.py` 29% slower: those loops live on the same hints.

## Checked

- 400 random scripts and functions of two to four loops that give one name a whole
  number, a text, a Float, a list or a tuple in turn, with text helpers and arithmetic on
  it: each prints what main prints, without machine code, with machine code from the first
  pass and by default.
- 300 random programs of `title`, `capitalize`, `swapcase`, `ljust`, `rjust`, `center` and
  `zfill` with ASCII and other fills, on texts and bytes: the same as main and as Python.
- The full bench survey with `bench/parallel`: same output, nothing slower.
- `v204_tests.rs`.
