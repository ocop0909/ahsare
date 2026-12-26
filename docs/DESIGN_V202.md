# DESIGN V202: texts and lists joined in machine code with no hand-over

> **Türkçe özet:** Makine kodu, iki metni veya aynı türden iki listeyi birleştirirken ya da iki metni karşılaştırırken işi yorumlayıcıya devretmiyor; `vm.rs`'in hızlı yolu doğrudan çağrılıyor.
> - **Ölçülen.** bench/pyspeed/perms_built.py 65,5 → 59,9 ms (Python 58); komut sayısı 765M → 731M.
> - **Sınır.** Yalnız iki metin (`+` ve karşılaştırmalar) ve aynı türden iki liste (`+`); başka her şey eskisi gibi devrediliyor.

Not released yet: in `main` after 0.4.0-alpha.13.

## What was slow

Machine code does `a + b` itself when both are numbers. For two texts or two lists it
handed the instruction to `vm.rs` (`ahs_step`), which sets up a run of the instruction list
for the one instruction: about 300 instructions before `vm_bin` even starts. A recursive
`perms` that builds `[xs[i]] + p` and `xs[:i] + xs[i + 1:]` did that twice per element.

## What changed

`Op::Bin` has a fast case (`FK_BIN`, `vm.rs`): two texts with `+` or a comparison, or two
lists of one kind with `+` (`lists_join`), are worked out by `vm_bin`, which cannot fail on
them; anything else returns to the hand-over, before anything was read. Machine code
(`vmjit_cg.rs`, `bin`) calls the fast case where it cannot read both operands as numbers.

## Measured

`bench/pyspeed/perms_built.py`, wall ms, least of 7: 65.5 → 59.9 (Python 58).
Instructions (callgrind, one core): 765M → 731M.

## Checked

- 400 random programs of `+`, `*` and comparisons between texts, lists, tuples, bytes,
  numbers, Bools and `None`, with text and list accumulators and `TypeError`s caught, in
  loops of 3 to 3,000 passes: each prints what main prints, without machine code, with
  machine code from the first pass and by default.
- The full bench survey with `bench/parallel`: same output.
- `v202_tests.rs`.
