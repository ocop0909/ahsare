# Ahsare 0.4, nineteenth round: more of a program as machine code

> **Türkçe özet:** On sekizinci tur yorumlayıcıya kendi makine kodunu üretmeyi öğretti; bu tur o makine kodunun kapsamadığı yerleri kapatıyor.
> - **Kayıt değiştiren çağrılar.** `move(ps[i])` gibi bir çağrı, listedeki kaydı işleve verir, işlev onu değiştirir, kayıt yerine döner. Bu çağrı şimdiye kadar her seferinde yorumlayıcıya geri dönüyordu; artık çağıran döngü de, çağrı da, kaydın gidip gelmesi de makine kodu. 2000 kaydı 300 kez değiştiren `records` programı 48 ms yerine 19 ms sürüyor (2,6 kat; Python 79 ms).
> - **Çıktı aynı.** Makine kodu yalnız düz durumu kendisi bitirir: liste başka bir adla paylaşılmıyorsa, konum listede varsa ve işlev olağan biçimde dönüyorsa. Başka her durumda (işlev hata verdi, listeyi değiştirdi, parametresine yeni değer verdi) işi yorumlayıcının kendi kodu bitirir; hata iletileri ve raporu ondan gelir.
> - **Sınama.** Makine kodu kapalı ve açık: 3100 rastgele "ödünç veren çağrı" programı, depodaki 93 program, 799 rastgele ve 3703 sınır programı; hiçbirinde fark yok.

Not released yet: in `main` after 0.4.0-alpha.8.

## Lending calls

A function changes the list, map or record it is given (fifth round). When the argument is an item of a list, `move(ps[i])`, the item is *lent*: it moves out of the list into the function's last parameter, the function runs, and the item moves back. `vm.rs` has an instruction for that shape (`Op::CallMove`), and the eighteenth round left it to the interpreter: machine code handed every such call back, so a loop made of them was not worth translating at all, and `records` got 1.4 times faster where the number loops got 3.5 to 7 times.

Now the call is machine code from end to end:

1. **Before the call**, all tests first: the name still holds a list, nobody else shares it (a shared list would have to be copied first, which `vm.rs` does), the position is one the list has, and the places the item and the answer go to hold nothing that would have to be freed. If one fails, the frame is untouched and the instruction is the interpreter's.
2. The item's 40 bytes move into the last argument, the list keeps an empty place, and the function's machine code is called with a third way of entering it, *lent*: when it returns, its frame is empty except for the lent parameter.
3. **After the call** the name is looked at again, because the function may have changed what it holds: still a list, still unshared, still that long, the place still empty. Then the item moves back and the answer goes into its place.
4. Anything else is finished by `ahs_lend_exit` in `vmjit.rs`, which does what the interpreter's own loop does at the end of a lending call, with the interpreter's functions (`lent_back`, `vm_give_back`): the function did not simply return (an error, a guess that did not hold, a statement the list has to run), or the item cannot go back in place. An error is raised there, at the calling instruction, as before.

A function that gives its lent parameter a new value (`p = P(0, 0)`) keeps the caller's item somewhere else in its frame; calls of such a function, and calls whose index is not a literal, a name of the body or a value computed for the call, stay with the interpreter. The cost rule of the eighteenth round now counts a lending call as a call, not as a hand-over, so the loop around it is translated too.

## Measurements

Median wall time of fifteen runs, one after another on the same Linux x86-64 machine (4 cores), release builds made on that machine, CPython 3.13.18, `bench/loops/time.py` (`AHSARE_NATIVE=0`, so no C build takes part). "Before" is main at `29ede1d`. Every single time is in `bench/loops/lending-calls.json`.

| Program | Before | After | Python | Speed-up | After / Python |
| :--- | ---: | ---: | ---: | ---: | ---: |
| `records` | 48.3 ms | 18.7 ms | 79.1 ms | 2.6x | 0.24x |

The other ten programs have no lending call and did not move (each within 2 ms of its time on main, the day's spread between two runs of one build).

## What was checked

- **The same output with machine code off, eager and usual** (`AHSARE_JIT=0` against `AHSARE_JIT_AT=1`, `2`, `7` and the default thresholds; exit status, stdout and stderr byte for byte): 3100 random programs made of lending calls (records, lists, numbers and mixed items; functions that change fields, push, give the parameter a new value, change the list the item came from, fail, return every kind of value, and lend on; positions inside and outside the list; shared lists; `try` around the call), the 93 programs of the repository, 799 random programs and 3703 edge programs of the earlier rounds: 0 different.
- `vmjit_tests.rs`: a ninth test, `lending_calls`.
- The crate's tests, clippy with warnings as errors, the browser build with `web/test.mjs` (it has no machine code and is unchanged), a build without the `jit` feature.

## What it does not do

- Lending a field (`grow(team.members)`), a map entry or more than one place in one call is still the tree walker's.
