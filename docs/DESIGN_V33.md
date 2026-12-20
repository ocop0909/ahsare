# Ahsare 0.4, thirty-third round: `*args`, `nonlocal`, slice assignment and set operators

> **Türkçe özet:** Python programlarının en sık kullandığı ve Ahsare'de hâlâ hata veren dört yazım artık çalışıyor.
> - **Yapılan.** `def f(a, *args, **kwargs)`, `f(*xs, **opts)`, `print(*xs)`, `zip(*satırlar)`, her şeyi olduğu gibi ileten sarmalayıcı (`return func(*args, **kwargs)`), işlev değerine adlı argüman, `nonlocal n`, `xs[a:b] = ys`, `xs[::2] = ..`, `del xs[a:b]`, `bytearray(n)`, sayılarda `|`, `&`, `^`, `<<`, `>>`, `|=`, kümelerde `|`, `&`, `^` ve `.py` dosyasında `-`.
> - **Nasıl.** Çağrıların çoğu derleme anında çözülüyor: `*args` sıradan bir liste parametresi, `**kwargs` bir sözlük parametresi olur; adı bilinen bir listenin `*xs` ile yayılması doğrudan `xs[0], xs[1]` okunur. Yalnız işlev değerleri, çalışırken hangi işlevi gösterdiklerine bakan tek bir yardımcıdan geçer. `nonlocal n` dış işlevde `n`'yi tek öğeli bir listeye koyar; iki işlev aynı listeyi paylaşır.
> - **Ölçülen.** Python'la aynı çıktı veren alışkanlık programı 179 / 186'dan 187 / 189'a; modellerin yazdığı 30 tam programdan değişmeden çalışan 20'den 22'ye çıktı (`wish-4-primes` ve `wish-6-build-order` 13 durumun hepsini geçiyor). Eski ve yeni sürüm binlerce programda aynı çıktıyı veriyor; yalnız zaten hata veren iki örnek dosyanın hata metni değişti.
> - **Sınır.** Bu yazımlar yalnız yorumlayıcıda çalışır; `ahsare build` onları almaz ve `ahsare run` yorumlayıcıya döner. Süsleyici (`@cache`, `@deco`) hâlâ yok; demetler liste olarak yazılır.

Not released yet: in `main` after 0.4.0-alpha.9.

## Why

After the thirty-first round the habit programs and the 30 whole programs that sessions wrote still stopped on the same few spellings: `*args` in a head (`star_args`), a list spread into a call (`star_call`), `nonlocal` (`closure_counter`), `a | b` on sets (`set_ops`), `{..} | {..}` on maps (`dict_merge`), slice assignment (`wish-4-primes`: `sieve[i*i::i] = bytes(..)`) and set difference (`wish-6-build-order`). Each was an error, so making it run changes no program that ran.

## What runs now

| Written | Means, as in Python |
| --- | --- |
| `def f(a, *rest, key=1, **named)` | `rest` is a list of the arguments past `a`; `named` a map of the named arguments no parameter takes; `key` after `*rest` is given by name |
| `def f(a, *, key=1)` | `key` given by name (here also by place) |
| `f(*xs)`, `f(1, *xs, 2)`, `f(**opts)`, `f(*xs, **opts)` | the list's elements as arguments, the map's entries as named ones |
| `print(*xs)`, `print("a", *xs, sep="-")` | each element written as `print` writes it |
| `zip(*rows)`, `max(*xs)`, `min(*xs)` | the spread list is what they take |
| `g(*args, **kwargs)` with `g` a function value, `g(5, h=2)` | the call of the function `g` names, with its parameters bound by place and by name |
| `nonlocal n` in a function inside a function | `n` of the outer function is set |
| `xs[a:b] = ys`, `xs[a:b:step] = ys`, `del xs[a:b]` | that part of the list replaced (a step other than 1 needs as many values as places, else `ValueError`) |
| `bytearray(n)`, `bytes(n)`, `bytearray(xs)` | a list of `n` zeros, a copy of `xs` |
| `6 \| 3`, `6 & 3`, `6 ^ 3`, `1 << 4`, `x >> 2`, `mask \|= bit` | the bit operations on Ints (and on Bools) |
| `a \| b`, `a & b`, `a ^ b`, `a \|= b` on sets; `d1 \| d2` on maps | union, intersection, symmetric difference; the merged map |
| `a - b`, `a -= b` on sets, in a `.py` file | the difference (in an `.ahs` file `-` on lists stays what it was) |

