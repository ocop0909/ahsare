# Ahsare 0.4, fifteenth round: lines that are proved, and cost nothing once they are

> **Türkçe özet:** Onuncu turda işlevlerin başına koşul satırları (`gerektirir`, `sağlar`) gelmişti; dil bunları program koşarken denetliyor, `ahsare test` de bozan girdiyi arıyordu. Deneme "bulamadım" der; kanıt "yoktur" der. Bu tur o farkı kapatıyor.
> - **`ahsare prove dosya.ahs`** bir işlevin satırlarını denenen girdiler için değil, bildirilen türlerdeki **her girdi** için kanıtlar. Üç sonuç var: `proved` (kanıtlandı), `FAILED` (satırı bozan çağrı bulundu, program o çağrıyla gerçekten koşturuldu ve çağrı yapıştırılacak biçimde yazıldı), `open` (karar verilemedi; o işlev `ahsare test` gibi denenir).
> - **Döngü satırları.** Döngü gövdesinin başına `değişmez koşul` (`invariant`: her turun başında ve döngü bitince tutar) ve `azalır miktar` (`decreases`: 0 ya da büyük, her turda küçülür; döngünün biteceğinin gerekçesi) yazılır. Program koşarken denetlenir, `ahsare prove` kanıtlar. Basit gerçekleri (sayaç aralığında kalır) satır yazılmadan kendisi bulur; ikili arama tek döngü satırı olmadan kanıtlanır.
> - **Kanıtlanan satır bedava.** `ahsare run` ve `ahsare build` kanıtlanan satırın denetimini koymaz: satır bozulamayacağı için program aynı davranır. Koşul satırlı bir program böylece satırsız hali kadar hızlı koşar, JIT ve hızlı C yolu da onu alır (önceden koşul satırı olan program bu yollara giremiyordu). `--all-checks` bütün denetimleri geri getirir.
> - **Çözücü kurmak gerekmez.** Kanıtı `ahsare` dosyasının kendisi yapar: tam sayılar, Bool'lar ve tam sayı listeleri üzerinde kendi karar yöntemi (Omega testi). Metin, ondalık sayı, harita ve kayıtla ilgili satırlar `open` kalır; yanlış yere "kanıtlandı" denmez.
> - **`List[Int]`** türü: parametrenin tam sayı listesi olduğunu söyler.
> - **Ölçüm.** 3 milyon `clamp` çağrısı yorumlayıcıda 304 ms yerine 126 ms sürüyor (satırsız hali 125 ms); 300.000 Collatz yürüyüşü 1941 ms yerine 927 ms. JIT bu iki programı önceden geri çeviriyordu, şimdi 8 ms ve 240 ms'de koşturuyor. Derlenmiş programda fark küçük (63 ms yerine 57 ms), çünkü orada denetim zaten ucuzdu. Satırı olmayan programların hızı değişmedi.
> - **Sınama.** Rastgele üretilen 3.000 programda "kanıtlandı" denen 1.469 işlev, her biri uç değerler dahil 400 girdiyle koşturuldu: tek satır bozulmadı. 6.170 koşuda program bütün denetimlerle ve kanıtlananlar çıkarılmış halde yan yana çalıştırıldı: çıktı aynı. Önceden çalışan programlardan hiçbiri değişmedi (83 depo, 2.000 rastgele, 3.708 uç, 24.432 sınır, 7.104 "yeni sözcükler ad olarak" programı). Bu sınamalar yolda altı yanlış iddia ya da yanlış atlanan denetim buldu; hepsi birleştirmeden önce kapatıldı ve aşağıda yazılı.
> - **Fikir bizim değil.** Programı sözleşmesine karşı kanıtlamak Dafny, SPARK, Why3 ve Python için CrossHair'in işi; Anthropic'in araştırma dili Rattle bütünüyle bunun üzerine kurulu ve bu tur ondan öğrenilenlerle yapıldı (kod alınmadı, fikir alındı). Buradaki fark: kanıt sıradan bir betik dilinin tek komutu, kurulacak bir şey yok, yanıt ya yapıştırılacak bir çağrı ya da artık bedeli olmayan bir satır.

Not released yet: in `main` after 0.4.0-alpha.8.

