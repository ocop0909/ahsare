# Ahsare 0.4, fortieth round: text loops in machine code

> **Türkçe özet:** Bütün programı makine koduna taşıma planının ikinci aşaması. Metin yöntemleri (`split`, `strip`, `replace`, `upper`, dilimleme `t[a..b]`, `join`…) artık ayrı bir komut; makine kodu onları kendi küçük yardımcısıyla çağırıyor ve döngüden çıkmıyor. Değer tutan listede `for`, iki metnin karşılaştırılması ve bir metnin script adına yazılması da makine kodunda kaldı.
> - **Ölçülen** (11 çalıştırmanın ortancası, işlemci süresi, ms, önceki `main` / yeni / Python 3.13): tokens 109 / 78 / 166; joinsplit 98 / 95 / 125; strings 73 / 70 / 129; mapbuild 421 / 400 / 546. Sayı döngüleri değişmedi.
> - **Sınır.** Her yöntem çağrısı hâlâ bir yardımcı çağrısı (yaklaşık yorumlayıcının bir komutu kadar iş); metin işini doğrudan makine kodu olarak yazmak sonraki aşama.

Not released yet: in `main` after 0.4.0-alpha.9.

## Why

After the first stage (DESIGN_V39) the text programs of `bench/textmap` still ran their script-level loops in the instruction list: the cost rule banned those loops from machine code because a method call on a text (`line.strip().split(", ")`, `text[start..i]`) was a tree-walker expression (`Op::Tree`), and so were the comparisons of two texts, the store of a text into a script name and the `for` over a list of texts, each a hand-over to `vm.rs`. Machine code was compiled for them up to five times and then left unused.

## What changed

### Method calls are instructions (`vm.rs`)

A method that changes nothing (`Ex::Method`, up to four arguments) becomes `Op::Meth { dst, a, x }`: `meths[x]` holds the method's name and where each argument is read. The target is worked out first, then the arguments, as `eval.rs` does it; each is read where it is (no copy) when nothing worked out after it can change it, else it goes to a temporary first. `meth_call` calls `eval_method_call`, the same function the tree walker calls, so every method keeps its meaning, its errors and its wording. A script name that holds nothing yet gives the error `eval.rs` gives, for the first such name in the same order.

### Four more fast cases for machine code (`vm.rs`, `vmjit.rs`, `vmjit_cg.rs`)

`vm_fast` gains the method call (`FK_METH`), the next item of a `for` over a list of values (`FK_FORIN`), a jump on the comparison of two numbers or two texts (`FK_CMP`) and the store of any value into a script name (`FK_SETG`). As for the first nine, each does exactly what `vm.rs` does or nothing; when a method fails, the error is kept for `vm.rs` (`meth_err`), which reports it without working the method out a second time. A `for` whose list the run has not reached when the code is compiled is left to `vm.rs`, so that the compilation made when it is reached knows the items.

### Guesses after a fast case (`vmjit_cg.rs`)

The place a fast case writes becomes unknown, which used to send the arithmetic after it back to `vm.rs` (`int(parts[1]) + int(parts[2])`). Now the place gets a guess that a later read tests: an Int after `len`, `int`, `find`, `count` and the like, a Bool after `starts_with` and `contains`, the element kind a plain list is known to hold after `a[i]`; and an operand of arithmetic whose other operand is a number is guessed to be the same kind. A wrong guess is noted and the list compiled again with what was met, as for every other guess.

## Measured

Median of 11 interleaved runs, processor time in ms, `ahsare run` with `AHSARE_NATIVE=0`, the build of `main` before the round, this round's build and Python 3.13 (median of 7), on the cloud machine; and processor instructions (callgrind) after against before:

| Program | Before | After | Python | Instructions |
| :--- | ---: | ---: | ---: | ---: |
| `textmap/tokens` | 109 | 78 | 166 | 0.64 |
| `textmap/joinsplit` | 98 | 95 | 125 | 0.91 |
| `loops/strings` | 73 | 70 | 129 | 0.92 |
| `textmap/mapbuild` | 421 | 400 | 546 | 0.93 |
| `textmap/wordfreq` | 71 | 71 | 89 | 0.96 |
| `textmap/groups` | 64 | 66 | 94 | 0.96 |

The number loops, `bench/fill` and `bench/pyspeed` are within 1.5% in instructions (`fill/append` 1.014, `loops/records` 1.009, the rest 0.999 to 1.004) and within the machine's noise in time. On `joinsplit` and `strings` the loop is now machine code but each method call is a helper call that costs about what the interpreter's instruction costs, so the gain is the hand-overs saved, not the methods themselves.

## Checked

The build of `main` before the round against this one, and this one with machine code off, from the first pass and by default; exit status, output and error output byte for byte: 104 repo programs, 3,708 edge programs, 14,928 limit programs, 2,000 random programs, 2,500 random text and map programs, 1,000 programs with function values and classes, 192 habit programs, and 7,000 programs of a new generator (`meth_gen.py`) whose hot loops call methods on texts, lists and maps, with arguments that change the target first, failing calls inside and outside `try`, and names that hold nothing yet: 0 different.

## Next

Every function compiled on its first calls (the cost of compiling, 1 to 3 ms a list, now shows on 100 ms programs), and the hottest fast cases (text and map reads, the common text methods) written as machine code itself instead of a call.
