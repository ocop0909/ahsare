# Getting a line proved

Every program here is proved as it stands (`ahsare prove` says `proved` for each function). The blocks are checked by the test suite.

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

`decreases` names a whole number that cannot go below zero and gets smaller on every pass:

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
| about text, a Float, a map or a record (`ensures result >= min(xs)` for `List[Float]`) | the analysis follows whole numbers, Bools and lists of whole numbers | keep the line: it is checked at run time and tested by `ahsare test` |
| "every element is ..." or "the list is sorted" | a line cannot yet speak of all elements | state what you can about lengths, indexes and the result |
| a product of two unknown numbers (`ensures result % w == 0` for `w * h`) | only sums and a few facts about products are decided | bound the inputs, or state the fact another way |
| a function that calls itself | its lines are used for the calls inside, but nothing shows that the calls end | a loop with a `decreases` line |

An open line is not a wrong line. It stays a run-time check, and the report says how many test calls found no counterexample.
