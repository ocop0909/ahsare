# Ahsare 0.4: Python's `random`, `hashlib` and `copy` in built programs

> **Türkçe özet:** `random`, `hashlib` ve `copy` kullanan Python programları artık makine koduna çevriliyor.
> - Python'un sayı üreteci (Mersenne Twister) C'de, Python'un tohumlama yoluyla: tohum verilen bir program Python'un ve yorumlayıcının çektiği sayıların aynısını çekiyor. `random.random()` ve `randint` düz sayı olarak dönüyor.
> - Monte Carlo denemesi (`bench/pyspeed/montecarlo.py`, 1,2 milyon çekiliş): yorumlayıcı 187 ms, derlenmiş program 16 ms, `ahsare run` 19 ms; Python 159 ms. Python'dan 10 kat hızlı.
> - `hashlib`'in altı özeti (md5, sha1, sha224, sha256, sha384, sha512) ve `copy.copy` / `copy.deepcopy` da C'de.
> - **Yolda düzeltilen:** yorumlayıcıda `copy.deepcopy([a, a])` düz sayı listesi `a`'yı iki ayrı kopyaya bölüyordu, demetin kopyası liste oluyordu. Artık iki motor da Python'un verdiğini veriyor.
> - 247 alışkanlık ve günlük programdan 3'ü daha derleniyor.

Not released yet: in `main` after 0.4.0-alpha.10.

## Why

Simulations, games, shuffles and test data are among the most common things a model writes, and they all draw random numbers: every such program stayed in the interpreter, which was slower than Python on them (187 ms against 159 on the benchmark). `hashlib` (cache keys, checksums) and `copy.deepcopy` (state snapshots) kept many more programs from building.

## What

- `random`: the interpreter's Twister (pysys.rs) in C: CPython's `init_by_array` seeding from a whole number (its 32-bit words, sign dropped), a Bool or a text (the text and its SHA-512 read as one large number), `getrandbits`, the rejection draw below a bound, `gauss` with its kept second value, `shuffle`, and `sample` with CPython's choice between a pool and a set of what is taken. A program that sets no seed takes one from the clock, as the interpreter does; such runs differ from run to run on both engines.
- `random.random()` and a draw below a bound are emitted as calls that return plain C numbers, so `x * x + y * y <= 1.0` and `rolls[random.randint(1, 6)] += 1` never box a value.
- `hashlib`: md5, sha1, sha224, sha256, sha384 and sha512 written out in C (built programs link nothing new), with the interpreter's error for any other name.
- `copy.copy` and `copy.deepcopy` on lists, maps, sets and records, with a table of what was copied so one object under two names is one object in the copy, and Python's identity rules: the copy of a tuple or a frozenset is the same object; the deep copy of a tuple is the same tuple when every item's copy is that item, and a new one otherwise; the deep copy of a frozenset is a new one.
- The interpreter took a plain-number list's two names apart in a deep copy (such lists had no address in the copy table) and turned a tuple's copy into a list; both now follow Python.

## Measured

`bench/pyspeed/montecarlo.py` (800,000 `random()`, 200,000 `randint`, 2,000 shuffles of 52, 50,000 `gauss`, 50,000 `choice`, seeded; the output is Python's to the last digit), median of 5, ms: Python 3.13 159; interpreter 187; built binary 16; `ahsare run` once the build is kept 19.

## Checked

- 140 random programs of seeded draws (14 kinds of seed, 24 kinds of draw, 11 kinds of error inside `try`): 25,000 lines, the built program the same as the interpreter.
- 147 texts around the block sizes through the six digests, `update`, text seeds of 0 to 1,000 bytes: built program, interpreter and Python the same.
- 60 random programs of nested lists, tuples, maps, sets, frozensets and objects under shared names, copied shallow and deep and then changed: 2,600 lines, Python, the interpreter and the built program the same.
- These programs under AddressSanitizer and UndefinedBehaviorSanitizer with leak checks: clean.
- `v81_tests.rs`; the crate's tests, clippy, `scripts/native_equivalence.py`.
