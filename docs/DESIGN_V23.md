# Ahsare 0.4, twenty-third round: lines about every element

> **Türkçe özet:** `ahsare prove` şimdiye kadar bir listenin boyunu ve tek tek okunan elemanlarını izliyordu; "listenin her elemanı için" diye başlayan bir cümleyi kanıtlayamıyordu. Bu yüzden ikili arama için "liste sıralı" ve "bulamadıysam listede yok" yazılamıyor, yazılsa da her çağrıda bütün liste baştan sona denetleniyordu. Bu tur o boşluğu kapatıyor.
> - **Yeni yazım yok.** Dilin zaten bildiği biçimler, koşul ve döngü satırlarında artık "her eleman için" diye okunuyor: `all([x != target for x in xs])`, `all([xs[j] < target for j in 0..lo])`, `xs == xs.sorted` ve "en az bir eleman" için `any([x == 7 for x in xs])`. Program koşarken eskisi gibi hesaplanırlar; `prove` onları kanıtlar.
> - **İkili arama baştan sona kanıtlanıyor:** girdi sıralıysa, dönen yer hedefi tutar, -1 döndüyse hedef listenin hiçbir yerinde yoktur. Yanlış yazılan satır için yine onu bozan çağrı gelir (`first([0, 1])`).
> - **Liste kuran ve değiştiren döngüler de:** her elemanı sıfırlayan, bir listeyi aynı değerle dolduran, sıralı bir liste kuran (`out.push(...)` sırayı bozmuyor) işlevler; en büyük elemanı bulan, listenin sıralı olup olmadığını söyleyen, ilk uygun yeri bulan işlevler.
> - **Kanıtlanan satırın bedeli yok.** 200.000 elemanlı sıralı listede 200.000 arama yapan program, bütün satırlarıyla 0,04 saniyede bitiyor, satırsız haliyle aynı sürede (ilk koşuda kanıt için 0,04 saniye daha; kanıt sonra hatırlanıyor). Önceki sürümde aynı satırlar her çağrıda listeyi baştan sona denetlediği için 2.000 elemanlı hali bile 1,7 saniye sürüyordu.
> - **`--faults` daha çok şey fark ediyor.** İkili aramaya ekilen 9 hatadan 7'sini artık bir satır fark ediyor (bu satırlar olmadan 5); kalan ikisinden biri aynı işlevi veriyor, öbürü eşit elemanlar arasında başka bir yeri döndürüyor.
> - **Sınama.** Rastgele üretilen 1.000 programda (her eleman satırlarının türlü biçimleri, liste kuran döngüler, bilerek yanlış ve okunamayan satırlar dahil) 771 böyle satır yazıldı, 288'i kanıtlandı; kanıtlanan 403 işlev uç değerlerle koşturuldu, tek satır bozulmadı. 3.867 koşuda program bütün denetimlerle ve kanıtlananlar çıkarılmış halde aynı çıktıyı verdi. Önceden çalışan programların hiçbiri değişmedi (93 depo, 2.000 rastgele, 7.104 "sözcükler ad olarak" programı).
> - **Sınır.** Tam sayı listeleri için. `for x in xs` ile gezen bir arama döngüsüne "buraya kadar geçenlerin hiçbiri değildi" satırı yazılamıyor (kaçıncı elemanda olunduğunun adı yok); sayaçlı döngü (`for i in 0..len(xs)`) yazmak gerekiyor. Listenin aynı elemanları taşıdığı (karıştırma, sıralama sonucu) söylenemiyor.
> - **Fikir bizim değil.** "Her eleman" cümlesini, listenin okunduğu yerlerde tek tek açarak karar vermek Bradley, Manna ve Sipma'nın dizi özellikleri çalışmasından (2006) ve Simplify'ın tetikleyicilerinden biliniyor; Dafny gibi kanıt dilleri aynı işi bir SMT çözücüye bırakıyor. Buradaki fark: çözücü yine `ahsare` dosyasının içinde, yeni bir yazım yok ve kanıtlanan satır koşarken hiç hesaplanmıyor.

First released in 0.4.0-alpha.9.

## Why

Round fifteen ([DESIGN_V15.md](DESIGN_V15.md)) gave `ahsare prove`, round twenty ([DESIGN_V20.md](DESIGN_V20.md)) the faults that show when proved lines say too little. Both notes end with the same gap: a line could not speak of all elements of a list. That is where the lines of real functions live:

- a binary search is right only for a sorted list, and its answer `-1` means "nowhere in the list";
- a function that clears, fills or builds a list promises something about each element;
- with `--faults`, a search whose lines only bound the result lets most planted faults through.

