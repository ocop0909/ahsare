# Ahsare 0.4: counted while loops on every core in built programs

> **Türkçe özet:** Sayaçlı `while` döngüleri (`i = 0`, `while i < len(xs):`, sonda `i += 1`), `ahsare run`'da olduğu gibi (docs/DESIGN_V176.md) derlenen programlarda da bütün çekirdeklerde çalışıyor.
> - **Yapılan.** `ahsare build` aynı dönüşümü yapıyor: döngü, sayacı ve sonu tam sayıysa sayacın geçtiği aralık üzerinde bir `for` oluyor ve bu `for` öteki döngüler gibi önceden, bütün çekirdeklerde hesaplanıyor; değilse yazıldığı gibi kalıyor. Tam sayı denetimi derlenen kodda tek bir karşılaştırma.
> - **Ölçülen.** 4 çekirdekte `bench/parallel/while_loop.py` derlenmiş hâlde 24–28 ms'den 15–21 ms'ye.
> - **Sınır.** docs/DESIGN_V176.md'deki koşullar aynen geçerli.

Not released yet: in `main` after 0.4.0-alpha.13.

## How

`par::aot_loops` calls `par::while_as_for` (docs/DESIGN_V176.md) on each statement, as `par::rewrite_loops` does: the `for` it makes is worked out ahead like any built range loop, and the body of the `while` kept for other counts is looked at for inner loops. `aot_loops` takes the body as a `Vec` for that. The dynamic C backend answers `__par_ints(a, b)` as a scalar: `1` for a number it knows to be whole, `0` for a float or a boolean, `x.tag == AT_INT` for a value of any kind.

## Measurements

4-core cloud machine, ms: `bench/parallel/while_loop.py` built 24 to 28 (previous main) against 15 to 21.

## Checks

- `v179_tests.rs`: the three `while` loops of the interpreter's test are built as loops worked out ahead; the built programs of both tests print what the interpreter prints, forced onto four threads and on one.
- 120 random programs of counted `while` loops (docs/DESIGN_V176.md's generator): built against the interpreter, no difference but four the previous main has too (texts past the built length limit); built on one thread, forced on four and with the previous main the same.
