# Ahsare 0.4, nineteenth round: more of a program as machine code

> **Türkçe özet:** On sekizinci tur yorumlayıcıya kendi makine kodunu üretmeyi öğretti; bu tur o makine kodunun kapsamadığı yerleri kapatıyor.
> - **Kayıt değiştiren çağrılar.** `move(ps[i])` gibi bir çağrı, listedeki kaydı işleve verir, işlev onu değiştirir, kayıt yerine döner. Bu çağrı şimdiye kadar her seferinde yorumlayıcıya geri dönüyordu; artık çağıran döngü de, çağrı da, kaydın gidip gelmesi de makine kodu. 2000 kaydı 300 kez değiştiren `records` programı 48 ms yerine 19 ms sürüyor (2,6 kat; Python 79 ms).
> - **Düz sayı listeleri.** Yalnız tam sayı, yalnız ondalık sayı ya da yalnız doğru/yanlış tutan bir liste artık elemanlarını 40 baytlık kutularda değil, düz sayı olarak tutar: eleman başına 8 bayt (doğru/yanlış için 1 bayt). Dilde görünen hiçbir şey değişmez; liste başka türden bir değer alınca kendiliğinden eski biçime döner. Üç milyon elemanlı asal sayı eleği (`sieve`) 284 ms yerine 31 ms sürüyor (9 kat; Python 768 ms) ve 235 MB yerine 12 MB bellek kullanıyor.
> - **Liste doldurma ve tablolar.** `xs.push(v)`, `grid[i][k] = v` ve `dp[i - 1][k]` gibi okumalar da artık makine kodu; önceden her biri ağaç yorumlayıcısına gidiyordu. İki milyon eleman ekleyen program 357 ms yerine 38 ms (Python 368 ms), en uzun ortak alt diziyi tabloyla bulan program 594 ms yerine 48 ms (Python 703 ms), ızgara dolduran program 512 ms yerine 32 ms sürüyor (Python 367 ms; bu programda Ahsare Python'dan yavaştı).
> - **Çıktı aynı.** Makine kodu yalnız düz durumu kendisi bitirir: liste başka bir adla paylaşılmıyorsa, konum listede varsa ve işlev olağan biçimde dönüyorsa. Başka her durumda (işlev hata verdi, listeyi değiştirdi, parametresine yeni değer verdi) işi yorumlayıcının kendi kodu bitirir; hata iletileri ve raporu ondan gelir.
> - **Sınama.** Makine kodu kapalı ve açık: 3100 rastgele "ödünç veren çağrı" programı, depodaki 93 program, 799 rastgele ve 3703 sınır programı; hiçbirinde fark yok. Liste adımında eski sürümle yeni sürüm 10.800 programda (4000'i yalnız liste işleyen rastgele program), yeni sürümün makine kodu kapalı ve açık hali 7600 programda karşılaştırıldı; hiçbirinde fark yok.

Not released yet: in `main` after 0.4.0-alpha.8.

## Lending calls

A function changes the list, map or record it is given (fifth round). When the argument is an item of a list, `move(ps[i])`, the item is *lent*: it moves out of the list into the function's last parameter, the function runs, and the item moves back. `vm.rs` has an instruction for that shape (`Op::CallMove`), and the eighteenth round left it to the interpreter: machine code handed every such call back, so a loop made of them was not worth translating at all, and `records` got 1.4 times faster where the number loops got 3.5 to 7 times.

Now the call is machine code from end to end:

1. **Before the call**, all tests first: the name still holds a list, nobody else shares it (a shared list would have to be copied first, which `vm.rs` does), the position is one the list has, and the places the item and the answer go to hold nothing that would have to be freed. If one fails, the frame is untouched and the instruction is the interpreter's.
2. The item's 40 bytes move into the last argument, the list keeps an empty place, and the function's machine code is called with a third way of entering it, *lent*: when it returns, its frame is empty except for the lent parameter.
3. **After the call** the name is looked at again, because the function may have changed what it holds: still a list, still unshared, still that long, the place still empty. Then the item moves back and the answer goes into its place.
4. Anything else is finished by `ahs_lend_exit` in `vmjit.rs`, which does what the interpreter's own loop does at the end of a lending call, with the interpreter's functions (`lent_back`, `vm_give_back`): the function did not simply return (an error, a guess that did not hold, a statement the list has to run), or the item cannot go back in place. An error is raised there, at the calling instruction, as before.

A function that gives its lent parameter a new value (`p = P(0, 0)`) keeps the caller's item somewhere else in its frame; calls of such a function, and calls whose index is not a literal, a name of the body or a value computed for the call, stay with the interpreter. The cost rule of the eighteenth round now counts a lending call as a call, not as a hand-over, so the loop around it is translated too.

## Lists of plain numbers

A list item was a whole `Value`, 40 bytes, whatever it held. `sieve` builds a list of three million Bools and walks it; after the eighteenth round nearly all of its time was that list (120 MB written once to build it, read once per pass), and a built program was no better off.

A list now holds its items in one of four forms (`list.rs`): whole values, or plain `i64`, `f64` or `bool` when every item is an Int, a Float or a Bool. `Value::List` holds a `List`, which is a shared pointer to that.

- **The form is chosen where the list is made**, by one look at the items: a literal, a comprehension, a range, `xs * n`, `a + b`, a slice, `sorted`, `reversed` and the rest all go through the same builder. An empty list has no form yet and takes the form of its first item.
- **A value of another kind turns the list into whole values, once.** `xs.push("a")` or `xs[0] = 1.5` on a list of Ints rewrites the items as whole values (one pass) and goes on; the list does not turn back. A place inside an item (`rows[i].name = ..`, `rows[i][k] = ..`) can only exist in a list of whole values; `xs[i] += n` on a list of numbers is done in place.
- **Nothing in the language shows the form.** Printing, `==` (an Int is still not a Float, a NaN still not itself, two empty lists equal), sorting and its errors, sharing (`ys = xs` shares, the first change copies), every error text: all as before. The unit tests of `list.rs` run random operations on a list and on a plain `Vec<Value>` and compare after every step.
- **The interpreter's instructions** read and store such an item without making a `Value` of it (`Index`, `Index2`, `IndexSet`, `for x in xs`); `xs[i] += n` got the same quick path a name had.
- **Machine code** guesses the form at each place a list is read, stored into or walked, the way it guesses Int or Float for a name, and tests one byte before it trusts the guess: a list of plain numbers is read with one load, a list of whole values as before, and when the form is not the guessed one the instruction is the interpreter's. A lending call asks for whole values (it lends records and lists).

Three smaller things came with it: a comprehension over a range (`[f(i) for i in 0..n]`) counts instead of building the list `0..n` first; `[] * n` answers at once (it made `n` empty passes, so `[] * 9223372036854775807` never finished); and sorting a list of Ints or Floats compares numbers, not `Value`s.

**For Rust code that embeds the crate:** `Value::List(Arc<Vec<Value>>)` became `Value::List(List)`. `List::new(vec)`, `list.len()`, `list.get(i)`, `list.iter()` (items by value), `list.to_vec()` and `list.view()` are public; `Value::list(vec)` is unchanged.

## Filling a list, reading and writing a table

Three shapes that ordinary programs are made of were still statements of the tree walker, so machine code handed each one over and a loop made of them was not translated at all: `xs.push(v)`, `grid[i][k] = v`, and a read with a worked-out index, `dp[i - 1][k]`. A loop that only filled a list ran at CPython's speed, and one that filled a table ran behind it.

- **`Push`**: `name.push(v)` and `name.append(v)` on a name. The argument is worked out first, then the name is looked at, as before. A list with room takes the item in place; a name that holds no list, a list that is full (the limit of ten million items) and everything else go to the method's own code (`vm_push`), which gives the tree walker's errors.
- **`IndexSet2`**: `name[i][k] = v` and `name[i][k] op= v`. The value, then `k`, then `i` are worked out in the tree walker's order, and only then is the place looked at. A list of lists with a row at `i` and a position `k` in it is stored into in place; every other case (a row that is no list, a map inside, a negative index, a position outside) is walked by the tree walker's own `mutate_place` with the values already worked out (`vm_index_set2`).
- **`RowChk`** in front of `Index2`: the eighth round's `Index2` reads `a[i][k]` without a copy of the row, for names and literals as indexes. With a worked-out index the order matters: the row `a[i]` is read, and may fail, *before* `k` is worked out, and `k` may fail too. So the list first works out `i`, asks with `RowChk` whether the row is there (a question that changes nothing), works out `k`, and reads the item; without the row it runs the general instructions in the old order. Only indexes that change nothing are taken (names, literals and operators on them).
- **Machine code** for all four. `Push` writes into the room a list of plain numbers has and adds one to its length; when the room is used up the instruction is the interpreter's, which makes room (twenty-odd times for two million items). The table instructions test both lists (nobody shares them, both positions inside) before the store.

## Measurements

Median wall time of fifteen runs, one after another on the same Linux x86-64 machine (4 cores), release builds made on that machine, CPython 3.13.18, `bench/loops/time.py` (`AHSARE_NATIVE=0`, so no C build takes part). "Before" is main at `29ede1d`. Every single time is in `bench/loops/lending-calls.json`.

| Program | Before | After | Python | Speed-up | After / Python |
| :--- | ---: | ---: | ---: | ---: | ---: |
| `records` | 48.3 ms | 18.7 ms | 79.1 ms | 2.6x | 0.24x |

The other ten programs have no lending call and did not move (each within 2 ms of its time on main, the day's spread between two runs of one build).

The lists step, measured the same way against main with the lending calls in (`df2445c`); every single time is in `bench/loops/plain-lists.json`:

| Program | Before | After | Python | Speed-up | After / Python |
| :--- | ---: | ---: | ---: | ---: | ---: |
| `bubble` | 18.8 ms | 18.1 ms | 243.7 ms | 1.04x | 0.07x |
| `calls` | 14.0 ms | 13.5 ms | 153.0 ms | 1.04x | 0.09x |
| `collatz` | 42.1 ms | 41.8 ms | 1100.6 ms | 1.01x | 0.04x |
| `fib` | 17.7 ms | 17.3 ms | 86.1 ms | 1.02x | 0.20x |
| `mandel` | 12.6 ms | 11.8 ms | 165.4 ms | 1.07x | 0.07x |
| `matmul` | 18.0 ms | 15.7 ms | 166.1 ms | 1.15x | 0.09x |
| `records` | 18.5 ms | 17.6 ms | 71.4 ms | 1.05x | 0.25x |
| `sieve` | 283.7 ms | 31.2 ms | 767.6 ms | 9.09x | 0.04x |
| `strings` | 83.1 ms | 82.4 ms | 116.3 ms | 1.01x | 0.71x |
| `sumloop` | 16.2 ms | 14.8 ms | 342.5 ms | 1.09x | 0.04x |
| `wordcount` | 76.7 ms | 78.1 ms | 109.7 ms | 0.98x | 0.71x |

Read plainly: `sieve` got nine times faster and is now ahead of the program clang builds from it (113 ms in the twelfth round's table); its peak memory went from 235 MB to 12 MB. `matmul` moved a little. The other nine are within the spread of two runs: their lists are small (`bubble` sorts 2000 numbers and was already machine code) or they have none. Of the six task programs of the earlier trials, the prime-number task went from 371 ms to 157 ms for its thirteen cases (Python 480 ms; it was the one task behind Python until the eighteenth round); the other five are within 8%.

**With machine code off** (`AHSARE_JIT=0`, and the browser build, which has none) `sieve` goes from 471 ms to 147 ms. The other ten programs run 1.4% to 2.5% more processor instructions than before, `bubble` 7% more (callgrind; every item read now looks at the list's form first), which is 0% to 12% in wall time on a day when two builds of one source differ by that much.

The last step, against main with the lists in (`f8898ee`), on three programs written for it (`bench/fill`, each with a Python twin; `python3 bench/loops/time.py --dir bench/fill OLD NEW 15`; every time is in `bench/fill/fill.json`):

| Program | What it does | Before | After | Python | Speed-up | After / Python |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: |
| `append` | three lists filled by `push`, 3000000 items | 357.2 ms | 37.7 ms | 367.9 ms | 9.5x | 0.10x |
| `grid` | 40 passes over two 200 x 200 grids, `grid[i][k] = ..`, `heat[i][k] += ..` | 512.0 ms | 32.0 ms | 367.3 ms | 16.0x | 0.09x |
| `table` | longest common subsequence of two lists of 1500 numbers, a 1501 x 1501 table | 593.9 ms | 48.2 ms | 702.7 ms | 12.3x | 0.07x |

Read plainly: these three were the common shapes the earlier rounds had not reached, and main was level with Python on two of them and 1.4 times behind it on `grid`. With machine code off the same instructions make them 2.5 to 2.9 times faster than main (the browser build gets that part). The eleven loop programs have none of these shapes in their hot loops and did not move (each within 4% on a noisy hour; `bench/fill/loops.json`).

## What was checked

- **The same output with machine code off, eager and usual** (`AHSARE_JIT=0` against `AHSARE_JIT_AT=1`, `2`, `7` and the default thresholds; exit status, stdout and stderr byte for byte): 3100 random programs made of lending calls (records, lists, numbers and mixed items; functions that change fields, push, give the parameter a new value, change the list the item came from, fail, return every kind of value, and lend on; positions inside and outside the list; shared lists; `try` around the call), the 93 programs of the repository, 799 random programs and 3703 edge programs of the earlier rounds: 0 different.
- `vmjit_tests.rs`: a ninth test, `lending_calls`.
- **Lists, old build against new build** (main `df2445c` against this round; each program with the usual machine code and with `AHSARE_JIT=0`; exit status, stdout and stderr byte for byte): 4000 random programs that work lists of numbers and Bools hard (every list operation, kinds that change on the way, shared lists, lists in lists, records and maps, functions that change a list, very large and very small numbers, NaN), the 93 programs of the repository, 1500 random programs and 1500 lending programs of the earlier generators, 3708 edge programs: 0 different. The first build differed on two edge programs, `[] * 2147483648`, which had become slow enough to pass the time limit; that is the `[] * n` change above.
- **Lists, machine code off against eager and usual** on the new build: 2000 of the list programs, 93 repository programs, 1000 lending, 800 random and 3708 edge programs: 0 different.
- The programs that reach the nesting limit (the three generators of the earlier rounds: 24432, 27516 and 14928 programs), old build against new build: 0 different.
- **After main moved on** (`27f0438`, the twentieth and twenty-first rounds) and was merged in: main against the merged build, 93 repository programs, the 110 Python-habit programs of `bench/habits`, 2500 list programs, 1000 random, 800 lending and 3708 edge programs; machine code off against eager and usual on the merged build, 93 repository, 1500 list and 3708 edge programs: 0 different.
- `list.rs`: five unit tests, one of them the random comparison with a `Vec<Value>`; `vmjit_tests.rs`: a tenth test, `lists_of_plain_numbers`.
- **The last step, old build against new build** (main `f8898ee` against this branch, usual machine code and `AHSARE_JIT=0`): 2500 random programs around tables (rows of every kind, rows that are no lists, index expressions that fail before or after the row is read, shared tables and rows, stores that change a row's kind, values that change the table while it is stored into, inside functions and `try`), 1000 around `push` (lists of every kind and names that hold none, shared lists, pushes inside functions, results used), 1500 list programs, 1000 random, 800 lending, 3708 edge programs, 93 repository programs and the 110 Python-habit programs: 0 different. **Machine code off against eager and usual**: 1500 table, 800 push, 1000 list, 600 lending, 3708 edge and 93 repository programs: 0 different. The nesting-limit programs, old against new: the three earlier generators (24432, 27516, 14928 programs) and a fourth for this step's shapes (16932 programs: `push`, `a[i][k] = v` and `a[i - 1][k]` at every depth around the limit): 0 different.
- `vmjit_tests.rs`: an eleventh test, `pushes_and_table_cells`.
- The crate's tests, clippy with warnings as errors, the browser build with `web/test.mjs` (it has no machine code and is unchanged), a build without the `jit` feature.

## What it does not do

- Lending a field (`grow(team.members)`), a map entry or more than one place in one call is still the tree walker's.
- `rec.items.push(v)`, `m[key].push(v)`, `grid[i][j][k] = v`, `pop`, `insert` and `sort` are still statements of the tree walker. A `push` of a text or a record is an instruction of the list, not machine code. A read `a[f(i)][k]` whose index calls a function goes the old way.
- Lists of text, of records and of lists are whole values as before. A list of Ints that once held another kind stays whole values.
- Programs built through clang (`ahsare build`) have their own lists in C and did not change; on `sieve` the interpreter is now ahead of them.
- With machine code off the interpreter pays a few instructions per item read for the form test (see the measurements).
