//! Tests for the v23 changes (docs/DESIGN_V23.md): `ahsare prove` reads a line about every
//! element of a list (`all([.. for x in xs])`, `all([.. for j in a..b])`, `xs == xs.sorted`)
//! as a fact about every element, in `requires`, `ensures` and `invariant` lines.

use super::*;
use crate::prove_report::proved_lines;

fn proved(src: &str) -> ProveReport {
    prove_source(src, &ProveOptions::default())
}

fn function<'a>(report: &'a ProveReport, name: &str) -> &'a ProvedFunction {
    assert!(report.error.is_none(), "{:?}", report.error);
    report
        .functions
        .iter()
        .find(|f| f.name == name)
        .unwrap_or_else(|| panic!("no result for `{name}` in {:?}", report.functions))
}

fn all_proved(src: &str, names: &[&str]) {
    let report = proved(src);
    for name in names {
        let f = function(&report, name);
        assert_eq!(f.status, "proved", "{name}: {f:?}");
        assert!(
            f.lines.iter().all(|l| l.status == "proved"),
            "{name}: {f:?}"
        );
    }
}

/// The lines whose run-time check is left out, as `e 4 name` / `r 2 name` / `l 9`.
fn skipped(src: &str) -> Vec<String> {
    crate::desugar::set_marks_kept(true);
    let marked = crate::lexer::lex(src).and_then(|t| crate::parser::parse(&t));
    crate::desugar::set_marks_kept(false);
    let lines = proved_lines(&marked.expect("the program parses"));
    lines.to_text().lines().map(str::to_string).collect()
}

/// A binary search that says the whole of what it does: the list is sorted, and when the
/// answer is -1 the target is nowhere in it.
const BSEARCH: &str = "\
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
";

#[test]
fn a_binary_search_is_proved_to_miss_nothing() {
    let report = proved(BSEARCH);
    let f = function(&report, "bsearch");
    assert_eq!(f.status, "proved", "{f:?}");
    assert!(f.no_error, "{f:?}");
    assert_eq!(f.lines.len(), 5);
    assert!(f.lines.iter().all(|l| l.status == "proved"), "{f:?}");
}

#[test]
fn without_the_sorted_line_the_search_is_not_proved() {
    let src = BSEARCH.replace("    requires xs == xs.sorted\n", "");
    let report = proved(&src);
    let f = function(&report, "bsearch");
    assert_ne!(f.status, "proved", "{f:?}");
    // The run agrees: an unsorted list has the target where the search does not look.
    let c = f.counterexample.as_ref().expect("a counterexample");
    assert!(c.call.starts_with("bsearch(["), "{c:?}");
}

const SEARCHES: &str = "\
fn index_of(xs: List[Int], target: Int) -> Int:
    ensures result >= -1 and result < len(xs)
    ensures result == -1 or xs[result] == target
    ensures result != -1 or all([x != target for x in xs])
    for i in 0..len(xs):
        invariant all([xs[j] != target for j in 0..i])
        if xs[i] == target:
            return i
    return -1

fn all_positive(xs: List[Int]) -> Bool:
    ensures result == all([x > 0 for x in xs])
    for i in 0..len(xs):
        invariant all([xs[j] > 0 for j in 0..i])
        if xs[i] <= 0:
            return false
    return true

fn largest(xs: List[Int]) -> Int:
    requires len(xs) > 0
    ensures all([x <= result for x in xs])
    best = xs[0]
    for i in 1..len(xs):
        invariant all([xs[j] <= best for j in 0..i])
        if xs[i] > best:
            best = xs[i]
    return best

fn is_sorted(xs: List[Int]) -> Bool:
    ensures result == (xs == xs.sorted)
    for i in 1..len(xs):
        invariant all([xs[j] <= xs[j + 1] for j in 0..i - 1])
        if xs[i - 1] > xs[i]:
            return false
    return true