The language could already *say* these things, as ordinary expressions that are computed when the program runs: `all([x != target for x in xs])`, `xs == xs.sorted`. `prove` read them as unknown values, so the lines stayed open, and a line that stays open is checked on every call: one walk over the whole list per call, and per pass for a loop line. A binary search with honest lines was slower than a linear one.

## What is read now

No new syntax. In a `requires`, `ensures` or `invariant` line, these forms are read as statements about every element:

| Form | Read as |
| --- | --- |
| `all([cond for x in xs])` | `cond` holds for every element `x` of `xs` |
| `all([cond for j in a..b])` | `cond` holds for every whole number `j` from `a` up to, not including, `b` |
| `any([cond for x in xs])`, `any([cond for j in a..b])` | `cond` holds for at least one of them (read as "not every one fails `cond`") |
| `xs == xs.sorted` (either way round) | the elements of `xs` are in ascending order |

`cond` may read literals, names, `+ - *`, comparisons, `and` / `or` / `not`, `a if c else b`, `xs[index]`, `len(xs)`, `abs`, `min`, `max` and another `all([...])`. With `not` in front, or on one side of `==`, the statement is used both ways: `ensures result == all([x > 0 for x in xs])` says what `true` means and what `false` means. Anything else in the body (a call of a function of the program, text, a Float) leaves the line open, as before.

```text
fn bsearch(xs: List[Int], target: Int) -> Int:
    requires xs == xs.sorted
    ensures result >= -1 and result < len(xs)
    ensures result == -1 or xs[result] == target
    ensures result != -1 or all([x != target for x in xs])
    lo = 0
    hi = len(xs)
    while lo < hi:
        invariant all([xs[j] < target for j in 0..lo])
        invariant all([xs[j] > target for j in hi..len(xs)])
        mid = (lo + hi) / 2
        if xs[mid] == target:
            return mid
        elif xs[mid] < target:
            lo = mid + 1
        else:
            hi = mid
    return -1
```

```text
$ ahsare prove bsearch.ahs
function  proved  bsearch: for every List[Int] xs; Int target that meets `requires`
                  ensures result >= -1 and result < len(xs)  (line 3)
                  ensures result == -1 or xs[result] == target  (line 4)
                  ensures result != -1 or all([x != target for x in xs])  (line 5)
                  invariant all([xs[j] < target for j in 0..lo])  (line 9)
                  invariant all([xs[j] > target for j in hi..len(xs)])  (line 10)
                  no such input stops it with an error
1 proved, 0 failed, 0 open
```

Take the `requires` line away and the answer is a call: an unsorted list with the target where the search does not look. A caller that passes a list it built is proved to meet the line when the builder says so:

```text
fn evens(n: Int) -> List[Int]:
    requires n >= 0 and n <= 1000000
    ensures result == result.sorted
    out = []
    for i in 0..n:
        invariant all([out[j] == 2 * j for j in 0..len(out)])
        out.push(2 * i)
    return out
```

More that is proved as written (all in the tests of this round): `index_of` with "not found means nowhere", `has` (`ensures result == any([x == t for x in xs])`), a search that needs no bound check because `requires any([x == 7 for x in xs])` says the element is there, `all_positive` (`ensures result == all([x > 0 for x in xs])`), `largest` (`ensures all([x <= result for x in xs])`), `is_sorted` (`ensures result == (xs == xs.sorted)`), a lower bound (`all([xs[j] < t for j in 0..result])` and `all([xs[j] >= t for j in result..len(xs)])`), `zero_all` and `fill`, a loop that keeps `out == out.sorted` while it pushes, and `xs.pop()` from a list every element of which is known not to be 3.

### A line that cannot be read is not proved

A line is also a piece of program: it runs, and it can stop. `all([xs[j] <= xs[j + 1] for j in 0..len(xs)])` reads one past the end for the last `j`; `all([x * x >= 0 for x in xs])` can leave 64 bits. `prove` proves a line only when it also shows that every position the line speaks of can be read, so the first is reported as `FAILED` with the list that stops it (`unreadable([0])`) and the second stays open.

## A proved line costs nothing

As since round fifteen, `ahsare run` and `ahsare build` leave out the check of every proved line. For these lines that is the whole difference between usable and not, because each check is a walk over the list. The program below searches a sorted list of 200,000 elements 200,000 times; `bsearch` and `evens` are the functions above.

```text
xs = evens(200000)
found = 0
for t in 0..200000:
    if bsearch(xs, t) >= 0:
        found += 1
print(found)
```

