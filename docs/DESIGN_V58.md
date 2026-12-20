# Ahsare 0.4: two names for one object, kept in step (`.py` files)

> **Türkçe özet:** Python kurallarıyla okunan bir programda (`.py`) bir nesneye iki ad verilince (`a = hesaplar[i]`), bir yoldan yapılan değişiklik çoğu durumda öbür ada geçmiyordu ve program hiçbir şey söylemeden yanlış sonuç veriyordu.
> - **Bulunan.** Yapay zekânın yazdığı türden bir hesap programı (`a = hesaplar[k]`, `if not a.cek(t):`) Python'da 24190, Ahsare'de 175 yazıyordu. Rastgele üretilen 800 programın 653'ü Python'dan farklı çıktı veriyordu.
> - **Yapılan.** `if a.f():` sınamasındaki değişiklik geri konuyor; `print(a.v)` ve `str(a)` artık izlemeyi bitirmiyor; kabın içinde yapılan değişiklikten sonra (`d["a"].v = 2`, `xs[3].v = 1`) ad öğeyi yeniden okuyor; `c = b` ile `c`, `b`'nin öğesini adlandırıyor; bir öğe geri konunca aynı kabın öbür adları da yeniden okunuyor; döngü gövdesinin sonunda hâlâ aynı öğeyi adlandıran ad döngü içinde izleniyor.
> - **Ölçülen.** Hesap programı artık Python'la aynı. 800 rastgele programda farklı çıkan 653'ten 17'ye indi. 192 alışkanlık programı yine 191 aynı.
> - **Sınır.** Döngü gövdesinin sonunda başka bir öğeye verilen ad (`a = xs[1]` gövdenin sonunda) bir sonraki turda izlenmiyor; `break` ya da `continue` olan döngüler eski kuralla çalışıyor.

Not released yet: in `main` after 0.4.0-alpha.9.

## Why

docs/DESIGN_V28.md made a name given an element of a container (`a = xs[i]`) share the changes made through it, by putting the element back after every line that changes the name in place. It stopped following the name whenever the container was changed in any other way, so that a put-back never brought back an older element. That rule was safe against stale writes but lost writes instead, and it fired far more often than needed:

- `print(xs[0].v, a.v)` is read as calls of `__py_str`, and any `__py_` call was taken to change its arguments: the next line's change to `a` stayed in the copy.
- `if not a.withdraw(7):` changed `a` in the test of an `if`; tests were never looked at.
- `d["a"].v = 2` while `b = d["a"]` ended `b`, though `b` still names the same object.
- `c = b` made `c` follow the name `b`, not `b`'s element, so `b = d["k"]` later left `c` behind.
- A loop body that changed the container anywhere ended every alias of it for the whole loop.

A model's program hit the second case at once: a bank-account loop (`a = accts[k]`, `a.deposit(x)`, `elif not a.withdraw(y):`) printed `175 7445000` where Python prints `24190 1653811`.

## What changes

All in `habit_alias.rs`, the pass that runs before a `.py` program runs. No engine changes, `.ahs` files are untouched.

1. **Helpers that only read.** `__py_str`, `__py_repr`, the output helpers, `ord`/`chr`, JSON writing and `__py_shown` change nothing they are given.
2. **Tests of `if`.** When the test changes an alias in place, both ways start by putting it back (and by reading the container's other aliases again, as below).
3. **A store inside the container reads the alias again.** A store, list method or call whose target lies below the alias's container or beside its slot (`d["a"].v = 2`, `xs[3].v = 1`, `xs[0].n.append(x)`, `method(xs[2])`) cannot put another element in the alias's slot, so the alias reads its element again (`b = d["a"]`) and stays. A store into the container or above it (`xs[0] = y`, `xs.insert(0, y)`, a call given `xs`) still ends the alias.
4. **A put-back reads the others again.** Putting an element back puts the same element in its slot; every other alias of that container reads its element again, in case it names the same one.
5. **`c = b` where `b` names an element** makes `c` name that element, not the name `b`.
6. **Loops.** The aliases at the head of a loop are found by repeating the body on a copy until they settle: those that hold before the loop and, with the same element, at the end of the body. `for i in 0..3` with written-out ends runs at least once, so what holds at the end of its body holds after it; for any other loop what holds after it is what holds both before and at the end of the body. A body with `break` or `continue` keeps the earlier rule.
7. `x = x` changes nothing.

## Measured

- The bank-account program: Python's output.
- Random programs (a class with methods that change it, a list and a map of objects, aliases given and given again, method calls as statements, in `if`/`elif` tests and in assignments, stores through the container, nested loops), each run by `python3` and by `ahsare run` with `AHSARE_NATIVE=0`:

| set | `main` | this round |
| --- | --- | --- |
| 400 programs, seeds 0 to 399 | 318 differ | 7 differ |
| 400 programs, seeds 5000 to 5399 | 335 differ | 10 differ |

  The ones left give `a` another element at the end of a loop body (case of the limit above).
- `bench/habits`: 191 of 192 the same as Python, as before.
- Library tests of ahsare-lang: all pass; two new tests in `v28_tests.rs`.

## Limit

An alias is followed only where the program text shows which element it names. A name given different elements on different passes of a loop, or in the two ways of an `if`, is not followed past that point.
