//! Tests for the v31 changes (docs/DESIGN_V31.md): `ahsare prove` reads `a.sorted ==
//! b.sorted` as "the same elements, each as many times", follows it through stores, `push`,
//! `pop`, `sort` and `copy`, finds by itself that a loop which only stores elements keeps
//! them, and proves a whole sort: in order and with the elements it was given.

use super::*;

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

/// An insertion sort that says the whole of what it does: the list ends in order and holds
/// what it held. No loop line speaks of the elements being kept: that is found.
const INSERTION: &str = "\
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
";

#[test]
fn an_insertion_sort_is_proved_in_order_and_with_its_elements() {
    all_proved(INSERTION, &["insertion"]);
}

#[test]
fn the_proved_sort_runs_and_sorts() {
    let src = format!("{INSERTION}\nys = [5, 3, 9, 3, -1, 0]\nr = insertion(ys)\nprint(ys)\n");
    let logs = match AhsareInterpreter::from_source_keeping_output(&src) {
        Ok(interp) => interp.logs().to_vec(),
        Err((e, logs)) => panic!("program failed: {e}\nafter output {logs:?}"),
    };
    assert_eq!(logs, vec!["[-1, 0, 3, 3, 5, 9]".to_string()]);
}

/// Moves that keep the elements, in a loop or not.
const MOVES: &str = "\
fn bubble(xs: List[Int]) -> Int:
    ensures xs.sorted == old(xs).sorted
    n = len(xs)
    for i in 0..n:
        for j in 0..n - 1 - i:
            if xs[j] > xs[j + 1]:
                t = xs[j]
                xs[j] = xs[j + 1]
                xs[j + 1] = t
    return 0

fn swap_first(xs: List[Int]) -> List[Int]:
    requires len(xs) >= 2
    ensures result.sorted == xs.sorted
    ys = xs.copy()
    t = ys[0]
    ys[0] = ys[1]
    ys[1] = t
    return ys

fn last_back(xs: List[Int]) -> List[Int]:
    requires len(xs) >= 1
    ensures result.sorted == xs.sorted
    ys = xs.copy()
    v = ys.pop()
    ys.push(v)
    return ys

fn sorted_copy(xs: List[Int]) -> List[Int]:
    ensures result.sorted == xs.sorted
    ensures len(result) == len(xs)
    ys = xs.copy()
    ys.sort()
    return ys

fn maybe_swap(xs: List[Int]) -> Int:
    requires len(xs) >= 2
    ensures xs.sorted == old(xs).sorted
    if xs[0] > xs[1]:
        t = xs[1]
        xs[1] = xs[0]
        xs[0] = t
    return 0
";

#[test]
fn moves_that_keep_the_elements_are_proved_to() {
    all_proved(
        MOVES,
        &[
            "bubble",
            "swap_first",
            "last_back",
            "sorted_copy",
            "maybe_swap",
        ],
    );
}

/// Lines that look right and are not: each gets a call that breaks it.
const LOSSY: &str = "\
fn loses(xs: List[Int]) -> Int:
    ensures xs.sorted == old(xs).sorted
    i = 1
    while i < len(xs):
        if xs[i - 1] > xs[i]:
            xs[i] = xs[i - 1]
        i += 1
    return 0

fn copies_one(xs: List[Int]) -> List[Int]:
    requires len(xs) >= 2
    ensures result.sorted == xs.sorted
    ys = xs.copy()
    ys[0] = ys[1]
    return ys

fn adds_one(xs: List[Int]) -> List[Int]:
    ensures result.sorted == xs.sorted
    ys = xs.copy()
    ys.push(0)
    return ys
";

#[test]
fn a_change_that_loses_an_element_gets_its_counterexample() {
    let report = proved(LOSSY);
    for name in ["loses", "copies_one", "adds_one"] {
        let f = function(&report, name);
        assert_eq!(f.status, "failed", "{name}: {f:?}");
        assert!(f.counterexample.is_some(), "{name}: {f:?}");
    }
}

/// Reads made first inside one side of an `or` count on the other side too: the element
/// read under `j == i or ...` is still the element read after it.
#[test]
fn a_read_made_under_an_or_still_counts_after_it() {
    let src = "\
fn step(xs: List[Int], i: Int, j: Int) -> Int:
    requires j > 0 and j <= i and i < len(xs)
    requires all([xs[a] <= xs[a + 1] for a in 0..j - 1])
    requires j == i or xs[j - 1] <= xs[j + 1]
    ensures j == 1 or xs[j - 2] <= xs[j]
    t = xs[j]
    xs[j] = xs[j - 1]
    xs[j - 1] = t
    return 0
";
    all_proved(src, &["step"]);
}

/// Where two paths meet after an `if`, what each knew of the list's elements is kept.
#[test]
fn what_is_known_of_the_elements_survives_an_if() {
    let src = "\
fn bump(xs: List[Int], flag: Bool) -> Int:
    requires len(xs) > 0
    requires all([v >= 0 for v in xs])
    ensures all([v >= 0 for v in xs])
    if flag:
        xs[0] = xs[0] + 1
    return xs[0]
";
    all_proved(src, &["bump"]);
}

/// A `while` condition runs before the loop lines are checked. A call in it is proved to
/// meet its `requires` line only where the loop lines hold, so with a loop line that does
/// not hold at the loop's entry, that call keeps its check when the program runs.
#[test]
fn a_call_in_a_while_condition_keeps_its_check_behind_an_unproved_loop_line() {
    let src = "\
fn need(x: Int) -> Int:
    requires x >= 2
    return x

fn walk(x: Int, xs: List[Int]) -> Int:
    k = 0
    while k < need(x) and k < 7:
        invariant k > len(xs)
        k += 1
    return k
";
    crate::desugar::set_marks_kept(true);
    let marked = crate::lexer::lex(src).and_then(|t| crate::parser::parse(&t));
    crate::desugar::set_marks_kept(false);
    let lines = crate::prove_report::proved_lines(&marked.expect("the program parses"));
    let text = lines.to_text();
    assert!(!text.lines().any(|l| l == "r 2 need"), "{text}");
    // The run stops at the call, as with every check in place.
    let run = format!("{src}print(walk(-3, [1]))\n");
    crate::desugar::set_contracts_checked(true);
    crate::desugar::set_proved_skipped(true);
    let result = AhsareInterpreter::from_source_keeping_output(&run);
    crate::desugar::set_proved_skipped(false);
    let message = match result {
        Ok(interp) => panic!("expected the requirement to stop it: {:?}", interp.logs()),
        Err((e, _)) => e.to_string(),
    };
    assert!(message.contains("Requirement not met"), "{message}");
}