The bit and set operators and `*`/`**` work in an `.ahs` file too, since each was an error there.

## How

- **Heads.** The parser takes `*name` and `**name` in a head and keeps them as ordinary parameters, marked in the function's signature (`habit_calls::Signature::rest` and `::kw`).
- **Calls of the program's own functions** are bound when the program is read (`bind_starred` in `habit_calls.rs`): the arguments past the others become a list literal for `*rest`, unknown named ones a map literal for `**named`. A list spread into places is read in place when it is a name, a field or an element (`f(*dims)` is `f(dims[0], dims[1])`, `f(a, *xs)` with `*rest` is `f(a, xs[0], .., xs.slice(k, ()))`); a map spread into names gives each parameter `m["p"]` or `m.get("p", default)` and `**named` the rest. A spread of anything else goes through the function's value.
- **Function values.** `__py_call<n>`, the dispatcher of the twenty-fourth round, now also calls functions with `*rest` and `**named`. A call with `*`, `**` or a named argument of a value goes to a new dispatcher, `__py_apply_all(f, xs, named)`, written for the program's functions (`habit_lift::apply_dispatcher`): it binds by place from the list and by name from the map, then defaults.
- **`nonlocal`.** The parser keeps `nonlocal a, b` as a mark. When the inner functions are lifted (`lift_nested`), the outer function starts with `a = [a]` (or `[()]`), every read of `a` there and in its inner functions becomes `a[0]` and every assignment one to `a[0]`; the inner functions carry the one list, which the language shares since the twentieth round.
- **Slice assignment** is the assignment of `__py_setslice(xs, a, b, ys)` or `__py_setstep(xs, a, b, step, ys)` to the place `xs` names (`xs`, `obj.items`, `grid[1]`), with Python's rules for open, negative and clamped bounds.
- **Operators.** The lexer turns a lone `|` (outside `case` lines), `&` and `^` into three marks the parser reads at Python's precedence (below comparison: `|`, then `^`, then `&`, then `<<` / `>>`, then `+`); they call `__py_bor`, `__py_band`, `__py_bxor`, `__py_shl`, `__py_shr`. `|=`, `&=`, `^=` are written out in the token pass.

## What does not change

- Every program that ran runs the same: none of these spellings parsed before. The two exceptions are files that stopped with an error before and still do, with another message (`examples/mlp_sparse.ahs` and `examples/ffn_t158.ahs` use a `|>` that is not the language's).
- Decorators other than `@dataclass` (`@cache`, `@functools.lru_cache`, a decorator of your own) are not there yet; write `g = deco(f)`.
- Tuples still print as lists, so `print(list(zip(*rows)))` prints `[[1, 4], ..]`.
- The new built-ins are the interpreter's, like the other Python built-ins (`pyrt.rs`): `ahsare build` refuses such a program by name and `ahsare run` answers it with the interpreter.

## Measured

- Habit programs (`bench/habits`): three new ones (`slice_assign`, `star_wrapper`, `nonlocal_total`), 189 in all. `main` before this round: 179 of 186 the same as Python; now 187 of 189 (left: `{:.1f}` at a half, kept on purpose, and `re`).
- 30 whole Python programs sessions wrote, unchanged, against their hidden cases: 20 → 22 (`wish-4-primes` and `wish-6-build-order`). Left: `fractions`, and the seven programs that import a module of their task.
- Old build (`main` 5b1e968) against new: 104 programs of the repository (2 different, the two error messages above), 3708 programs for the new paths of earlier rounds and 14,928 programs at the limits, 0 different; 2000 random programs, 0 different apart from the one that runs out of memory in both.
- Language tests: six new (`v33_tests.rs`), each program checked against what `python3` prints.
