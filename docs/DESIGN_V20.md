# Ahsare 0.4, twentieth round: lines that say enough

> **Türkçe özet:** On beşinci turda `ahsare prove` geldi: bir işlevin koşul satırlarını her girdi için kanıtlıyor. Ama kanıtlanan satır doğrudur, yeterli olmayabilir: `sağlar sonuç >= 0` yazıp yanlış sayan bir işlev de "kanıtlandı" alır. Bu tur o boşluğu kapatıyor ve kanıtı sıradan kodda daha sık satırsız çalışır hale getiriyor.
> - **`ahsare prove dosya.ahs --faults`** kanıtlanan her işlevin gövdesine tek tek küçük hatalar eker (`<` yerine `<=`, `+` yerine `-`, bir fazla sayı, unutulmuş bir güncelleme) ve her birinde satırların hâlâ kanıtlanıp kanıtlanmadığına bakar. Satırların fark etmediği her hata için, hatalı gövdeyle asıl gövdenin farklı sonuç verdiği **çağrıyı** yazar: `line 5, `>` became `>=`: then count_positive([0]) returns 1, not 0`. Yapay zekâ için anlamı: "satırların şu yanlış işleve de izin veriyor, işte kanıtı".
> - **Örnek satırları da sayılır.** O çağrıyı `örnek count_positive([0]) == 0` diye işlevin başına yazınca hata artık "bir örnek satırı fark ediyor" diye sayılır. Döngü kapanır: kanıtla, hata ek, eksik kalanı bir satırla kapat.
> - **Hiçbir girdinin sığmadığı koşullar söylenir.** `gerektirir` satırları birbiriyle çelişiyorsa işlev boş yere "kanıtlandı" görünüyordu; artık rapor bunu açıkça yazar.
> - **Daha çok döngü satırsız kanıtlanıyor.** `prove` artık şunları kendisi buluyor: `for x in liste` döngüsünde kaçıncı elemanda olunduğu, bir sayacın geçilen eleman sayısını aşmadığı, bir listenin döngü boyunca boyunu koruduğu ya da sayaçla birlikte büyüdüğü ya da küçüldüğü, bölmenin bölümü ile kalanı arasındaki bağ. Beceri sayfaları için yazılan on altı sıradan işlevden önce onu kanıtlanıyordu, şimdi on beşi; kalan biri döngünün fikrini söyleyen tek satırı istiyor.
> - **Beceri klasörü.** `skills/ahsare/` klasörü ve `ahsare skill` komutu: dili ilk kez gören bir modele çalışma sırasını, Python'dan farkları, `prove` çıktısının nasıl okunacağını ve hata iletilerinin karşılığını "görülen, nedeni, yazılacak" tablolarıyla verir. `ahsare skill --install <klasör>` dosyaları yerine koyar. Sayfalardaki her program ve her "kanıtlanır" iddiası otomatik sınamalarda çalıştırılıyor.
> - **Sınama.** Rastgele üretilen 1.500 programda kanıtlanan 789 işlev uç değerler dahil girdilerle koşturuldu: tek satır bozulmadı. 5.810 koşuda program bütün denetimlerle ve kanıtlananlar çıkarılmış halde yan yana çalıştırıldı: çıktı aynı. Aynı programların kanıtlanan işlevlerine 6.059 hata ekildi; 586'sını bir satır fark etti, 658'i için farkı gösteren bir çağrı yazıldı ve her çağrı asıl programda koşturulup raporun söylediği sonucu verdi. Önceki sürümle karşılaştırmada önceden çalışan hiçbir program değişmedi (93 depo, 2.000 rastgele, 7.104 "sözcükler ad olarak" programı).
> - **Fikir bizim değil.** Koda bilerek hata ekip sınamaların bunu yakalayıp yakalamadığına bakmak 1978'den beri "mutasyon sınaması" adıyla biliniyor; aynı yöntemi kanıtlanan sözleşmelere uygulamak Dafny için IronSpec'te (2024) var; Rattle'ın beceri sayfası modele işi "hata ekerek bitir" diye öğütlüyor. Buradaki fark: komut bunu kendisi yapıyor ve fark etmediği her hata için koşturulmuş bir çağrı veriyor.

