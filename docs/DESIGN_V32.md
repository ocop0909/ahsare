# Ahsare 0.4, thirty-second round: a sort proved whole

> **Türkçe özet:** `ahsare prove` bir sıralama fonksiyonunun sözünün yarısını kanıtlayabiliyordu: liste sıralı çıkıyor. Öteki yarısı, listenin aynı elemanları tuttuğu, yazılamıyordu bile; her elemanı 0 yapan bir "sıralama" da sıralı çıkar.
> - **Aynı elemanlar.** `xs.sorted == old(xs).sorted` (ya da sıralı kopya için `result.sorted == xs.sorted`) artık "aynı elemanlar, her biri aynı sayıda" diye okunuyor ve kanıtlanıyor: her değer iki listede de aynı kez sayılıyor. Sayım listeyi `xs[i] = v`, `push`, `pop()`, `sort()`, `reverse()`, `copy()` ve bir `if`'in iki yolunun birleştiği yer boyunca izliyor.
> - **Döngü kendiliğinden.** Listeyi yalnızca bir konuma yazarak değiştiren döngüde (yer değiştirmeler) "liste döngüden önceki elemanları tutuyor" bilgisi araç tarafından deneniyor ve her turda korunuyorsa döngü bilgisi oluyor. Bunun için satır yazılmıyor.
> - **Sonuç.** Eklemeli sıralama tam kanıtlanıyor: hem sıralı hem aynı elemanlarla. Kabarcık sıralamasının elemanları koruduğu kanıtlanıyor. Bir elemanın üstüne yazan "sıralama" bozan çağrısıyla FAILED çıkıyor (`loses([0, -1])`: liste `[0, 0]` oluyor).
> - **Çözücü.** Sıralamanın bir döngü adımı çözücüde 4 milyon iş adımı sürüyor ve bitmiyordu; şimdi 66 adımda bitiyor. Bir `or` içinde ilk okunan eleman artık `or`'un öbür yanında da biliniyor; sabit olan karşılaştırmalar baştan doğru ya da yanlış sayılıyor; "bu satır doğru değil" bilgisi iki seçeneğe bölünmüyor; büyük soru yetmediğinde aynı soru gereksiz ikili bilgiler olmadan küçültülerek soruluyor.
> - **Ölçülen.** Depodaki ve deneme dosyalarındaki programlarda 18 fonksiyon daha çok kanıtlanıyor, hiçbiri gerilemedi. İki tohumla 1.200 rastgele programda üç sınama geçti: 62 "aynı elemanlar" satırının 54'ü kanıtlandı, hiçbiri yanlış değil. 300 rastgele programda kanıtın süresi 13,3 sn yerine 15,1 sn.
> - **Eski bir kusur.** Rastgele sınama, ana kodda da olan bir kusuru buldu: `while` koşulundaki bir çağrının `requires` satırı, döngü girişinde tutmayan bir döngü satırına dayanarak kanıtlı sayılıyor ve program koşarken denetimi atlanabiliyordu (koşul, döngü satırları denetlenmeden önce çalışır). Artık döngü satırlarından biri kanıtlanmamışsa koşuldaki çağrılar denetimini koruyor.
> - **Sınır.** Kabarcık ve seçmeli sıralamanın sıralı çıktığı hâlâ kanıtlanmıyor; başka listeye `push` ile kurulan kopya (ters çevirme) "aynı elemanlar" diye kanıtlanmıyor; `old(...)` döngü satırında yazılamıyor.

Not released yet: in `main` after 0.4.0-alpha.9.

## Why

A sort says two things: the list ends in order, and it holds what it held. Since DESIGN_V23 `ahsare prove` reads the first (`xs == xs.sorted`). The second could not be said at all, so a function that writes 0 into every element was as "proved" a sort as a real one. Verifiers that handle sorts (Dafny's `multiset(a[..]) == multiset(old(a[..]))`, Why3's permutation predicates) all carry that second half; it is what makes "proved" mean anything for the most common thing a program does to a list.

