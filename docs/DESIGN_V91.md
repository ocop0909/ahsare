# Ahsare 0.4: Python generators that never end

> **Türkçe özet:** Hiç bitmeyen Python üreteçleri (`while True: yield ...`) artık çalışıyor.
> - `for x in fib(): ... break`, `enumerate(primes())`, `zip(xs, cycle("abc"))`, `islice(count(5), 3)`, `next(g())` Python'un verdiğini veriyor; önceden program "This generator never ends" diyerek hiç başlamıyordu.
> - `itertools.count` ve `itertools.cycle` geldi; bitmeyen bir üreteci kullanan üreteç de çalışıyor.
> - Bir ada konan üreteç (`gen = fib()`) kaldığı yerden sürüyor: `next(gen)`, `for x in gen`, `islice(gen, 4)`.
> - Yol: üreteç, çağıranın istediği kadar değer verip duruyor; daha fazlası gerekince ikiye katlanan sayıyla yeniden çalışıyor. Bu yüzden yalnız dışarıda bir şey değiştirmeyen üreteçler böyle çalışıyor; değiştirene açık bir hata veriliyor.
> - 200 rastgele programda Python'la aynı; makine koduna derlenen programlar da aynı.

Not released yet: in `main` after 0.4.0-alpha.10.

## Why

A model writing Python reaches for an endless generator without a second thought: the Fibonacci numbers, the primes, ids, `itertools.count()` in a `for` with a `break`. Ahsare reads a generator as the list of what it yields, worked out before the first value is used, so such a program was refused at once ("This generator never ends"). Two of the everyday benchmark programs, `09_itertools.py` and `12_generator.py`, stopped there.

## What

A generator that never ends gives as many values as its caller asks for, and is run again for more. That is invisible only when running it again changes nothing, so it is done for a generator that changes nothing outside itself.

- `pylib.rs` `endless_generators`: a generator never ends when a `while True:` that nothing leaves (no `break`, `return` or `raise`) stands in it, or a `for` over a call of another such generator (or `enumerate` of one) that nothing leaves; worked out until no more are found. `replayable` keeps those that name no `global`, `nonlocal` or `self`, call no `open`/`input`/`eval`, and change in place (`.append(..)`, `x[..] = ..` and the other changes) only the values they made themselves. One that never ends and changes what is outside it gets a clear parse error.
- Such a generator takes what it is asked for when it starts (`__py_genb()`, `pyrt::GENB_FN`, a thread-local; built programs `ahs_f___py_genb`) and stops before the value after it: `if len(yielded) >= budget: return yielded` in front of each `yield`.
- `endless_callers` rewrites the callers that use a part of one:
  - `for target in g(..):` and `for target in enumerate(g(..)[, start]):` take the values in parts of 16, 32, 64, …: each part runs `g` again with that budget, the loop walks the values it has not seen yet, and a `break` of the block (not of a loop inside it) ends the parts too. A part shorter than its budget means the generator ended.
  - `islice(g(..), stop)` and `islice(g(..), start, stop[, step])` ask for `stop` values; `next(g(..))` for one.
  - `zip(..)` with such a generator beside lists, texts, `range(..)` or names asks for as many as the shortest of the others.
  - `name = g(..)` on a line of its own keeps the generator in the name as a map of its call (a `lambda`), the values worked out so far and where the reader stands; `next(name)`, `next(name, default)`, `for target in name:` (a `while` that takes one value at a time and stops at a mark) and `islice(name, [start,] stop)` take the next values from it (`__pl_gen_next` in `pylib.py`), running the call again with twice the budget when they run out.
  - Anywhere else (`list(g())`, `sum(count())`) the generator raises an error that says how to take a part, instead of running forever.
- `itertools.count(start, step)` and `itertools.cycle(xs)` in `pylib.py`, generators like any other.
- A bare `return` after a condition on the same line (`if i >= n: return`) gave nothing (`()`) where it should give what the generator yielded so far; it now does, as a `return` on a line of its own did.

## Limits

- A generator run again works its values out again: taking `n` values costs up to about twice the work of `n`.
- A value past what the caller takes is worked out (up to the next power of two), so an error that only a later value would raise can show where Python would not reach it.
- A generator kept in a name is a map underneath: printing it shows the map, not `<generator object ..>`, and passing it to another function walks it only through `next` and `for` written where the name is.

## Checked

- 330 random programs (2 to 5 generators of six shapes, among them ones that walk another, and twelve uses each: `for` with `break` and `continue` and loops inside, `enumerate` with a start, `islice` with start, stop and step, `next`, `zip`, `sum(islice(cycle(..)))`, and in 94 of them a generator kept in a name and read by `next`, `for` and `islice` in turn): the interpreter prints what Python 3.13 prints; 15 of them built: the same, but for one whose numbers pass 64 bits, where the built program stops and `ahsare run` prints the interpreter's run.
- The bench and habit programs: only `09_itertools.py` and `12_generator.py` changed, both now Python's output.
- `v90_tests.rs` (and the generator test of `v64_tests.rs`, now with a generator that is taken whole); the crate's tests (669), clippy, `scripts/native_equivalence.py`.