| | time |
| --- | --- |
| this round, all lines in place (all proved, none checked) | 0.04 s |
| the same with `--no-contracts` | 0.04 s |
| before this round, 2,000 elements and 2,000 searches (lines checked on every call and pass) | 1.7 s |

Interpreter (`AHSARE_NATIVE=0`), one machine, own builds, best of five runs. The first run of a program takes 0.04 s more: the proof, which is remembered for the same source text. Before this round the full-size program was out of reach: the checks grow with the square of the list.

## `--faults` on a search

```text
$ ahsare prove bsearch.ahs --faults
                  faults: 7 of 9 planted faults are noticed by a line; these are not:
                    line 11, `2` became `3`: then bsearch([1, 1], 1) returns 0, not 1
                    line 14, `<` became `<=`: no call tried gives another result
```

Without the three lines about every element the same search notices 5 of 9. Of the two left, one gives the same function and the other returns another position of an equal element, which the lines allow on purpose.

## A test run counts the steps of a comprehension

`ahsare test` and the test calls of `ahsare prove` give every call a budget of steps. A comprehension counted as one step however long its list was, so an open line such as `invariant all([out[j] != 4 for j in 0..len(out)])` in a function that takes `n <= 1000000` could keep one test call busy for minutes. Each element a comprehension looks at is now a step in those runs. Ordinary runs do not count steps and are not changed.

## How it is built

`prove` stays one decision procedure for linear whole-number facts (round fifteen). A statement about every element is not such a fact, so it is never handed to the solver as it is. It becomes a 0-or-1 name `q` and a *rule*:

- **Where it is false, some position shows it.** A position `k` is made up, and the path learns `q == 1 or (k is in the range and cond does not hold at k)`. For a sorted list the made-up thing is a pair of neighbours the wrong way round.
- **Where it is true, it is spelled out where the list is read.** The rule watches the lists its body reads. Each time the path reads `xs[t]` (in the program or in another line), the path learns `q != 1 or t is outside the range or cond holds at t`; for `xs[j + c]` in the body the position is shifted by `c`. A sorted list gets `xs[t1] <= xs[t2]` for the pairs of positions read. The positions other rules made up count as reads, which is how one statement about every element proves another.
- **Lists made from lists.** `xs[i] = v`, `push` and `pop` give a new list that equals the old one everywhere but at one position. That fact is added at each read, so what was known of every element of the old list reaches the new one.
- **Reading is part of it.** The body is read at a position in a mode that collects what reading needs (indexes inside the list, numbers inside 64 bits) and assumes nothing. A second name says "the line can be read everywhere" unless that is shown where the rule is made.

Spelling a statement out only at the positions that occur is the idea of the array property fragment of Bradley, Manna and Sipma, where it is enough to decide such statements. Here it is bounded (below), so a proof can be missed; nothing wrong can be proved, because every instance is a true consequence of the statement. A statement the path has assumed to be false leaves its made-up position behind as a position that is really there, and later statements are spelled out at it: that is how "some element is 7" survives a pass of a loop.

The solver needed to get better at formulas that are mostly choices. It now picks its next case split from a candidate answer: only an `or` that the current answer fails is opened, the ones nearest to the question first; a failed `!=` becomes the two-way choice it is; and a look ahead drops alternatives that the constraints next to them rule out.

Two smaller things came out of the examples. An empty list that a loop only pushes whole numbers to (`out = []`, then `out.push(2 * i)` in a `for i in ..` loop) is a list of whole numbers from the start, so lines about its elements can be read. And found loop facts are placed before the written lines at a loop head, so a written line can lean on them.

Limits of the machinery: at most 48 rules and 160 spelled-out positions per path; past that the line stays open.

## What was checked

- **The new tests** (`v23_tests.rs`, eleven): the programs of this note, nine functions whose lines look right and are not (two names for one list, a call that changes the list, a list that grows while it is walked, a line that reads past the end or from the end, a list that also gets a text), the run of the 20,000 by 20,000 search with the checks left out, and the step count.
- **Random programs, three tests** (the generator of round fifteen, now writing lines about every element and about some element in many forms, right, wrong and unreadable, and lists built by a loop): 1,000 programs. 771 such lines were written and 288 proved; the 403 proved functions were called with made-up input including the edges, and no proved line broke and no "free of errors" claim failed. In 3,867 runs the program gave the same output with every check and with the proved ones left out. 2,986 faults were planted and what the report said of each was confirmed by running.
- **Old against new**, interpreter of `main` before this round against this round: 93 programs of the repository, 2,000 random programs and 7,104 programs that use the contract words as names: none differs (one random program runs out of memory in both and names another byte count).
- The crate's tests (395), the command's test files one at a time, the browser build with its checks, lint and format.

