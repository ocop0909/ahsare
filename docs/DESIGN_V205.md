# Ahsare 0.4: numbers beside a class with operators add with no call in built programs

> **Türkçe özet:** Sınıflarından biri `+`, `-` ya da `*` işlemini tanımlayan Python programlarında, derlenmiş program iki düz sayının toplamını, farkını ve çarpımını artık o işlemin yardımcı fonksiyonunu çağırmadan yapıyor.
> - **Ölçülen.** bench/pyspeed/ops_beside.py derlenmiş 26-30 → 2 ms (yorumlayıcı 7.5, Python 104).
> - **Sınır.** Yalnız iki tarafı da derleme sırasında sayı olduğu bilinen işlemler (sayı tutan adlar, sabitler, bunların `+ - *` ve `-x` birleşimleri). Bir tarafı nesne olabilen işlemler eskisi gibi yardımcıdan geçiyor.

Not released yet: in `main` after 0.4.0-alpha.13.

## Why

In a Python program where a class defines `__add__`, `habit_ops` (DESIGN_V64) writes every `a + b` of the program as `__py_o_add(a, b)`, a function that asks whether either side is such an object and otherwise returns `a + b`. The interpreter learned to skip that function for plain numbers (DESIGN_V174, `Op::OCall`); built programs still called it. `bench/pyspeed/ops_beside.py`, a class with `__add__` beside a loop `s = s + i * 3` over a million numbers, took 26 ms built against 7.5 ms in the interpreter: each pass made a call and boxed its result, and `s` became a boxed value.

## How

`Emitter::emit_call` takes a call of `__py_o_add`, `__py_o_sub` or `__py_o_mul` whose two arguments are known to be numbers before they are emitted (`number_rep`: whole-number and decimal literals, names held as numbers, names held as a value that is only ever a whole number, `+ - *`, `-x` and such calls of them; a name with nothing given yet counts as a number, as the passes take every name until a value says otherwise) and emits the operator itself (`emit_arith`), exactly as for the same program without the class. Every other call stays a call.

Two rules that apply to `x = x + e` now apply to `x = __py_o_add(x, e)` too: the running-sum reach of DESIGN_V182/V186 (so `s` stays a plain `int64_t`), and the fast form of DESIGN_V183 for a name held as a value that is only ever a whole number (`fast_expr`, `fast_names`), so a sum that starts near 2^63 adds in place while it fits and goes on as a number past 64 bits after.

## Measured

Built, cpu ms (least of 7) and instructions, against main 49a3155: ops_beside 26-30 → 2 (instructions 0.022). The other bench programs with such classes (vec_ops, 33_vec, edge_props) are unchanged; programs without them emit the same code.

## Checked

- 300 random programs (`stability/og.py`): a class with one to three of `__add__`, `__sub__`, `__mul__` (and sometimes the right-side method) beside sums over loops, sums starting near and past 2^63, decimals, values that are an object in some passes and a number in others, functions called with numbers and objects, Bools, texts and lists: Python, the interpreter without and with machine code and the built program print the same for all.
- `v205_tests.rs`: the loop over numbers has no call of `__py_o_add`, and the built program under ASan and UBSan prints what the interpreter prints.
