# Getting a line proved

Every program here is proved as it stands (`ahsare prove` says `proved` for each function). The blocks are checked by the test suite.

`ahsare prove` and `ahsare test` run the program's top-level statements once first. When those stop with an error (the input file is not there, or a line breaks on the program's own input), the report opens with a `note:` line naming that error, and the functions are proved and tried without the top-level statements: the definitions and the plain values such as `LIMIT = 3` are kept. So a program that reads `input.txt` can be proved anywhere.

## No loop line needed

A search with an early return, a count over a list, and a list built one element a pass:

```ahsare-prove
fn index_of(xs: List[Int], target: Int) -> Int:
    ensures result >= -1 and result < len(xs)
    ensures result == -1 or xs[result] == target
    for i in 0..len(xs):
        if xs[i] == target:
            return i
    return -1

fn count_positive(xs: List[Int]) -> Int:
    ensures result >= 0 and result <= len(xs)
    n = 0
    for x in xs:
        if x > 0:
            n += 1
    return n

fn fill(n: Int, v: Int) -> List[Int]:
    requires n >= 0 and n <= 1000
    ensures len(result) == n
    out = []
    for i in 0..n:
        out.push(v)
    return out
# proved: index_of count_positive fill
```

## Texts

The length of a text is followed like the length of a list: a literal, `a + b`, one character `s[i]` (a text of length 1), a slice `s[a..b]` (never longer than `s`, and never an error: its ends are clamped), `s.chars` (as many characters as `len(s)`, each a text of length 1; `for ch in s` walks the same characters), `trim()` (never longer; `upper()` and `lower()` may be longer: `"ß".upper()` is `"SS"`). Reading `s[i]` is proved to stay inside the text where the lines or the conditions say so. `s.find(t)` is -1 or a place where `t` fits, `s.count(t)` is at most `len(s) + 1`, `s.split()` and `s.lines()` have at most `len(s)` texts and `s.split(",")` at least one and at most `len(s) + 1`, each piece no longer than `s`, `reversed(s)` is as long as `s`, `sorted(s)` holds its `len(s)` characters, and `" ".join(s.chars)` is `2 * len(s) - 1` long for a text that is not empty. What a text holds is not followed: a line about its characters stays open and is tested.

```ahsare-prove
fn pad(s: Str, w: Int) -> Str:
    requires w >= 0
    ensures len(result) >= len(s) and len(result) >= w
    out = s
    while len(out) < w:
        invariant len(out) >= len(s)
        out = out + " "
    return out

fn initials(a: Str, b: Str) -> Str:
    requires len(a) > 0 and len(b) > 0
    ensures len(result) == 2
    return a[0] + b[0]

fn count_char(s: Str, c: Str) -> Int:
    ensures result >= 0 and result <= len(s)
    n = 0
    for i in 0..len(s):
        if s[i] == c:
            n += 1
    return n

fn count_digits(s: Str) -> Int:
    ensures result >= 0 and result <= len(s)
    n = 0
    for ch in s:
        if "0123456789".contains(ch):
            n += 1
    return n
# proved: pad initials count_char count_digits
```

## The loop's idea as an `invariant` line

What the loop has built so far, in terms of the counter. At the end the counter is the bound, and the `ensures` line follows:

```ahsare-prove
fn sum_to(n: Int) -> Int:
    requires n >= 0
    ensures result * 2 == n * (n + 1)
    total = 0
    for i in 0..n:
        invariant total * 2 == i * (i + 1)
        total += i + 1
    return total

fn power(base: Int, exp: Int) -> Int:
    requires exp >= 0 and exp <= 10 and base >= 0 and base <= 10
    ensures result >= 1 or base == 0
    r = 1
    for i in 0..exp:
        invariant r >= 1 or base == 0
        r = r * base
    return r
# proved: sum_to power
```

## Why a `while` loop ends

When the condition compares two amounts and their difference gets smaller every pass, `prove` finds that by itself and says ``the `while` loop on line 5 ends: `n - 9` is 0 or more and smaller after every pass``. Otherwise `decreases` names a whole number that cannot go below zero and gets smaller on every pass:

```ahsare-prove
fn digits(n: Int) -> Int:
    requires n >= 0
    ensures result >= 1
    count = 1
    while n >= 10:
        invariant count >= 1
        decreases n
        n = n / 10
        count += 1
    return count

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
# proved: digits gcd
```

## Calling a function with lines

The caller is proved from the lines of what it calls, not from its body. So give a helper an `ensures` line that says what its callers need:

```ahsare-prove
fn clamp(x: Int, lo: Int, hi: Int) -> Int:
    requires lo <= hi
    ensures result >= lo and result <= hi
    if x < lo:
        return lo
    if x > hi:
        return hi
    return x

fn percent(part: Int, whole: Int) -> Int:
    requires whole > 0 and part >= 0 and part <= 1000000 and whole <= 1000000
    ensures result >= 0 and result <= 100
    return clamp(part * 100 / whole, 0, 100)
# proved: clamp percent
```

## A list that is changed in place

`old(len(xs))` is the length on entry. Writes to elements keep the length; that is found without a line:

```ahsare-prove
fn reverse(xs: List[Int]) -> Int:
    ensures len(xs) == old(len(xs))
    i = 0
    j = len(xs) - 1
    while i < j:
        decreases j - i
        t = xs[i]
        xs[i] = xs[j]
        xs[j] = t
        i += 1
        j -= 1
    return 0
# proved: reverse
```

## Every element

`all([..])`, `any([..])` and `xs == xs.sorted` in a line are statements about all elements. In a loop, say what holds of the part already passed, in terms of the counter; at the end the counter is the length and the `ensures` line follows:

```ahsare-prove
fn find(xs: List[Int], target: Int) -> Int:
    ensures result >= -1 and result < len(xs)
    ensures result == -1 or xs[result] == target
    ensures result != -1 or all([x != target for x in xs])
    for i in 0..len(xs):
        invariant all([xs[j] != target for j in 0..i])
        if xs[i] == target:
            return i
    return -1

fn has(xs: List[Int], t: Int) -> Bool:
    ensures result == any([x == t for x in xs])
    for i in 0..len(xs):
        invariant not any([xs[j] == t for j in 0..i])
        if xs[i] == t:
            return true
    return false

fn contains(xs: List[Int], t: Int) -> Bool:
    ensures result == any([x == t for x in xs])
    for x in xs:
        if x == t:
            return true
    return false

fn largest(xs: List[Int]) -> Int:
    requires len(xs) > 0
    ensures all([x <= result for x in xs])
    best = xs[0]
    for i in 1..len(xs):
        invariant all([xs[j] <= best for j in 0..i])
        if xs[i] > best:
            best = xs[i]
    return best
# proved: find has contains largest
```

A binary search needs a sorted list and one line per side of what is left:

```ahsare-prove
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
# proved: bsearch
```

A function that builds or changes a list says what each element is. That the result is sorted follows from it, or is kept from pass to pass:

```ahsare-prove
fn evens(n: Int) -> List[Int]:
    requires n >= 0 and n <= 1000000
    ensures len(result) == n
    ensures result == result.sorted
    out = []
    for i in 0..n:
        invariant all([out[j] == 2 * j for j in 0..len(out)])
        out.push(2 * i)
    return out

fn ups(n: Int) -> List[Int]:
    requires n >= 0 and n <= 50
    ensures result == result.sorted
    out = []
    for i in 0..n:
        invariant out == out.sorted
        invariant len(out) == 0 or out[len(out) - 1] <= i
        out.push(i + 1)
    return out

fn zero_all(xs: List[Int]) -> Int:
    ensures all([x == 0 for x in xs])
    for i in 0..len(xs):
        invariant all([xs[j] == 0 for j in 0..i])
        xs[i] = 0
    return 0
# proved: evens ups zero_all
```

`a.sorted == b.sorted` says two lists hold the same elements, each as many times. A sort says both halves of what it does: in order, and with the elements it was given. That a loop which only stores elements (swaps) keeps them is found without a line; the order needs its loop lines:

