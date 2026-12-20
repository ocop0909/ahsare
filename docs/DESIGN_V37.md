# Ahsare 0.4, thirty-seventh round: proofs that pay off when the program runs

> **Türkçe özet:** Bir yapay zekâ denemesinde, her fonksiyonu tam kanıtlı bir program (ikili arama, eklemeli sıralama, bölme) 500 sayılık girdide 133 saniye sürdü; denetimler kapalıyken 0,05 saniye. Sebep: `ahsare run` kanıtlı satırların denetimini yalnızca programın bütünü için her çağrının bildirilen türleri geçtiği gösterilebilirse atıyordu. Girdiyi okuyan türsüz bir yardımcı fonksiyon bunu imkânsız kılıyordu; her döngü turunda listenin tamamını yürüyen satırlar denetlenmeye devam ediyordu.
> - **Ne değişti.** Artık güven fonksiyon başına: kendisi ve çağırdığı her fonksiyon sonuna kadar izlenmişse, çağırdığı yerlere bildirilen türleri geçtiği ve bildirdiği türü döndürdüğü kanıtlanmışsa, kanıtlanan satırları koşarken denetlenmiyor. Bu fonksiyon girişte argümanlarının türünü bir kez sınıyor (`Int`, `Bool`, `List`, `List[Int]`); başka türden bir argümanla çağrılırsa bütün satırları denetleniyor. Koşunun kanıta ayırdığı iş 2 milyondan 8 milyon birime çıktı.
> - **Ölçülen.** Deneme programı: 133 sn yerine ilk koşuda 1,5 sn (kanıt dahil), sonraki koşularda 0,1 sn (Python ikizi 0,8 sn; `ahsare build` ile 0,06 sn). Depodaki örnek programların süresi değişmedi.
> - **Bedeli.** Kanıtı zor bir programın, metni değiştikten sonraki ilk koşusu daha uzun sürüyor: en ağır deneme dosyasında 0,8 sn yerine 2,9 sn. Kanıt metne göre saklandığından sonraki koşular beklemiyor.

Not released yet: in `main` after 0.4.0-alpha.9.

## Why

The trial of this round asked two model sessions to repair a program of five functions with proof lines: a binary search, an insertion sort, a partition, a count and a dedupe, called from untyped code that reads `input.txt`. Both repaired it. The Ahsare session then noticed that the repaired program took 8 seconds on 500 numbers and rewrote it to sort once. Measured on the original repaired program: 133 s with checks, 0.05 s with `--no-contracts`, 0.8 s for its Python twin.

`ahsare prove` proved every line of the five functions. `ahsare run` left out none of their checks. Since DESIGN_V15 the run trusted proofs only when the whole program was shown to pass the declared kinds at every call (a proof reads `xs: List[Int]` as a list of whole numbers, and nothing checks a declared type when the program runs). One untyped helper (`sorted_copy(xs)` calling `sort_in_place(ys)`) made that impossible, and so every `invariant all([xs[a] <= xs[a + 1] for a in 0..i - 1])` walked the list on every pass of the inner loop. Besides, the run's proof budget (2,000,000 units shared by the whole program) ran out in the sort, and the rest of the program gave up.

## What changed

### Trust by function (`prove_report.rs`, `desugar.rs`)

When the whole program is not shown sound, `proved_lines` now looks at each function. A function is trusted when it and every function it reaches through calls

- was followed to the end (did not give up),
- passes the declared kinds at every call it makes and returns its declared kind (the `ArgKinds` and `RetKind` goals),
- makes no call from a place the analysis does not follow (a list comprehension, a contract line, method syntax).

Entered with arguments of its declared kinds, such a function calls every function it reaches with arguments of their declared kinds and gets back values of the declared kinds (by induction over the calls), so a line its analysis proved holds. Its proved `ensures` and `invariant` lines become guarded lines: `ProvedLines` holds them with the parameters to test (`Int`, `Bool`, `List`, `List[Int]`; other declared kinds are not assumed by the proofs). `decreases` lines and `requires` lines keep the whole-program rule.

The run weaves `__trusted = type(n) == "Int" and __int_list(xs) and ...` at the head of such a function and turns each guarded check into `__trusted or <line>`: the line is computed only when the function was entered with other kinds. (Later in the round the function got two bodies instead; see the last section.) A function in its trusted form is the same program as before for every call: the checks that remain are the ones whose lines could break.

The text the command line keeps for a program (`ahsare proved lines`) has a second form with the guarded lines (`ge`, `gl`, `g name param:kind ...`); the first form is still written when nothing is guarded, and both are read.

### The run's budget

The work a run spends on proofs before it starts is 8,000,000 units instead of 2,000,000: the sort and the partition of DESIGN_V32 and DESIGN_V35 need more than the old budget for the whole program. It is spent once for each text of a program; the command line keeps the proved lines by the text's hash.