There was a second gap: even the first half was not proved for an insertion sort. Its loop step took the solver four million work units on a question of forty facts, against a budget of 200,000.

## What changed

### "Same elements" (`prove.rs`)

`sorted(a) == sorted(b)` in a line (`a.sorted == b.sorted`, either list a name, `result` or `old(x)`) where the two sides are not the same name is read as a statement about every value: each value is counted as often in `a` as in `b`. It is a rule like the ones of DESIGN_V23, with a 0-or-1 name `q`:

- where it does not hold, a value made up for it is counted differently in the two lists;
- where it holds, the two counts are equal at every value counted in either list.

A count is an application `Count(list, v)` the solver knows only as "equal arguments, equal result". What gives it meaning is how each list was made from the one before (`Step`):

| made by | count |
| --- | --- |
| `xs[i] = e` | the old count, less 1 if the old element at `i` is `v`, plus 1 if `e` is `v` |
| `xs.push(e)` | the old count, plus 1 if `e` is `v` |
| `xs.pop()` | the old count, less 1 if the last element is `v` |
| `xs.sort()`, `xs.reverse()` | the old count |
| `xs.copy()` | the same list (as a value it is the same list) |

"1 if the element is `v`" is a 0-or-1 name tied to the element by two facts. When a count is asked of a list made by a step, the count of the list before it is asked too, back to where the list came from (at most 12 steps). A swap through a temporary is two stores, and the counts add up to the old one without anything special about swaps.

Where the paths of an `if` meet, a list that differs between them was a fresh list of the right length: what each path knew of its elements was lost. It now carries a 0-or-1-or-more name that says which path it came from, and both its elements and its counts are those of that path's list. This helps every statement about elements, not only counts: `ensures all([v >= 0 for v in xs])` after `if flag: xs[0] = xs[0] + 1` is now proved.

### The loop keeps its elements, found (`same_kept`)

`old(x)` is not allowed in a loop line, and a loop line about "the elements the list had before the loop" has no way to name that list. So it is not asked for: for a loop that changes a list only by storing at an index (no assignment to the name, no `push`, no method that changes it, no call that is given it), the prover tries "the list holds the elements it had before the loop" as a loop fact. It assumes it at the head of a pass, runs the body quietly, and asks at every end of the pass; what is not kept is dropped and the rest tried again, as with the other found facts (at most three rounds, at most two lists, nested loops one level deep). What the trial passes made up is thrown away. A fact that is kept everywhere holds at the head of every pass by induction, from the loop's entry, where the two lists are the same list.

### The solver's part (`prove.rs`, `prove_solver.rs`)

The insertion sort's loop steps were too large for the solver, and finding out why gave four changes that help every proof about elements:

1. **Facts true on every path leave the guard.** Inside `a or b`, `b` is read with `not a` assumed, and everything it adds to the path is kept only under that guard. That included facts that hold on every path: that a list read twice at one position gives one element, that a rule holds at a position. The application stayed known, so a second read outside the `or` found it and added nothing, and the rule instance it needed existed only "where `a` is false". These facts now wait until the outermost guard closes and are then kept for every path (an instance keeps its "if the rule holds" then, since inside the guard the rule may have been assumed only there).
2. **Constant atoms are settled when `and` and `or` are built.** "The positions differ by 1, or the elements are equal" was an `or` the solver had to open; `1 != 0` is now `true` and the fact disappears. On the question above this took 250 `or`s to 136.
3. **`q != 1` on a 0-or-1 name is `q <= 0`.** A `!=` is a choice of two for the solver, one side of which (`q >= 2`) is impossible. Questions about rules are full of "the rule does not hold"; the solver now rewrites them where the facts themselves bound the name to 0 and 1.
4. **A question too large for its budget is asked again, smaller.** A contradiction among some of the facts is one among all of them, so leaving facts out is always safe for a proof. When the whole question runs out of work, it is asked without the "equal positions, equal elements" facts between every two reads of a list (the frames of stores and the rules spelled out say what elements are) and without what is said at the position made up for a statement the path assumes to hold (that position stands for nothing). If that is not enough, it is asked once more with the pair facts that touch a position made up for the goal: a position the goal speaks of can be one the program read (`k + 1` and `j + 1`), and only a pair fact says their elements are then the same. This last question may take up to 2,000,000 units (`PAIR_QUERY_BUDGET`). The facts are tagged when made, so this costs nothing to sort out. A store's frame now also says "at the place of the change, the element is what was written", so the smaller question still sees it.