## Why

Round ten gave functions contract lines. The language checks them on every call, and `ahsare test` calls a function with made-up input and prints the input that breaks a line. That is a test: after 300 calls it can say "none found", never "there is none".

[Rattle](https://github.com/anthropics/rattle), Anthropic's research language, is built on the other answer. Every function there carries `requires` and `ensures`, and the compiler proves them for all inputs before the program may run; loops carry invariants and a measure that decreases. Its speed comes from the same place: what is proved needs no check at run time. Reading it suggested what Ahsare was missing, and this round builds that into Ahsare in Ahsare's own way. No code was taken; the ideas were:

1. **Prove, do not only test.** A line that is proved needs no more attention from whoever wrote it. A line that is wrong comes back as a concrete call.
2. **Loops say what they keep.** A proof about a loop needs a fact the loop preserves. Where the fact is simple it should be found; where it is not, there is a place to write it.
3. **A proof pays for itself.** Once a check cannot fail, it is not run.

What Ahsare does differently, on purpose: nothing has to be proved before a program may run. A program without a single line runs as it always did, a line that is not proved stays a run-time check, and `prove` says honestly which is which. For a model writing code this is the feedback loop that matters: write the function, state what it gives back, and get one of three answers.

## `ahsare prove`

```text
fn clamp(x: Int, lo: Int, hi: Int) -> Int:
    requires lo <= hi
    ensures result >= lo and result <= hi
    if x < lo:
        return lo
    if x > hi:
        return hi
    return x

fn bad_abs(x: Int) -> Int:
    ensures result >= 0
    if x > 5:
        return x
    return x + 3

fn bsearch(xs: List[Int], target: Int) -> Int:
    ensures result >= -1 and result < len(xs)
    ensures result == -1 or xs[result] == target
    lo = 0
    hi = len(xs)
    while lo < hi:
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
$ ahsare prove search.ahs
function  proved  clamp: for every Int x, lo, hi that meets `requires`
                  ensures result >= lo and result <= hi  (line 3)
                  no such input stops it with an error
function  FAILED  bad_abs: counterexample bad_abs(-4)
                  Guarantee broken: `bad_abs` ensures result >= 0 (line 11); here result = -1 (line 14)
function  proved  bsearch: for every List[Int] xs; Int target
                  ensures result >= -1 and result < len(xs)  (line 17)
                  ensures result == -1 or xs[result] == target  (line 18)
                  no such input stops it with an error
2 proved, 1 failed, 0 open
```

The three verdicts:

- **proved.** Every `ensures`, `invariant` and `decreases` line of the function holds for every input of the declared parameter types that meets its `requires` lines. Not "for the inputs tried": for all of them.
- **FAILED.** An input breaks a line or stops the function. The decision procedure proposes it, the interpreter runs the program on it, and only an input that really broke the program is reported, shrunk and written as a call to paste. A proposal that does not break the program is dropped, so a failure is never a false alarm.
- **open.** Neither. The report names the open line and, where it can, why (``the loop on line 5 changes `total` and has no `invariant` line: write at the head of its body what every pass keeps true``). An open function is then called with made-up input exactly as `ahsare test` does, so nothing is lost against round ten.

A proved function can carry a second claim, `no such input stops it with an error`: no index is outside its list, no divisor is zero, no `pop` is on an empty list, no call breaks a `requires` line, and nothing it calls can fail. `(unless a number leaves 64 bits)` is added when overflow of a sum or product could not be ruled out. Two things are outside both claims and said here once: the limits of the execution profile (call depth, loop passes, sizes of lists and text), and whether a function that recurses returns at all.

The exit status is 0 exactly when nothing failed (`--strict`: and nothing is open). `--json` prints one record (`kind: "prove"`, `prove_report_version` 1) with the same content; `--seed`, `--calls` and `--steps` are those of `ahsare test`.

### What "for every input" rests on

A proof reads a parameter as the type it declares: `n: Int` is some whole number of 64 bits, `flag: Bool` is true or false, `xs: List[Int]` is a list of any length whose elements are whole numbers, `xs: List` a list of anything. Ahsare does not enforce parameter types when a program runs (`f(2.5)` runs with `n: Int`), so a proof is a statement about calls that pass what the function declares. The report says so in its first line (`for every Int x, lo, hi`). The section on skipped checks below explains how a running program is kept honest about this.

## Loop lines

The body of a loop may start with lines about the loop:

```text
fn sum_to(n: Int) -> Int:
    requires n >= 0
    ensures result * 2 == n * (n + 1)
    total = 0
    for i in 0..n:
        invariant total * 2 == i * (i + 1)
        total += i + 1
    return total

fn gcd(a: Int, b: Int) -> Int:
    requires a > 0 and b >= 0
    ensures result > 0
    while b != 0:
        invariant a > 0 and b >= 0
        decreases b
        t = a % b
        a = b
        b = t
    return a
```

- `invariant cond` (`değişmez cond`) holds at the start of every pass and where the loop ends without `break`. In `for i in a..b` it is read at the end with `i` one past the last pass, which is what a line after the loop needs to know.
- `decreases amount` (`azalır amount`) is a whole number that is 0 or more at the start of every pass and smaller than at the start of the pass before. A number cannot do that forever: the loop ends.

Both are ordinary run-time checks first. A line that does not hold stops the program, names the loop, the line and the values, and is taken by neither `try` nor `a else b`:

```text
error: Invariant broken: the loop on line 3 keeps n >= 1 (line 4); here n = 0
error: Loop does not get closer to its end: the loop on line 3 has `decreases n - k` (line 4), and that amount did not get smaller in the last pass; here before the pass = 1, after it = 1
```

The interpreter and built programs print the same messages. `--no-contracts` leaves loop lines out with the contract lines. And `ahsare prove` proves them: that the invariant holds when the loop is reached, that a pass keeps it, that the amount is not negative and gets smaller.

The four words are not reserved. They start a loop line only as the first word of a line at the head of a loop body, with a condition after them; everywhere else they are the names they always could be. 7,104 programs that use the four words as names in every position were run on the build before this round and on this one: of those that ran before, none changed. 1,516 that were errors before are errors with another message now or, for a call of an undeclared function named like one of the words at the head of a loop, a loop line.

### Facts that are found

Most loops need no line. Before a loop is read, `prove` proposes simple facts about what the loop changes (a counter stays between its start and its end, a name stays above or below a value the loop leaves alone, two names keep their difference or their sum) and keeps the ones that survive every pass. The binary search above is proved this way: nobody wrote that `lo` and `hi` stay inside the list. A line is needed where the fact is the idea of the loop, as in `total * 2 == i * (i + 1)`.

## A proved line costs nothing

`ahsare run` and `ahsare build` now leave out the run-time check of every line that is proved. The program behaves the same, because a line that holds for every input cannot be the one that stops it.

| program, engine | every check (`--all-checks`) | proved lines left out (default) | `--no-contracts` |
|---|---|---|---|
| `clamp`, 3,000,000 calls, interpreter | 304 ms | 126 ms | 125 ms |
| the same, `--jit` | refused: the interpreter runs it, 306 ms | 8 ms | 9 ms |
| Collatz walks from 1 to 300,000, one `requires`, one `ensures`, one `invariant`, interpreter | 1941 ms | 927 ms | 927 ms |
| the same, `--jit` | refused: 1935 ms | 240 ms | 240 ms |
| the same, built (`ahsare build`) | 63.1 ms | 56.9 ms | 56.8 ms |
| binary search in a list of 1,000, 300,000 searches, two `ensures`, interpreter | 186 ms | 152 ms | 153 ms |
| the same, built | 16.2 ms | 15.6 ms | 15.6 ms |

Medians of 9 runs on one machine (4 cores, clang 18), own builds; the proved lines were already kept from an earlier run. A proved program runs at the speed of the program without lines. The gain is largest on the interpreter and the JIT, where a check costs most; in a built program the checks were cheap already. The built `clamp` program takes 2 ms in every column, because the C compiler removes the loop.

Two more things follow from a program whose lines are all proved having no checks left in it:

- **The JIT takes it.** `ahsare run --jit` refused every program with a contract line (the check builds a message, and the JIT has no text). Now it compiles such a program when its lines are proved.
- **The typed C path takes it.** `ahsare build` put every program with contract lines on the general runtime. A whole-number program whose lines are proved is built by the typed path again (the C for the `clamp` program above is 5,752 bytes instead of 246,331).

`--all-checks` on `run` and `build` keeps every check. `ahsare test`, `ahsare prove` and `ahsare check` always run with every check.

### When a check may be left out

Leaving a check out is only right if the proof speaks about the program that actually runs. Four rules keep it so, and each exists because a random test found the case it closes:

1. **The declared types must hold in this program.** A proof reads `n: Int` as a whole number, and nothing stops a script from calling `f(2.5)`. So checks are left out only in a program where every call the analysis sees passes values of the declared types and every `return` gives the declared type, and where no call is made from a place the analysis does not follow. By induction over the calls, starting from the script itself, the declared types then hold in every run. One call with an unknown value and the whole program keeps all its checks.
2. **A `requires` line goes only when every call is proved to meet it.** The function's own proof assumes the line; the callers owe it.
3. **A line whose own arithmetic might overflow stays.** A line is proved over all whole numbers. Checking `requires (y - 4) != -y` with a huge `y` stops the program with `Integer overflow`; without the check the program would go on. So the check is left out only when the numbers the line itself computes are proved to fit 64 bits.
4. **A line that might not be readable stays.** `requires (y % 0) >= x` cannot be read at all; inside `a else b` that is the fallback, so the check is part of what the program does.

A program that meets these runs the same with and without the proved checks; the comparison is part of the tests ("What was checked").

### Proved once

The proof is made when the program is parsed, and takes a few milliseconds for a small program. `ahsare run` keeps the proved lines of a program text beside the built programs of round fourteen (one small file per text in the cache directory), so the second run of the same text does not prove anything. The work a run may spend on proofs is bounded (about half a second at worst); a program that needs more keeps all its checks and says nothing.

## How a proof is made

`prove` reads a function the way the interpreter does, with names standing for unknown values instead of values:

- **Paths.** An `if` splits the reading in two and joins it again; a `return` ends a path with what is known there. Every `ensures` line is asked at every way out.
- **Loops** are cut at the head: at the start of some pass, everything the loop changes is unknown except what the `invariant` lines and the found facts say. One pass from there must give the same facts back.
- **Calls.** A function with contract lines is read by its lines: the caller owes the `requires` lines and gets the `ensures` lines. A small function without lines is followed into. Anything else returns an unknown value.
- **Lists** are a length and an unknown function from index to element. An index is a duty (`0 <= i < len`), `push` and `pop` change the length, and a write changes one element.
- **Errors** are paths: inside `try` or `a else b` a failing index or division leads to the fallback, outside it is a duty of the function.
- **Division and remainder** follow the language exactly: the quotient is cut toward zero, the remainder has the sign of the dividend, the smallest number divided by -1 does not fit.

Each question that comes out of this ("can the path be taken and the line be false?") goes to a decision procedure for linear arithmetic over the whole numbers: equalities are eliminated exactly, inequalities by the Omega test (exact Fourier-Motzkin steps where a coefficient is 1, the dark shadow and splinters otherwise). Products of two unknowns are multiplied out into unknowns of their own with what is always true of them (a square is not negative), which is enough for sums like the one above and not for much more. A model the procedure finds is checked against the question before it is used.

The procedure is part of `ahsare-lang` (`prove_solver.rs`, about a thousand lines; the analysis is `prove.rs`, the report `prove_report.rs`). There is no solver to install and nothing to configure. It works within a budget: a question it cannot settle in time is `open`, never a guess.

## What was checked

- **The language's tests:** 331 tests of `ahsare-lang` pass (`AHSARE_REQUIRE_CLANG=1`), 21 of them new: four of the solver (one compares it with brute force on 9,000 random systems), fourteen tests of loop lines, `prove` and the skipped checks (`v15_tests.rs`), the loop-line programs built natively and compared with the interpreter, and the two random tests below in a short form. Six tests of the command (`tests/prove_cli.rs`).
- **A proved claim holds on every input tried** (`prove_fuzz_tests.rs`). Random programs of two or three functions over whole numbers, Bools and a list, with loops, loop lines, early returns, `else` fallbacks and calls between them; their `ensures` lines are guessed from a few runs, so many are false in a corner. On the final build, 3,000 programs (two seeds): 1,469 functions reported as proved and 1,403 as free of errors, each called with 400 inputs that include the extremes of 64 bits. No proved line broke, no error-free function stopped with an error.
- **Leaving out the proved checks changes nothing.** The same programs with a random script of calls, run with every check and with the proved ones left out: 6,170 runs compared on the final build, 4,547 of them with at least one check left out. Output and error were the same in all.
- **Existing programs.** Run on `main` before this round and on this build (interpreter, plain error reports): the 83 programs of the repository, 2,000 random programs, 3,708 edge programs and 24,432 programs at the limits printed the same, byte for byte. The words-as-names sweep is above.
- **Speed of programs without lines.** The eleven loop programs, median of 9, old and new build interleaved: every one within 1 ms (bubble 92 and 91, collatz 279 and 279, sieve 391 and 391, ...). Neither `eval.rs` nor `vm.rs` changed.
- **The browser build** compiles with warnings as errors and passes its 153 checks. Loop lines are checked there like everywhere; nothing is proved there.
- **Large and awkward programs.** A function of 9,000 statements, 400 functions with loops, a chain of 200 calls, 40 nested `if`s: the proof a run makes before it starts stays under half a second and gives up on what is too large (which then keeps its checks). Before the budget counted the right things, the 9,000-statement function took 21 seconds; it takes 0.07 now.

What the random tests found on the way, all closed before the merge. Each was a wrong "proved", a wrong "free of errors", or a check that was left out and should not have been:

1. A caller of a function with contract lines was called free of errors although the callee could divide by zero inside.
2. What a line needs in order to be read (`a % a` needs `a != 0`) was assumed before the line was asked, so a line that cannot be read was "proved" from a contradiction.
3. The remainder of the smallest whole number by -1 overflows; it was read as 0.
4. A loop line that holds for the one call a script makes was taken as proved for the function (found by hand, with a call wrapped in `else`).
5. A `requires` line that cannot be read, called inside `a else b`: the check is the reason the fallback is taken.
6. A line whose own arithmetic overflows for a huge argument: checking it stops the program, leaving it out did not.

The two random tests stay in the test suite, so a later change to the analysis meets them again.

## What it does not do

- **Whole numbers, Bools and lists of whole numbers only.** Text, Floats, maps, records and quantities are unknown values to the analysis: a line that depends on one stays open. It is never reported as proved.
- **No "for all elements".** A line cannot yet say that a list is sorted or that every element is positive, so the binary search above proves what it returns, not that `-1` means "absent".
- **Products of unknowns** are mostly open (`ensures result % w == 0` for `w * h`).
- **Recursion.** A function that calls itself is read by its own lines (so its `ensures` is proved if every call inside meets it), but nothing proves that the recursion ends, and the call-depth limit is outside the claims.
- **Methods of models** are not proved.
- **The browser build** proves nothing by itself (the command is part of the `ahsare` binary).
- **A proof is about the declared types.** See above; `prove` cannot know what a caller in another file will pass.

## Not done

- Lines about all elements of a list (`all x in xs: x >= 0`), which sorted input and "not found" need.
- A measure found by itself for the common loops, so that `decreases` is needed as rarely as `invariant`.
- Planted faults: change the body in small ways and report which changes no line notices (a contract that proves but says too little).
- Floats and text in the analysis.
- A proof kept across files and imports.

## Prior art

Nothing here is a new idea. Proving programs against `requires` / `ensures` with loop invariants and decreasing measures is the method of Dafny, SPARK, Why3 and Frama-C, and of Verus, Prusti and Creusot for Rust; CrossHair does it for Python contracts by symbolic execution with an SMT solver and reports counterexamples the same way. The Omega test is William Pugh's (1991); finding loop facts by proposing candidates and dropping the ones that fail is the Houdini method of Flanagan and Leino (2001). Rattle showed how far the idea carries when a language is built around it, and that proof and speed are the same investment.

What this round adds is the combination in a scripting language meant for models: no annotation is needed before the first run, the proof is one command of the one binary with nothing to install, a wrong line comes back as a call that was run, an unsettled line is said to be open, and a proved line stops costing anything on every engine.
