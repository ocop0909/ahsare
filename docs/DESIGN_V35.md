# Ahsare 0.4, thirty-fifth round: a partition proved whole

> **Türkçe özet:** Ayırma (partition) fonksiyonu, hızlı sıralamanın kalbi, artık tam kanıtlanıyor: ayırdığı yer, iki yanın her elemanı ve listenin aynı elemanları tuttuğu. Önceki turda yalnızca komşu elemanları değiştiren eklemeli sıralama tam kanıtlanıyordu; `if` altında iki elemanın yer değiştirdiği döngüde "aynı elemanlar" ve "önceki kısım p'den küçük" satırları açık kalıyordu.
> - **Ne değişti.** Bir `if`'in iki yolunun birleştiği yerde, her yolda doğru olan bilgiler artık "şu yol ya da bu yol" seçeneklerinin içine konmuyor, ortak bilgi olarak kalıyor. Bir satırın her eleman için söylediği, satırın tuttuğunun bilindiği yolda "satır tutuyorsa" koşulu olmadan yazılıyor, ama yalnız o yolda kalıyor. Sayım sorusu (aynı elemanlar) önce kendi gereğiyle, küçük bir soru olarak soruluyor; büyük soru yetmediğinde son bir kez daha geniş bütçeyle soruluyor.
> - **Ölçülen.** Deneme ve depo dosyalarında 6 fonksiyon daha kanıtlanıyor (ayırma, `if` altında yer değiştiren iki döngü, sıralama denemeleri), hiçbiri gerilemedi. Üç tohumla 1.500 rastgele programda üç sınama geçti. 300 rastgele programda kanıtın süresi aynı: 111,3 sn yerine 111,1 sn.
> - **Sınır.** Seçmeli sıralama hâlâ açık ve bu dosyada kanıt 3,0 sn yerine 4,3 sn sürüyor (açık kalan işe daha çok bütçe harcanıyor). İki çağrının sonucunu karşılaştıran satır (`lower_bound(xs, hi + 1) >= lower_bound(xs, lo)`) açık.

Not released yet: in `main` after 0.4.0-alpha.9.

## Why

Since DESIGN_V32 an insertion sort is proved whole: in order and with the elements it was given. A partition, the step at the heart of quicksort and of many "move these to the front" loops models write, was not:

```ahsare
fn partition(xs: List[Int], p: Int) -> Int:
    ensures result >= 0 and result <= len(xs)
    ensures all([xs[j] < p for j in 0..result])
    ensures all([xs[j] >= p for j in result..len(xs)])
    ensures xs.sorted == old(xs).sorted
    k = 0
    for i in 0..len(xs):
        invariant k >= 0 and k <= i
        invariant all([xs[j] < p for j in 0..k])
        invariant all([xs[j] >= p for j in k..i])
        if xs[i] < p:
            t = xs[i]
            xs[i] = xs[k]
            xs[k] = t
            k += 1
    return k
```

`main` left two of its seven lines open: `xs.sorted == old(xs).sorted` and the loop line `all([xs[j] < p for j in 0..k])`. Both are true; the solver ran out of work on them.

## What changed (`prove.rs`)

### What every path says stays outside the cases

Where the two paths of an `if` meet, the facts each path learned became one statement, "the facts of this path, or the facts of that path". Many of those facts hold on every path whatever it took: that two reads of one position give one element, what a store left in place, the counts of a store. Facts that hold on every path are now marked as such when they are made (a tag on the fact), and at the join they are kept as plain facts. The "one path or the other" statement holds only what really depends on the path. In the partition's loop step this takes most facts out of the case split.

### An instance where the statement is assumed stays on its path

What a statement about every element says at a position is written "if the statement holds, then ..." except where the path already assumes the statement; there the "if" was left out. Such an instance holds only on that path, so it is not marked as true on every path: it is not carried past a join as a plain fact.

### Questions about counts asked on their own first

A question about "the same elements" (a count of a value in two lists) needs the counts of each store and push and none of what is spelled out about every element, so it is first asked without those, with a budget of its own (600,000 work units). Left out too is what every path says of a position made up for a statement the path assumes (that position stands for nothing); kept are that position's bounds and cases. When the smaller questions are all left unanswered, the whole question is asked once more with the larger budget (2,000,000), as a swap under an `if` needs facts the smaller questions leave out. The work allowed for one function is 8,000,000 units instead of 4,000,000.

## Measured

All on the cloud machine, `main` 54c3a9c against this branch.

- Example files (the repository's two and 17 trial files written for DESIGN_V32 and this round): 6 more functions proved, none fewer: the partition above (5 of 7 lines on `main`), a partition variant with only the elements line, a smaller variant, a file of sorts (insertion, a partition, a wrong sort) where the partition moved from open to proved, and two trial programs. The wrong sorts still get their counterexamples.
- Random programs: the three fuzz tests (`prove_fuzz_tests.rs`) passed with the default seed and with seeds 7 and 1234567 at 600 programs each: no proved line broken by a test call, no proved function failing at run time with its checks left out.
- Time: 300 random programs, 111.26 s on `main`, 111.12 s on this branch. One trial file (insertion and selection sort) takes 4.3 s instead of 3.0 s: selection sort stays open and the larger budget is spent on it.

## Left open

- Selection sort: that the list ends in order (the inner loop's minimum needs a line about a position found by the loop).
- A line comparing the results of two calls, such as `count_between` returning `lower_bound(xs, hi + 1) - lower_bound(xs, lo)` with `ensures result >= 0`: the statements that `lower_bound` ensures would have to be read at the other call's result.
- "The same elements" for a list built by `push` into another list (a reversal), as in DESIGN_V32.

## Tests

`crates/ahsare-lang/src/v35_tests.rs`: the partition is proved whole; a swap under an `if` keeps the elements beside a loop line about every element; a partition that overwrites instead of swapping and one that compares the wrong way round get counterexamples. The proving reference (`skills/ahsare/references/proving.md`) has the partition as a checked example.