fn find_first(xs: List[Int], t: Int) -> Int:
    requires xs == xs.sorted
    ensures result >= 0 and result <= len(xs)
    ensures all([xs[j] < t for j in 0..result])
    ensures all([xs[j] >= t for j in result..len(xs)])
    lo = 0
    hi = len(xs)
    while lo < hi:
        invariant all([xs[j] < t for j in 0..lo])
        invariant all([xs[j] >= t for j in hi..len(xs)])
        mid = (lo + hi) / 2
        if xs[mid] < t:
            lo = mid + 1
        else:
            hi = mid
    return lo

fn caller(t: Int) -> Int:
    ensures result >= 0 and result <= 4
    return find_first([1, 3, 5, 9], t)
";

#[test]
fn lines_about_every_element_are_proved_for_ordinary_loops() {
    all_proved(
        SEARCHES,
        &[
            "index_of",
            "all_positive",
            "largest",
            "is_sorted",
            "find_first",
            "caller",
        ],
    );
}

const WRITERS: &str = "\
fn zero_all(xs: List[Int]) -> Int:
    ensures all([x == 0 for x in xs])
    for i in 0..len(xs):
        invariant all([xs[j] == 0 for j in 0..i])
        xs[i] = 0
    return 0

fn fill(n: Int, v: Int) -> List[Int]:
    requires n >= 0 and n <= 1000
    ensures len(result) == n
    ensures all([x == v for x in result])
    out = []
    for i in 0..n:
        invariant all([x == v for x in out])
        out.push(v)
    return out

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

fn popped(xs: List[Int]) -> Int:
    requires len(xs) > 0
    requires all([x != 3 for x in xs])
    ensures result != 3
    return xs.pop()
";

#[test]
fn what_holds_of_every_element_follows_a_list_through_writes() {
    all_proved(WRITERS, &["zero_all", "fill", "evens", "ups", "popped"]);
}

/// "Some element": `any([..])` is read as "not every element fails".
const SOME: &str = "\
fn has(xs: List[Int], t: Int) -> Bool:
    ensures result == any([x == t for x in xs])
    for i in 0..len(xs):
        invariant not any([xs[j] == t for j in 0..i])
        if xs[i] == t:
            return true
    return false

fn first_seven(xs: List[Int]) -> Int:
    requires any([x == 7 for x in xs])
    ensures result >= 0 and result < len(xs) and xs[result] == 7
    i = 0
    while xs[i] != 7:
        invariant i >= 0 and i < len(xs)
        invariant any([xs[j] == 7 for j in i..len(xs)])
        i += 1
    return i

fn first_only(xs: List[Int]) -> Bool:
    ensures result == any([x < 0 for x in xs])
    return len(xs) > 0 and xs[0] < 0
";

#[test]
fn a_line_about_some_element_is_proved_or_broken() {
    all_proved(SOME, &["has", "first_seven"]);
    let report = proved(SOME);
    let f = function(&report, "first_only");
    assert_eq!(f.status, "failed", "{f:?}");
}

#[test]
fn a_wrong_line_about_every_element_gets_its_counterexample() {
    let src = "\
fn first(xs: List[Int]) -> Int:
    requires len(xs) > 0
    ensures all([x <= result for x in xs])
    return xs[0]
";
    let report = proved(src);
    let f = function(&report, "first");
    assert_eq!(f.status, "failed", "{f:?}");
    let c = f.counterexample.as_ref().expect("a counterexample");
    assert!(c.call.starts_with("first(["), "{c:?}");
}

/// Lines that look right and are not: each of these functions must stay unproved.
const NOT_SO: &str = "\
fn alias(xs: List[Int], ys: List[Int]) -> Int:
    requires all([y > 0 for y in ys])
    ensures all([y > 0 for y in ys])
    if len(xs) > 0:
        xs[0] = 0
    return 0

fn alias_sorted(xs: List[Int], ys: List[Int]) -> Int:
    requires ys == ys.sorted
    ensures ys == ys.sorted
    xs.push(-5)
    return 0