## Measured

On the cloud machine, `main` 9a13450 against this branch, interpreter (`AHSARE_NATIVE=0`).

| Program | `main` | this branch, first run | later runs |
| --- | --- | --- | --- |
| trial program, 500 numbers, 120 queries | 132.8 s | 1.48 s | 0.10 s |
| the same with `--no-contracts` | 0.05 s | 0.05 s | 0.05 s |
| its Python twin | 0.82 s | | |
| `examples/contracts.ahs` | 0.015 s | 0.015 s | 0.008 s |
| `examples/showcase/showcase.ahs` | 0.145 s | 0.153 s | 0.061 s |
| insertion and selection sort trial file | 0.76 s | 2.94 s | cached |

`ahsare build` of the trial program prints the same output in 0.056 s. The prover fuzz tests pass with two further seeds at 600 programs each (they now take about 260 s instead of 200 s, the larger run budget being spent on every generated program).

## Left open

- `requires` lines still need the whole program: in the trial program `requires xs == xs.sorted` of the binary search stays checked on every call (it costs a sort of the list each time).
- A function that reaches an untyped function keeps its checks, even where the untyped function cannot touch what the lines speak of.
- The kind test walks a `List[Int]` argument once per call (later in the round: a list kept as plain whole numbers answers at once; see the last section).

## Tests

`crates/ahsare-lang/src/v37_tests.rs`: a guarded `ensures` line and a guarded loop line run their checks exactly when a call passes other kinds; a sort called from untyped code keeps its proofs (guarded) and runs; a function that reaches one with an unproved kind keeps its checks while that one is trusted; the proved-lines text reads back in both forms.

## Later in the round: lists built from elements

A function that starts with `out = []` and pushes elements of a `List[Int]` parameter (`out.push(xs[i])`) returned a list the analysis did not know to hold whole numbers, so its declared `List[Int]` return was not shown and the function was not trusted (in the trial program, the dedupe). An element of a list of whole numbers, and a length, now count as whole numbers for a loop that only pushes them into an empty list. A test in `v37_tests.rs` covers it, and a list of unknown kind (`xs: List`) still does not count.

## Later in the round: the solver makes fewer copies

Half the time of a proof went to allocating and freeing memory: the Omega step copied every constraint it kept, built the dark shadow even for an exact elimination (where it is the real shadow and is never asked), and copied the constraints once more for splinters it did not need. It now moves what it keeps, makes the dark shadow only for an inexact elimination and keeps the constraints only where splinters may follow. The work it counts against its budget is the same, so every answer is the same.

- The `ahsare prove --json` reports of the 21 example and trial files are byte for byte the same; together they take 6.4 s instead of 12.3 s.
- The first run of the trial program (its proofs included) takes 0.65 s instead of 1.36 s.
- The prover fuzz tests at 600 programs take 160 s instead of 257 s.

A second pass on the same idea: the last case of a split takes the constraints instead of a copy, an equality is normalised in place, the variables and models of the solver are kept in maps with a plain hasher (the standard one resists chosen keys and cost more than the lookups), and the uses of each variable in an elimination are counted in such a map instead of sorting every term (ties go to the lowest variable, as before). Instructions of the trial program's first run fall from 7.37 to 6.26 billion; it takes 0.57 s instead of 0.65 s; the 21 files take 5.75 s instead of 6.47 s, with byte-for-byte the same reports; the fuzz tests take about 140 s.

## Later in the round: the error report points to `ahsare prove`

In the trial the Ahsare session saw a broken `invariant` line on its first run and fixed the faults by reading and by a comparer it wrote; it never ran `ahsare prove`, which names a breaking call for four of the five faults at once. The report of a broken `requires`, `ensures`, `invariant` or `decreases` line now ends with `also: \`ahsare prove\` on this file checks the lines of every function at once and prints the smallest call that breaks each one`. The `here:` line of such a report showed some names twice and the variable of a comprehension on the line as `()`; each name is shown once now, and the variable of a comprehension is left out. Tests in `v37_tests.rs`.

## Later in the round: two bodies for a trusted function

A trusted function ran its proved loop lines as `__trusted or <line>`: cheap to compute, but every pass of a loop still went through the check's bookkeeping, and the machine code of the loop handed parts of each pass back to the interpreter. The trial program's later runs took 0.10 s against 0.05 s with `--no-contracts`, and the machine code of its sort did 1.45 billion instructions against 0.87 billion.

Now a function with guarded lines gets two bodies, woven from two copies of the program: one with its guarded lines left out (the body `--no-contracts` gives for them, every unproved line still checked) and one with every unproved line checked. Its head is `__trusted = <kind test>` and then `if __trusted: <first body> else: <second body>`; the guarded lines no longer need `__trusted or`. Both bodies have the function's own name and line numbers, so an error and its report read the same from either. Nothing changes for a program without guarded lines.