```ahsare-prove
fn insertion(xs: List[Int]) -> Int:
    ensures xs == xs.sorted
    ensures xs.sorted == old(xs).sorted
    i = 1
    while i < len(xs):
        invariant i >= 1
        invariant all([xs[a] <= xs[a + 1] for a in 0..i - 1])
        j = i
        while j > 0 and xs[j - 1] > xs[j]:
            invariant j >= 0 and j <= i and i < len(xs)
            invariant all([xs[a] <= xs[a + 1] for a in 0..j - 1])
            invariant all([xs[a] <= xs[a + 1] for a in j..i])
            invariant j == i or j == 0 or xs[j - 1] <= xs[j + 1]
            t = xs[j]
            xs[j] = xs[j - 1]
            xs[j - 1] = t
            j -= 1
        i += 1
    return 0

fn sorted_copy(xs: List[Int]) -> List[Int]:
    ensures result.sorted == xs.sorted
    ys = xs.copy()
    ys.sort()
    return ys
# proved: insertion sorted_copy
```

A swap under an `if` keeps the elements too, so a partition is proved whole: where it splits, both sides, and the elements it was given:

```ahsare-prove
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
# proved: partition
```

| Seen | Cause | Write |
| --- | --- | --- |
| `FAILED` with a short list, and the message is an index error on the line itself | The line reads outside the list: `all([xs[j] <= xs[j + 1] for j in 0..len(xs)])`. | The range that can be read: `0..len(xs) - 1`. |
| `open    ensures ... all([x != t for x in xs])` after a `for x in xs:` loop | "None of the elements passed" is found only for an `if cond:` that returns or breaks, reads the element and names the loop does not change. | Leave by `if x == t: return ...` or `break`; otherwise `for i in 0..len(xs):` and `invariant all([xs[j] != t for j in 0..i])`. |
| `open    ensures all([x * x >= 0 for x in xs])` | Computing the line could leave 64 bits. | Bound the elements in a `requires` line. |
| a run that got slow after such a line was added | The line is open, so it is checked on every call or pass, and each check walks the list. | Get it proved (then it is not checked), or drop it. |

## Lines that say too little

A proved line is true of the function. It does not have to say much. `ahsare prove file.ahs --faults` plants small faults in every proved function and lists the ones no line notices, each with a call that gives another result than the original.

| Seen | Cause | Write |
| --- | --- | --- |
| ``line 5, `>` became `>=`: then count_positive([0]) returns 1, not 0`` | The lines bound the result (`result <= len(xs)`) and do not say what is counted. | An `example` line with that call: `example count_positive([0]) == 0`. |
| ``line 9, the statement was left out: then swap([1, 2]) leaves `xs` as [1, 1], not [2, 1]`` | The lines say the list keeps its length and nothing about what is in it. | `ensures xs[0] == old(xs[len(xs) - 1])`. |
| ``line 3, `0` became `1`: then index_of([2, 1], 2) returns -1, not 0`` | `result == -1` is always allowed, so a search that finds nothing is proved too. | An `example` line with that call. |
| ``line 4, `<` became `<=`: no call tried gives another result`` | Both forms are the same function. | Nothing. |

Planted are: a comparison turned into its neighbour (`<` and `<=`, `==` and `!=`), `+` and `-` swapped, `and` and `or` swapped, a whole number raised by one, `+=` and `-=` swapped, and a statement that only changes something left out. At most 40 per function. The lines themselves are not changed.

## What stays open

| Line | Why | Instead |
| --- | --- | --- |
| about what a text holds, a Float, a map or a record (`ensures result >= min(xs)` for `List[Float]`) | the analysis follows whole numbers, Bools, lists of whole numbers and the lengths of texts | keep the line: it is checked at run time and tested by `ahsare test` |
| "every element is ..." for a list of text, Floats or records | lines about every element are proved for lists of whole numbers | keep the line: it is checked at run time |
| "the same elements" for a list built by `push` into another list (a reversal) | the count is followed through stores and through a loop that only stores at an index | build it with `copy()` and swaps, or keep the line as a run-time check |
| a product of two unknown numbers (`ensures result % w == 0` for `w * h`) | only sums and a few facts about products are decided | bound the inputs, or state the fact another way |
| a function that calls itself | its lines are used for the calls inside, but nothing shows that the calls end | a loop with a `decreases` line |

An open line is not a wrong line. It stays a run-time check, and the report says how many test calls found no counterexample.
