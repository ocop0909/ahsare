# Ahsare 0.4: loops over the places of a list on every core

> **Türkçe özet:** `for i in range(len(xs)):` (Ahsare'de `for i in 0..xs.len:`) döngüsünde çağrı `xs[i]` okuyorsa artık bütün çekirdeklerde önceden hesaplanıyor, yorumlayıcıda da derlenen programlarda da.
> - **Yapılan.** Bu döngülerde çağrı listenin kendisini okuduğu için iş parçacıklarına verilmiyordu; döngü gövdesi listeyi değiştirebilirdi. Artık döngünün öğesi `xs[i]` sayılıyor: değerler listenin öğelerinden hesaplanıyor ve her biri, çağrının yapıldığı yerde okuduğu öğe hesaplandığı öğeyle aynıysa alınıyor. Liste döngü sırasında değişirse, küçülürse ya da başka bir adla değiştirilirse sonuç tek çekirdekteki gibi kalıyor.
> - **Ölçülen.** 4 çekirdekli makinede yeni ölçüm programı (`bench/parallel/index_loop.py`): `ahsare run` yaklaşık 66 ms'den 25 ms'ye, derlenmiş halinde 83 ms'den 21 ms'ye (Python yaklaşık 600 ms).
> - **Sınır.** Çağrı `i`'yi başka bir biçimde de okuyorsa (`f(i, xs[i])`, `xs[i + 1]`) döngü tek çekirdekte kalıyor.

Not released yet: in `main` after 0.4.0-alpha.13.

## Why

`for i in range(len(xs)): out.append(f(xs[i]))` is how a great deal of Python, and of what models write, walks a list. The call reads `xs`, a list held in a name, so it was handed to threads only when the body changed nothing in place; a body that appends its results (`out.append`) does, so the loop stayed on one core in the interpreter and in built programs. Ahsare's own `for i in 0..xs.len:` was the same.

## How

`par::at_place`: a loop over `range(len(xs))`, `range(0, len(xs))` or `0..xs.len` whose call (and the condition it is made under, if any) reads the loop's name only as `xs[i]`, and reads `xs` no other way, walks the places of `xs`. Its element is `xs[i]`: the functions made for the call take the element where the call read `xs[i]`, and the loop is worked out over the elements of `xs`, as Python's `enumerate` is (docs/DESIGN_V150.md). Where the call is made, it reads `xs[i]` as the program does and takes the value worked out ahead only while that is the element it was worked out from; else it makes the call. So a body that changes `xs`, by its name or another, or makes it shorter, gets what one core gets, an `IndexError` past the end included.

In built programs the part worked out at each refill reaches only as far as the list does then and up to its first element a thread may not read (`ahs_par_upto`), since the body may have changed it since the loop began. This also holds for `enumerate`, whose sequence can be the program's own list.

## Measurements

4-core cloud machine, clang 18, five runs each, ms: `bench/parallel/index_loop.py` `ahsare run` 66 to 106 (previous main) against 24 to 25; built 70 to 85 against 20 to 23; Python 599 to 610. Ahsare's `for i in 0..xs.len: out.append(work(xs[i]))` over 2,000 elements: run 42 to 21, built 38 to 13.

## Checks

- `v156_tests.rs`: numbers and texts, under an `if`, `i` read elsewhere in the body, a body that changes the list by another name (and puts a list in it for a moment), a list that shrinks under the loop, an error in order, Ahsare's form; the interpreter prints what it prints with the analysis off, a built program the same on four threads forced and on one.
- 250 random programs of loops over `range(len(S))` (720 loops taken; `S` a list, a range, texts, floats, lists of lists, the program's own list by another name; bodies that write `S[i]`, append to `S`, pop from it): interpreter on one thread, forced on four and with defaults the same; one thread the same as the previous main; built the same as the interpreter.
- AddressSanitizer on built programs whose list shrinks or changes under the loop, with every site forced.