On the insertion sort's hardest loop step the whole question did not finish in 30,000,000 units; the smallest one is answered in about 1,500,000. A function may now spend 4,000,000 units in all (`UNIT_BUDGET`, was 1,500,000), which the full insertion sort needs. The whole question is still asked first, with the old budget, so a line that is false costs what it did: its counterexample comes from the whole question.

## Measured

- **Programs that changed result** (`ahsare prove --json` on every `.ahs` under `examples/` and `bench/` and on this round's own trial files, main `2cfaa6f` against this branch): 18 functions proved more, none fewer. Among them the insertion sort (5 of 7 lines proved, now all 8 with the "same elements" line), the bubble sort's "same elements", the conditional swap, the sorted copy.
- **Random programs** (`prove_fuzz_tests.rs`, which now also writes swaps, `sort()`, `push(pop())` and "same elements" guesses): seeds 9909 and 10010 on the final code (and 9707 before the fix below), 600 programs each, all three tests passed. Seeds 9909 and 10010: 26 and 36 "same elements" lines written, 22 and 32 proved, none of the proved ones broken by any of 400 calls per function; 191 lines about every element proved; 2,314 runs gave the same output with and without the checks of proved lines; 2,057 faults planted and told truthfully.
- **Time:** on 300 random programs (seed 9808) proving took 15.1 s against 13.3 s on main. The test as a whole takes longer (67 s against 14 s) because more functions now have proved lines, and each of those is run 400 times with wild inputs. On the repository's examples `prove` took the same time; the trial file with the insertion and selection sorts went from 1.6 s to 3.0 s, most of it spent on the selection sort, which stays open.
- `cargo test -p ahsare-lang --release`: 448 passed, seven of them new (`v32_tests.rs`).

## An older fault, closed

With the new statements in the generator, the default seed of the second random test (`leaving_out_proved_checks_changes_nothing`) found a program whose run changed when the checks of proved lines were left out. It fails the same way on main `f5905a8`. The function had `while k < need(x) and k < 7:` with a loop line that does not hold where the loop starts. The prover reads a `while` condition at a head where the loop lines are assumed, so the call `need(x)` was "proved" to meet `requires x >= 2`, and since every call of `need` was proved, that `requires` line lost its check. But a program runs the condition before it checks the loop lines (at the start of a pass, or where the loop ends), so the call ran with `x = -3`. Now, where a loop line of a unit is not proved (`InvEntry` or `InvKept`), the calls on that loop's line count as not proved for the purpose of leaving a check out (`proved_lines`). Everything else stays: the loop line itself is checked, and it is checked before any statement of the body or any line after the loop runs. A test covers it (`a_call_in_a_while_condition_keeps_its_check_behind_an_unproved_loop_line`).

## Limits

- The order of a bubble sort or a selection sort is still not proved: their loop lines nest one statement about every element inside another (`all([all([xs[a] <= xs[b] ...])])`), and such questions are too large.
- A copy built by pushing elements of another list (a reversed copy) is not proved to hold the same elements: that needs a loop line about the part of the source already passed, and there is no way to say "the elements of `xs[i..]`" yet.
- `old(x)` is allowed only in `ensures` lines, so a loop line cannot speak of the elements at entry; the found fact covers the loops that only store.
- Counts are exact for lists of whole numbers. Elements the prover follows only by name (texts, records) are counted by name: where it cannot tell whether two such elements are equal, a "same elements" line about them stays open.