## What it does not do

- Lists of whole numbers only. A line about every element of a list of text, Floats or records stays open (and is checked when the program runs).
- A `for x in xs` loop has no name for "how far it is", so "none of the elements passed was the target" cannot be written as a line there. Since the step below, it is found for a loop that leaves on `if cond:`; any other such loop needs a counter (`for i in 0..len(xs)`) and `invariant all([xs[j] != target for j in 0..i])`.
- It cannot say that a list holds the same elements as before (the result of a sort or a shuffle is a rearrangement of its input). `xs == xs.sorted` says the order, not the content.
- Nested statements (`all([all([..]) ..])`) are read, and proofs that need them are often missed.

## Not done

- Rearrangement ("same elements"), which a proved sort needs.
- The example line written back by `--faults` itself, a measure found by itself, faults in text and Float code (from round twenty, still open).

## Added after this round: a walk that leaves early

The search people write most is not the one with a counter:

```text
fn contains(xs: List[Int], t: Int) -> Bool:
    ensures result == any([x == t for x in xs])
    for x in xs:
        if x == t:
            return true
    return false
```

It is now proved as written. For a `for x in xs` loop, the condition of every `if` that returns or breaks becomes a candidate fact: "none of the elements passed met it", a rule over the positions from 0 up to the hidden count of elements passed (the same rule as for a written line, made by `rule_over`). Like every found fact it must hold when the loop is reached (nothing passed yet) and be kept by every pass that goes on; a pass that skips the test with `continue`, or a condition that reads a name the loop changes, drops it. Where the loop ends without leaving early, the count is the length, so the fact speaks of every element. Proved this way: `contains`, `all_small` (`result == all([x <= cap for x in xs])`), a search that counts its own position (`first_neg`), a flag set before a `break`. A walk that breaks and returns `false` anyway gets its counterexample as before.

Checked: lang tests 400 (two new), the random generator writes such walks (with `continue`, `return` and `break`), seed 9202, 600 programs: 255 proved functions none broken, 508 lines about every element written and 187 proved, 2,320 runs the same with and without the proved checks.

## Added after this round: a `while` loop that ends without a `decreases` line

```text
$ ahsare prove bsearch.ahs
                  the `while` loop on line 6 ends: `hi - lo` is 0 or more and smaller after every pass
```

A `while` loop with no `decreases` line gets its amount read off its condition, as Dafny guesses the measure of a loop from its guard: for each part of an `and`, `hi - lo` for `lo < hi`, `hi - lo + 1` for `lo <= hi` (`n >= 10` gives `n - 9`), both differences for `!=` (`b != 0` gives `b`), `len(xs)` for `len(xs) > 0`. The first that is 0 or more where a pass starts and smaller where every pass that goes on ends is reported; nothing is claimed for a loop for which none is. Before, nothing was said about such a loop at all. In the tests: the binary search, `digits`, `gcd`, `drain`; a loop that does not change its counter and the Collatz loop get no such line.

The random generator's first test now also checks that a function whose `while` loops are all reported as ending never runs out of steps when called. On the way it found an older fault, in `main` since round fifteen: a loop line that names the variable of a `for` over something the analysis does not read (`for b in 0..min(2 + a, 6)` with `a` taken from a map or an untyped list) was taken as true, so `invariant len(ys) == b` was reported proved though a pass pushed twice. Such a line is now asked like any other, and a range whose ends are not known numbers is read as a range of unknown whole numbers (anything else stops the program). A second older fault came out of the same tests: a function that calls, without following it, a proved function whose sums may leave 64 bits (its report says `(unless a number leaves 64 bits)`) was itself reported as keeping every number inside 64 bits. The caller now loses that claim too. The first fault could also leave out the run-time check of such a wrong line, so a program ran on where it should have stopped with `Invariant broken`; the second touched only what the report claims.

## Prior art

Deciding a statement about all elements of an array by instantiating it at the index terms that occur is the array property fragment of Bradley, Manna and Sipma ("What's decidable about arrays?", 2006); instantiating at the terms a proof reads is the trigger method of Simplify (Detlefs, Nelson and Saxe, 2005) that SMT solvers still use. Dafny and the verification languages like it write such statements as `forall` and leave them to an SMT solver.

What this round adds is the fit: the statement is written in the language's ordinary expressions, the same line is a run-time check until it is proved and costs nothing after, the proof is made by the `ahsare` binary with no solver to install, and a wrong line still comes back as a call.