fn unreadable(xs: List[Int]) -> Int:
    requires xs == xs.sorted
    ensures all([xs[j] <= xs[j + 1] for j in 0..len(xs)])
    return 0

fn clobber(xs: List[Int]) -> Int:
    xs[0] = 99
    return 0

fn after_call(xs: List[Int]) -> Int:
    requires len(xs) > 0
    requires all([x < 5 for x in xs])
    ensures all([x < 5 for x in xs])
    clobber(xs)
    return 0

fn squares(xs: List[Int]) -> Int:
    ensures all([x * x >= 0 for x in xs])
    return 0

fn reassigned(xs: List[Int]) -> Int:
    requires all([x == 1 for x in xs])
    ensures all([x == 1 for x in xs])
    xs = [1, 2]
    return 0

fn grows(xs: List[Int]) -> Int:
    requires all([x > 0 for x in xs])
    ensures all([x > 0 for x in xs])
    n = len(xs)
    for i in 0..n:
        invariant all([x > 0 for x in xs])
        xs.push(xs[i] - 1)
    return 0

fn from_the_end(xs: List[Int]) -> Int:
    requires len(xs) > 0
    requires all([xs[j - 1] >= 0 for j in 1..len(xs)])
    ensures xs[len(xs) - 1] >= 0
    return 0