Not released yet: in `main` after 0.4.0-alpha.8.

## Why

`ahsare prove` (round fifteen, [DESIGN_V15.md](DESIGN_V15.md)) answers "does this line hold for every input?". It cannot answer "do these lines say what the function is for?". Both of these are proved:

```text
fn count_positive(xs: List[Int]) -> Int:        fn count_positive(xs: List[Int]) -> Int:
    ensures result >= 0 and result <= len(xs)       ensures result >= 0 and result <= len(xs)
    n = 0                                           n = 0
    for x in xs:                                    for x in xs:
        if x > 0:                                       if x >= 0:
            n += 1                                          n += 1
    return n                                        return n
```

A model that writes a function, states a weak line and reads `proved` has been told less than it thinks. [Rattle](https://github.com/anthropics/rattle)'s skill for models closes its working order with exactly this advice: before calling a function done, plant a bug and see whether verification fails. That is advice a tool can carry out.

Two smaller things came from the same reading. A proof is only useful if it comes without ceremony, so the loop facts `prove` finds by itself were widened until ordinary list loops need no line. And Rattle ships its guidance as a skill folder (a short page and reference tables in the form *seen, cause, write*); Ahsare now does too.

No code was taken from Rattle, only the three ideas.

## `ahsare prove --faults`

```text
$ ahsare prove count.ahs --faults
function  proved  count_positive: for every List[Int] xs
                  ensures result >= 0 and result <= len(xs)  (line 2)
                  no such input stops it with an error
                  faults: 3 of 6 planted faults are noticed by a line; these are not:
                    line 5, `>` became `>=`: then count_positive([0]) returns 1, not 0
                    line 5, `0` became `1`: then count_positive([1]) returns 0, not 1
                    line 6, the statement was left out: then count_positive([1]) returns 0, not 1
```

For every function whose lines are all proved, the body is changed in one place and proved again, for every place:

| Place | Change |
| --- | --- |
| a comparison | `<` and `<=`, `>` and `>=`, `==` and `!=` exchanged |
| `+`, `-` | exchanged |
| `and`, `or` | exchanged |
| a whole number | one more |
| `+=`, `-=` | exchanged |
| a statement that only changes something (`x += 1`, `xs[i] = v`, `xs.push(v)`) | left out |

The contract lines and loop lines themselves are never changed, and nothing is planted in text, Floats, maps or records, which `prove` does not follow. At most 40 places per function are tried, spread evenly over the body.

A fault is **noticed by a line** when the changed body is no longer proved: a line is open or broken, or the claim "no such input stops it with an error" (or "no number leaves 64 bits") is gone. That costs one proof per fault and no run.

For a fault no line notices, the changed body is run beside the original:

1. If an `example` line that calls the function holds as written and fails with the change, the fault is **noticed by an `example` line**.
2. Otherwise up to 400 made-up calls are given to both. The first call on which they differ is printed, with what the changed body returns and what the original returns (or what each leaves in a list it was given: ``leaves `xs` as [1, 1], not [-1, 1]``).
3. If no call differs, the report says `no call tried gives another result`. Usually the change makes the same function (`if x < lo: return lo` and `if x <= lo: return lo`).

The made-up calls are those of `ahsare test`, with one addition: every third call takes its whole numbers from a list it passes (or one beside such a value), because a search or a position turns on exactly those. Inputs the `requires` lines turn away are skipped. Each fault may spend 600,000 interpreter steps on its calls and 20,000 on one, so a function that loops long is tried on fewer inputs and not for longer.

All changed bodies of a program run in one copy of it, each under a name of its own (its calls of itself renamed with it), so the script of the file runs once however many faults there are.

### What to do with the answer

The printed call is the point. It is not a failing test; it is the proof that the lines allow a wrong function, in the form a model can act on at once:

```text
fn count_positive(xs: List[Int]) -> Int:
    ensures result >= 0 and result <= len(xs)
    example count_positive([0]) == 0
    example count_positive([1]) == 1
    ...
                  faults: all 6 planted faults are noticed: 3 by a line, 3 more by an `example` line
```

or, where the result can be said in a line:

```text
fn swap_ends(xs: List[Int]) -> Int:
    requires len(xs) >= 2
    ensures len(xs) == old(len(xs))            # alone: 2 of 9 noticed
    ensures xs[0] == old(xs[len(xs) - 1])
    ensures xs[len(xs) - 1] == old(xs[0])      # with these two: 8 of 9
```

The ninth is `return 0` becoming `return 1`, which no line mentions and nobody needs to.

A function does not have to notice every fault, and the command's exit status does not depend on them.

### `--json`

Each proved function gets a `faults` record:

```json
{ "planted": 6, "noticed": 3, "noticed_by_example": 0,
  "not_noticed": [ { "line": 5, "change": "`>` became `>=`", "tried": true,
                     "witness": "then count_positive([0]) returns 1, not 0" } ] }
```

`tried` is false when no call could be made for the function: it prints or uses tools under a declared capability, a parameter has a type input is not made up for, the function is reached again through another function, the script of the file does not end within the test budget, or no made-up input meets its `requires` lines.

## `requires` lines that allow no input

```text
fn pick(xs: List[Int], i: Int) -> Int:
    requires i >= len(xs)
    requires i < len(xs)
    ensures result > 100
    return xs[i]

function  proved  pick: for every List[Int] xs; Int i that meets `requires`
                  ensures result > 100  (line 4)
                  no such input stops it with an error
                  but no input meets the `requires` lines together, so this says nothing about any call: check them
```

A function whose `requires` lines contradict each other is proved of everything, because nothing is left to prove it of. The verdict stays `proved` (it is true), and the report now says what it is worth; `--json` carries `"no_input": true`. Faults are not planted in such a function. The random tests of this round met eleven of these in sixty programs, which is how the gap was seen.

## More loop facts found without a line

Round fifteen found that a counter stays in its range. This round adds, in the same way (propose, keep what survives every pass):

- **The position in `for x in xs`.** The loop has a hidden count of the elements passed, so a name that goes up at most once per pass is known to stay at or below it, and below `len(xs)` when the loop ends: `count_positive` above needs no line.
- **Lengths of lists the loop changes.** A list keeps the length it had on entry (`xs[i] = xs[j]` in a reversal or a bubble sort), or its length moves with a counter (`out.push(v)` once per pass gives `len(out) == i`; `xs.pop()` once per pass with `n += 1` gives `len(xs) + n` unchanged).
- **Quotient and remainder.** `q = a / b` now comes with `a == q * b + r` and the bounds of `r`, so `ensures result * count <= total or total < 0` for `total / count` is proved.

Of the sixteen ordinary functions written while drafting the skill pages (minimum index, Fibonacci, fill, sum of a range, pop all, middle element, safe division, power, bubble sort, count, average, digits, reverse, index of, largest, is even), ten were proved before this round and fifteen are now. The one left, `power`, needs the line that is the idea of its loop: `invariant r >= 1 or base == 0`.

## The skill folder

```text
skills/ahsare/SKILL.md                  the working order, what differs from Python, how to read `prove`
skills/ahsare/references/proving.md     getting a line proved: patterns in "seen, cause, write" tables
skills/ahsare/references/errors.md      error messages and what to write instead
```

`ahsare skill` prints the first page, `ahsare skill proving` and `ahsare skill errors` the other two, and `ahsare skill --install <dir>` writes the folder to `<dir>/ahsare/` (for example into `.claude/skills`). The pages are part of the binary, so they describe the version that prints them.

The pages are held to what they say: every `ahsare` block in them is run and its `# output:` compared, and every block marked as proved is given to `prove` and must come back proved for the functions it names.

### `--fix`: the line written for you (added after this round)

Each unnoticed fault whose witness differs in the returned value now comes with the line that notices it, and `ahsare prove file.ahs --fix` writes those lines into the file:

```text
$ ahsare prove count.ahs --faults
                    line 5, `>` became `>=`: then count_positive([0]) returns 1, not 0
                        add: example count_positive([0]) == 0
$ ahsare prove count.ahs --fix
                  faults: all 6 planted faults are noticed: 3 by a line, 3 more by an `example` line
added 2 `example` lines to count.ahs:
  count_positive: example count_positive([0]) == 0
  count_positive: example count_positive([1]) == 1
```

The lines go after the contract lines the function has, in its own spelling (`örnek` in a function written with the Turkish words), at most six per function and only in the given file. The file is proved again after the write; an added line that does not hold is taken out, and a text that would not load is not written. A fault that shows only in what a call leaves in a list gets no line: an `example` line compares a returned value. The line states what the function does today, so it pins behaviour down; whether that behaviour is right is still the writer's call. In the random test of planted faults, 400 programs: 65 lines were written back, every one held, and 106 faults were noticed by them afterwards.

## How it is built

- `prove_faults.rs` walks a function body and numbers the places a fault can be planted; with a number it makes that one change.
- `prove_report.rs` proves each changed body with a fresh analysis that takes over which other functions are free of errors, then builds one program that holds every unnoticed changed body under its own name, a probe function per body (`r = f(a, b)`, `return [r, a, b]`: the result and what the call left in its arguments), and a copy of each `example` function that calls the changed body.
- `contracts.rs` gives out the made-up arguments (`sample_args`), the same seed giving the same calls.
- `prove.rs` asks, after the `requires` lines are assumed, whether anything can meet them.

Time: the fault pass of the sixteen functions takes 0.75 s for the ten in one file and under 0.1 s for each of the others. Without `--faults` nothing is planted and `prove` does what it did.

## What was checked

- **The language crate's tests**: 354 pass (release build, with clang required), among them ten for this round (`v20_tests.rs`), two for the fault places, and the test that runs every program and every "proved" claim of the skill pages.
- **Random test 1** (a proved line holds on every input tried): 1,500 random programs, 789 functions reported proved and 768 reported free of errors, each called with the edge values and random input: no line broke, none stopped.
- **Random test 2** (leaving out proved checks changes nothing): 5,810 runs compared with every check and without the proved ones, 4,267 of them with a check left out: the same output and the same error. This is the test that guards the wider loop facts, since every newly proved line is a check that is no longer run.
- **Random test 3, new** (planted faults are told truthfully): 6,059 faults planted in the proved functions of 1,500 random programs. Every fault was counted exactly once. 586 were noticed by a line; for 658 a call was printed, and each such call, run on the original program, gave the result the report says the original gives. 4,815 had no call: the random functions are mostly dead code and branches that return the same, which is what "no call tried gives another result" is for.
- **Old against new** (the build of round fifteen against this one, interpreter, plain errors): 93 repository programs, 0 different; 2,000 random programs, 0 different (one runs out of memory on both, with another byte count in the message); 7,104 programs that use the contract and loop words as names in every position, 0 different.
- **Found on the way.** The first run of random test 3 took 363 s for 400 programs, nearly all of it in calls of changed bodies that loop to the step budget; the per-fault step allowance brought 100 programs to 8.6 s. The same test showed proved functions whose `requires` lines nothing can meet, which became the `no input` line.

The three random tests stay in the test suite.

## What it does not do

- **A fault with no call is not proved harmless.** `no call tried gives another result` means 400 calls found nothing.
- **The faults are the small ones.** A wrong algorithm, a missing case or a wrong formula is not a planted fault; the list above is all there is.
- **Only proved functions.** A function with an open line gets no fault pass; get it proved first.
- **Mutual recursion** gets the proof half only (`tried` is false): the changed body would call the unchanged one through the other function.
- **Nothing new in the browser build**: `prove` and `skill` are commands of the `ahsare` binary.

## Not done

- Lines about all elements of a list (`all x in xs: x >= 0`), still the largest gap: sorted input and "not found" need them, and with them more faults could be noticed by a line.
- A measure found by itself, so that `decreases` is needed as rarely as `invariant`.
- Faults in text and Float code, which would need those in the analysis first.

## Prior art

Planting faults to judge a test suite is mutation testing (DeMillo, Lipton and Sayward, 1978); PIT, mutmut and cargo-mutants do it for Java, Python and Rust. Using it to judge specifications that are *proved* is newer: IronSpec (OSDI 2024) mutates Dafny programs and specifications to find specifications that are too weak. Rattle's skill tells the model to do it by hand. Houdini-style candidate facts are as in round fifteen.

What this round adds is small and practical: the pass is one flag of the command a model already runs, the answer for each unnoticed fault is a call that was run on both bodies, an `example` line counts as noticing, and the report says so when a proof is empty.
