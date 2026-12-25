# Ahsare 0.4: calls that read the place on every core

> **Türkçe özet:** Bir listenin sıralarını gezen döngülerde çağrı öğeyle birlikte sırayı da okuyorsa (`for i, x in enumerate(xs): f(i, x)`, `for i in range(len(xs)): f(i, xs[i])`) artık bütün çekirdeklerde önceden hesaplanıyor, yorumlayıcıda da derlenen programlarda da.
> - **Yapılan.** Sıra her turda değiştiği için böyle bir çağrı önceden hesaplanmıyordu. Artık çağrı için yapılan işlevler öğeyle birlikte onun sırasını da alıyor; `enumerate`'in başlangıç değeri de ekleniyor.
> - **Ölçülen.** 4 çekirdekli makinede yeni ölçüm programı (`bench/parallel/enum_index.py`): `ahsare run` yaklaşık 57 ms'den 35 ms'ye, derlenmiş halinde 90 ms'den 37 ms'ye (Python yaklaşık 950 ms).
> - **Sınır.** Gövde `i`'ye yeni bir değer veriyorsa ya da çağrı başka bir sırayı okuyorsa (`xs[i + 1]`) döngü tek çekirdekte kalıyor; Ahsare'nin kendi sayaçlı `enumerate` biçimi henüz alınmıyor.

Not released yet: in `main` after 0.4.0-alpha.13.

## Why

`for i, x in enumerate(xs): out.append(f(i, x))` is as common as the loop without `i`, and `for i in range(len(xs)): f(i, xs[i])` too. A loop over the places of a sequence (docs/DESIGN_V150.md, docs/DESIGN_V156.md) works its calls out from the sequence's elements; a call that read the place as well was refused, since the place changes on every pass.

## How

The place is known for every element worked out: it is where the element stands. So a loop over places may now take a call that reads the name for the place (`LoopFit::index`): `i` of `enumerate`, which must not be set again in the body, with its start if `enumerate` has one (a name the call then reads), or the loop's own name of `range(len(xs))`. In the functions made for the call that name is the place given to them (`__par_pos`), plus the start.

Interpreter: such a loop asks `__par_pre` in mode 5, which works the part out from `[place, element]` pairs and keeps the elements alone for the check, as mode 1 does. Built programs: the made functions take the place after the element (`AotRewrite::indexed`), and a thread gives each the position it works on.

## Measurements

4-core cloud machine, clang 18, five runs each, ms: `bench/parallel/enum_index.py` `ahsare run` 52 to 64 (previous main; its `range(len(xs))` loop changes nothing in place and was spread already) against 32 to 37; built 68 to 94 against 35 to 42; Python 863 to 1086.

## Checks

- `v166_tests.rs`: `enumerate` from 0 and from a start held in a name, texts, under an `if`, places read with `xs[i]` and `i`, bodies that change the walked list by another name, an error in order; the interpreter prints what it prints with the analysis off, a built program the same on four threads forced and on one.
- 200 random `enumerate` programs and 200 random `range(len(S))` programs (calls such as `f(x + i)`, bodies that write `S[i]`, append to the walked list, pop from it): interpreter on one thread, forced on four and with defaults the same; one thread the same as the previous main; built the same as the interpreter; built on one thread, forced on four and the previous main the same.