fn mixed() -> Int:
    ensures result == 0
    ys = []
    for i in 0..3:
        invariant all([y >= 0 for y in ys])
        ys.push(i)
        if i == 1:
            ys.push(\"s\")
    return 0
";

#[test]
fn what_does_not_hold_of_every_element_is_not_proved() {
    let report = proved(NOT_SO);
    for name in [
        "alias",
        "alias_sorted",
        "unreadable",
        "after_call",
        "squares",
        "reassigned",
        "grows",
        "from_the_end",
        "mixed",
    ] {
        let f = function(&report, name);
        assert_ne!(f.status, "proved", "{name}: {f:?}");
    }
    // A line that reads one past the end stops the run: the search for input finds it.
    assert_eq!(function(&report, "unreadable").status, "failed");
}

#[test]
fn an_empty_range_holds_and_a_nested_line_is_read() {
    let src = "\
fn nothing(xs: List[Int]) -> Int:
    ensures all([xs[j] > 100 for j in 5..2])
    return 0

fn no_pair(xs: List[Int]) -> Bool:
    ensures result == all([all([xs[a] != xs[b] or a == b for b in 0..len(xs)]) for a in 0..len(xs)])
    for a in 0..len(xs):
        invariant all([all([xs[c] != xs[b] or c == b for b in 0..len(xs)]) for c in 0..a])
        for b in 0..len(xs):
            invariant all([xs[a] != xs[d] or a == d for d in 0..b])
            if a != b and xs[a] == xs[b]:
                return false
    return true
";
    let report = proved(src);
    assert_eq!(function(&report, "nothing").status, "proved");
    // The nested line is read without harm; proving it is not promised.
    assert_ne!(function(&report, "no_pair").status, "failed");
}

/// A program whose every line is proved: the lines cost nothing when it runs.
const PROGRAM: &str = "\
fn bsearch(xs: List[Int], target: Int) -> Int:
    requires xs == xs.sorted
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

fn evens(n: Int) -> List[Int]:
    requires n >= 0 and n <= 1000000
    ensures result == result.sorted
    out = []
    for i in 0..n:
        invariant all([out[j] == 2 * j for j in 0..len(out)])
        out.push(2 * i)
    return out

xs = evens(20000)
found = 0
for t in 0..20000:
    if bsearch(xs, t) >= 0:
        found += 1
print(found)
";

#[test]
fn proved_lines_about_every_element_are_not_checked_when_the_program_runs() {
    let lines = skipped(PROGRAM);
    for expected in [
        "r 2 bsearch",
        "e 3 bsearch",
        "l 7",
        "l 8",
        "e 20 evens",
        "l 23",
    ] {
        assert!(lines.iter().any(|l| l == expected), "{expected}: {lines:?}");
    }
    // With the checks in, every pass of every search would walk the list: 20,000 searches
    // of 20,000 elements do not end in the time a test has. Left out, the run is short.
    set_proved_skipped(true);
    let run = run_source(PROGRAM);
    set_proved_skipped(false);
    assert!(run.error.is_none(), "{:?}", run.error);
    assert_eq!(run.stdout, vec!["10000".to_string()]);
}

#[test]
fn a_line_that_walks_a_list_counts_its_steps_in_a_test_run() {
    // Not proved (the line is wrong for n >= 5), so input is tried: each call would walk a
    // list of up to a million elements on every pass without the count.
    let src = "\
fn build(n: Int) -> List[Int]:
    requires n >= 0 and n <= 1000000
    ensures len(result) == n
    out = []
    for i in 0..n:
        invariant all([out[j] != 4 for j in 0..len(out)])
        out.push(i)
    return out
";
    let report = proved(src);
    let f = function(&report, "build");
    assert_eq!(f.status, "failed", "{f:?}");
}

#[test]
fn planted_faults_in_a_search_are_noticed_by_the_lines_about_every_element() {
    let opts = ProveOptions {
        faults: true,
        ..ProveOptions::default()
    };
    let with = prove_source(BSEARCH, &opts);
    let faults = function(&with, "bsearch").faults.clone().expect("faults");
    // The same search with none of the lines about every element says less, and notices
    // less.
    let weaker: String = BSEARCH
        .lines()
        .filter(|l| !l.contains("all([") && !l.contains(".sorted"))
        .map(|l| format!("{l}\n"))
        .collect();
    let without = prove_source(&weaker, &opts);
    let fewer = function(&without, "bsearch")
        .faults
        .clone()
        .expect("faults");
    assert_eq!(faults.planted, fewer.planted);
    assert!(faults.noticed > fewer.noticed, "{faults:?} {fewer:?}");
    assert!(faults.noticed + 2 >= faults.planted, "{faults:?}");
}

/// A search written as `for x in xs`, with no line about the loop: what the loop passed
/// is found by itself.
const WALKS: &str = "\
fn contains(xs: List[Int], t: Int) -> Bool:
    ensures result == any([x == t for x in xs])
    for x in xs:
        if x == t:
            return true
    return false

fn first_neg(xs: List[Int]) -> Int:
    ensures result >= -1 and result < len(xs)
    ensures result == -1 or xs[result] < 0
    ensures result != -1 or all([x >= 0 for x in xs])
    i = 0
    for x in xs:
        if x < 0:
            return i
        i += 1
    return -1

fn all_small(xs: List[Int], cap: Int) -> Bool:
    ensures result == all([x <= cap for x in xs])
    for x in xs:
        if x > cap:
            return false
    return true

fn found_flag(xs: List[Int], t: Int) -> Bool:
    ensures result or all([x != t for x in xs])
    found = false
    for x in xs:
        if x == t:
            found = true
            break
    return found
";

#[test]
fn a_walk_that_leaves_early_is_proved_without_a_loop_line() {
    all_proved(WALKS, &["contains", "first_neg", "all_small", "found_flag"]);
}

#[test]
fn what_a_walk_skips_or_changes_is_not_taken_for_none_so_far() {
    let src = "\
fn skips(xs: List[Int], t: Int) -> Bool:
    ensures result or all([x != t for x in xs])
    n = 0
    for x in xs:
        n += 1
        if n == 2:
            continue
        if x == t:
            return true
    return false

fn moves(xs: List[Int], t: Int) -> Bool:
    ensures result or all([x != t for x in xs])
    for x in xs:
        if x == t:
            return true
        t += 1
    return false

fn leaves_quietly(xs: List[Int], t: Int) -> Bool:
    ensures result == any([x == t for x in xs])
    for x in xs:
        if x == t:
            break
    return false
";
    let report = proved(src);
    for name in ["skips", "moves"] {
        let f = function(&report, name);
        assert_ne!(f.status, "proved", "{name}: {f:?}");
    }
    assert_eq!(function(&report, "leaves_quietly").status, "failed");
}

/// `while` loops with no `decreases` line whose end is read off their condition.
const ENDS: &str = "\
fn digits(n: Int) -> Int:
    requires n >= 0
    ensures result >= 1
    count = 1
    while n >= 10:
        n = n / 10
        count += 1
    return count

fn gcd(a: Int, b: Int) -> Int:
    requires a > 0 and b >= 0
    ensures result > 0
    while b != 0:
        invariant a > 0 and b >= 0
        t = a % b
        a = b
        b = t
    return a

fn drain(xs: List[Int]) -> Int:
    ensures len(xs) == 0
    while len(xs) > 0:
        xs.pop()
    return 0

fn stuck(n: Int) -> Int:
    requires n >= 0
    ensures result >= 0
    i = 0
    while i < n:
        i = i
    return i

fn collatz(n: Int) -> Int:
    requires n >= 1 and n <= 1000
    ensures result >= 0
    steps = 0
    while n != 1:
        if n % 2 == 0:
            n = n / 2
        else:
            n = 3 * n + 1
        steps += 1
    return steps
";

#[test]
fn a_while_loop_is_shown_to_end_without_a_decreases_line() {
    let report = proved(ENDS);
    let ends = |name: &str| -> Vec<String> {
        function(&report, name)
            .loops_end
            .iter()
            .map(|l| l.amount.clone())
            .collect()
    };
    assert_eq!(ends("digits"), ["n - 9"]);
    assert_eq!(ends("gcd"), ["b"]);
    assert_eq!(ends("drain"), ["len(xs)"]);
    // A loop that does not end, and one nobody knows to end, get no such line.
    assert!(ends("stuck").is_empty());
    assert!(ends("collatz").is_empty());
    assert!(report.to_text().contains(
        "the `while` loop on line 5 ends: `n - 9` is 0 or more and smaller after every pass"
    ));
    // The binary search of this round: `hi - lo`.
    let report = proved(BSEARCH);
    let f = function(&report, "bsearch");
    assert_eq!(f.loops_end.len(), 1);
    assert_eq!(f.loops_end[0].amount, "hi - lo");
    assert!(report.to_json()["functions"][0]["loops_end"][0]["amount"] == "hi - lo");
}

#[test]
fn a_loop_line_about_an_unknown_range_is_not_taken_as_true() {
    // Found by the random tests: `b` walks a range whose end is not a number the analysis
    // reads, and one pass pushes twice, so the line is wrong.
    let src = "\
fn f(xs: List, x: Int) -> Int:
    ensures result != 12345
    a = xs[x]
    ys = []
    for b in 0..min(2 + a, 6):
        invariant len(ys) == b
        ys.push(1)
        if b == 3: ys.push(1)
    return 0
";
    let report = proved(src);
    let f = function(&report, "f");
    let line = f.lines.iter().find(|l| l.kind == "invariant").unwrap();
    assert_ne!(line.status, "proved", "{f:?}");
}

#[test]
fn a_call_that_may_overflow_takes_the_callers_in_range_claim_away() {
    // Found by the random tests: `g` is proved but its sum may leave 64 bits; `f` called it
    // and was said to keep every number inside 64 bits.
    let src = "\
fn g(x: Int) -> Int:
    ensures result != -12345
    b = 1
    b += x
    return 0

fn f(x: Int) -> Int:
    requires x >= 2
    ensures result == 5
    a = g(x)
    return 5
";
    let report = proved(src);
    for name in ["g", "f"] {
        let f = function(&report, name);
        assert_eq!(f.status, "proved", "{name}");
        assert!(!f.in_range, "{name}: {f:?}");
    }
}