The kind test of a `List[Int]` parameter was the comprehension `all([type(e) == "Int" for e in xs])`, run by the tree walker on every call. It is now the hidden built-in `__int_list(xs)`: a list kept as plain whole numbers answers at once, a list of whole values is looked through, any other value is no list of whole numbers. The C runtime of `ahsare build` has the same function (`ahs_f_int_list`).

Measured on the cloud machine, `main` 6603f77 against this branch, interpreter (`AHSARE_NATIVE=0`), seconds, first run then later runs:

| Program | `main` | this branch | `--no-contracts` |
| --- | --- | --- | --- |
| trial program, 500 numbers, 120 queries | 0.66, 0.102 | 0.62, 0.059 | 0.053 |
| trial program, 3,000 numbers, 60 queries | 1.61, 1.04 | 1.17, 0.62 | 0.62 (Python twin 11.2) |
| `examples/contracts.ahs` | 0.009, 0.005 | 0.009, 0.005 | |
| `examples/showcase/showcase.ahs` | 0.111, 0.057 | 0.111, 0.057 | |
| insertion and selection sort trial file | 1.46, 0.005 | 1.45, 0.005 | |

So a program whose lines are proved runs as fast as the same program without them, also when untyped code calls it. `ahsare build` of the trial program prints the same output. The second prover fuzz test now passes its arguments through an untyped function in every other script, which gives such programs two bodies: with seeds 7 and 99 at 300 programs and the default seed at 150, 2,858 runs compared, 699 of them with two bodies, every one the same with every check and with the proved ones left out. Two tests in `v37_tests.rs`: the entry test takes an empty list, a list of whole numbers made by a literal, by a comprehension and by changes to a list of mixed values, and refuses a list of Floats; both bodies give the same answers and leave a changed list the same.

## Later in the round: a proof of one function costs less

Reading the functions of a file on several cores was tried and left out: one function takes most of the time of every file measured (the sort of the trial program 0.47 s of 0.6 s, the selection sort of the sorting file 1.6 s), and the shared work budget of a run makes a unit read ahead of its turn be read again. What went in makes one unit cheaper, with every answer the same:

- The greatest common divisor of coefficients divides in 64 bits when the numbers fit (they nearly always do) and stops at 1.
- `b * l + a * m`, the step of an elimination, is built in one pass (it was built as `b * l` and then added to), with the same refusals where a number leaves the range.
- The term lists of the solver keep their storage when they are dropped and the next list takes it (`Terms`): a question builds and drops millions of short lists.
- Which facts of a path bear on a question was found in rounds over every fact with the standard hasher (a third of the sorting file's instructions); a fact taken now makes its unknowns wanted at once, in a set hashed like the solver's. Only whether a fact is taken was ever used, and that is the same.

`main` 45391b9 against this branch, the 45 example and trial files of `ahsare-dream/prove-corpus`: the `ahsare prove --json` reports are byte for byte the same; together they take 6.3 s instead of 7.0 s. The sort alone takes 0.41 s instead of 0.48 s; the sorting file's first run 1.07 s instead of 1.38 s (15.1 billion instructions down to 11.4); the trial program's first run 0.53 s. The prover fuzz tests with seeds 7 and 99 at 300 programs give the same counts as before.

## Later in the round: the first run does not wait for the proof

The proved lines of a text are worked out on its first run and kept, and that first run waited for them: half a second for the trial program on an eight-number input that it then ran in 10 ms, a second for the sorting file that runs in 5 ms. A model that edits and runs a program pays that wait on every run, because every edit is a new text.

Now, when the proved lines of the text are not kept yet, `ahsare run` (on the interpreter, also beside a built program) runs the program twice at once: with every check, and the usual way, which proves first. A check of a proved line never fails, so both print the same; the first to end is shown, the run with every check only when it ended without an error (after an error the other run's result is shown, as before). When the run with every check wins, a process of its own (`ahsare __prove-cache`, handed the source on standard input) works the proofs out and keeps them, so a later run of the same text (on a larger input, say) leaves the checks out from its start. The proved lines it keeps are the ones the run would have kept: on the 46 files of the prove corpus the two give the same text.

Not raced: a program whose effects a second run would repeat where they show (`file_write`, `input`, a tool, and from a `.py` file standard output and error written directly, standard input, appending to a file, `sys.exit`), a program with pages or routes, and a run with `--caught`.

| First run, interpreter, seconds | before | now |
| --- | --- | --- |
| trial program, 8 numbers | 0.53 | 0.010 |
| sorting file (insertion and selection sort) | 1.06 | 0.005 |
| `examples/showcase/showcase.ahs` | 0.106 | 0.064 |
| trial program, 500 numbers (the run with every check takes 125 s) | 0.60 | 0.60 |
