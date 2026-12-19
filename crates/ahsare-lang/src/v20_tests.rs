//! Tests for the v20 changes (docs/DESIGN_V20.md): facts about loops `ahsare prove` finds
//! without a line, and `ahsare prove --faults` (what the lines of a proved function notice
//! when its body is changed in small ways).

use super::*;

fn proved(src: &str) -> ProveReport {
    prove_source(src, &ProveOptions::default())
}

fn with_faults(src: &str) -> ProveReport {
    let opts = ProveOptions {
        faults: true,
        ..ProveOptions::default()
    };
    prove_source(src, &opts)
}

fn function<'a>(report: &'a ProveReport, name: &str) -> &'a ProvedFunction {
    assert!(report.error.is_none(), "{:?}", report.error);
    report
        .functions
        .iter()
        .find(|f| f.name == name)
        .unwrap_or_else(|| panic!("no result for `{name}` in {:?}", report.functions))
}

/// Ordinary loops over lists whose `ensures` line needs a fact about the loop nobody wrote.
const NO_LINE_NEEDED: &str = "\
fn count_positive(xs: List[Int]) -> Int:
    ensures result >= 0 and result <= len(xs)
    n = 0
    for x in xs:
        if x > 0:
            n += 1
    return n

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

fn fill(n: Int, v: Int) -> List[Int]:
    requires n >= 0 and n <= 1000
    ensures len(result) == n
    out = []
    for i in 0..n:
        out.push(v)
    return out

fn average(total: Int, count: Int) -> Int:
    requires count > 0
    ensures result * count <= total or total < 0
    return total / count

fn drain(xs: List[Int]) -> Int:
    ensures len(xs) == 0
    n = 0
    while len(xs) > 0:
        decreases len(xs)
        xs.pop()
        n += 1
    return n
";

#[test]
fn loop_facts_are_found_without_a_line() {
    let report = proved(NO_LINE_NEEDED);
    for name in ["count_positive", "reverse", "fill", "average", "drain"] {
        let f = function(&report, name);
        assert_eq!(f.status, "proved", "{name}: {f:?}");
    }
    for name in ["count_positive", "reverse", "fill", "average"] {
        assert!(function(&report, name).no_error, "{name}");
    }
}

const STRONG_AND_WEAK: &str = "\
fn is_even(n: Int) -> Bool:
    ensures result == (n % 2 == 0)
    return n % 2 == 0

fn clamp(x: Int, lo: Int, hi: Int) -> Int:
    requires lo <= hi
    ensures result >= lo and result <= hi
    if x < lo:
        return lo
    if x > hi:
        return hi
    return x

fn count_positive(xs: List[Int]) -> Int:
    ensures result >= 0 and result <= len(xs)
    n = 0
    for x in xs:
        if x > 0:
            n += 1
    return n

fn swap_ends(xs: List[Int]) -> Int:
    requires len(xs) >= 2
    ensures len(xs) == old(len(xs))
    t = xs[0]
    xs[0] = xs[len(xs) - 1]
    xs[len(xs) - 1] = t
    return 0
";

#[test]
fn a_line_that_says_everything_notices_every_fault() {
    let report = with_faults(STRONG_AND_WEAK);
    let faults = function(&report, "is_even").faults.clone().expect("faults");
    assert_eq!((faults.planted, faults.noticed), (3, 3), "{faults:?}");
    assert!(faults.unnoticed.is_empty());
    // Without the flag nothing is planted.
    assert!(function(&proved(STRONG_AND_WEAK), "is_even")
        .faults
        .is_none());
}

#[test]
fn an_unnoticed_fault_comes_with_the_call_that_shows_it() {
    let report = with_faults(STRONG_AND_WEAK);
    let faults = function(&report, "count_positive")
        .faults
        .clone()
        .expect("faults");
    assert_eq!(faults.by_example, 0);
    assert_eq!(faults.planted, faults.noticed + faults.unnoticed.len());
    let told: Vec<String> = faults
        .unnoticed
        .iter()
        .map(|u| {
            format!(
                "{}, {}: {}",
                u.line,
                u.what,
                u.witness.as_deref().unwrap_or("-")
            )
        })
        .collect();
    assert_eq!(
        told,
        [
            "18, `>` became `>=`: then count_positive([0]) returns 1, not 0",
            "18, `0` became `1`: then count_positive([1]) returns 0, not 1",
            "19, the statement was left out: then count_positive([1]) returns 0, not 1",
        ]
    );
    // The lines of the function are not faulted, and `n -= 1` is noticed (`result >= 0`).
    assert_eq!(faults.noticed, 3, "{faults:?}");
}

#[test]
fn a_fault_that_changes_nothing_has_no_call() {
    // `x < lo` and `x <= lo` give the same clamp: no call can tell them apart, and the
    // report says that calls were tried.
    let report = with_faults(STRONG_AND_WEAK);
    let faults = function(&report, "clamp").faults.clone().expect("faults");
    assert_eq!(faults.unnoticed.len(), 2, "{faults:?}");
    for u in &faults.unnoticed {
        assert!(u.tried && u.witness.is_none(), "{u:?}");
    }
}

#[test]
fn what_a_call_leaves_in_its_list_counts() {
    let report = with_faults(STRONG_AND_WEAK);
    let faults = function(&report, "swap_ends")
        .faults
        .clone()
        .expect("faults");
    let left: Vec<&str> = faults
        .unnoticed
        .iter()
        .filter_map(|u| u.witness.as_deref())
        .filter(|w| w.contains("leaves `xs` as"))
        .collect();
    assert!(left.len() >= 2, "{faults:?}");
    assert!(
        faults
            .unnoticed
            .iter()
            .any(|u| u.what == "the statement was left out"),
        "{faults:?}"
    );
}

#[test]
fn faults_are_told_in_text_and_json() {
    let report = with_faults(STRONG_AND_WEAK);
    let text = report.to_text();
    assert!(
        text.contains("faults: all 3 planted faults are noticed by a line"),
        "{text}"
    );
    assert!(
        text.contains("faults: 3 of 6 planted faults are noticed by a line; these are not:"),
        "{text}"
    );
    assert!(
        text.contains("line 18, `>` became `>=`: then count_positive([0]) returns 1, not 0"),
        "{text}"
    );
    assert!(
        text.contains("`<` became `<=`: no call tried gives another result"),
        "{text}"
    );
    let json = report.to_json();
    let f = json["functions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["name"] == "count_positive")
        .unwrap();
    assert_eq!(f["faults"]["planted"], 6);
    assert_eq!(f["faults"]["noticed"], 3);
    let first = &f["faults"]["not_noticed"][0];
    assert_eq!(first["line"], 18);
    assert_eq!(first["change"], "`>` became `>=`");
    assert_eq!(first["tried"], true);
    assert_eq!(
        first["witness"],
        "then count_positive([0]) returns 1, not 0"
    );
}

#[test]
fn a_function_that_calls_itself_is_faulted_as_a_whole() {
    // The changed body calls the changed body: `fact(3)` is 6 * 2, not 3 * 2 * 1 * 2 once.
    let src = "\
fn fact(n: Int) -> Int:
    requires n >= 0 and n <= 15
    ensures result >= 1
    if n == 0:
        return 1
    return n * fact(n - 1)
";
    let report = with_faults(src);
    let faults = function(&report, "fact").faults.clone().expect("faults");
    let base = faults
        .unnoticed
        .iter()
        .find(|u| u.line == 5)
        .expect("the changed `return 1` is not noticed");
    assert_eq!(
        base.witness.as_deref(),
        Some("then fact(0) returns 2, not 1")
    );
}

#[test]
fn faults_are_planted_only_in_proved_functions() {
    let src = "\
fn mean(xs: List[Float]) -> Float:
    requires len(xs) > 0
    ensures result >= min(xs) and result <= max(xs)
    return sum(xs) / len(xs)

fn wrong(x: Int) -> Int:
    ensures result > x
    return x - 1
";
    let report = with_faults(src);
    assert!(function(&report, "mean").faults.is_none());
    assert!(function(&report, "wrong").faults.is_none());
}

#[test]
fn requires_lines_that_allow_no_input_are_said_to() {
    let src = "\
fn pick(xs: List[Int], i: Int) -> Int:
    requires i >= len(xs)
    requires i < len(xs)
    ensures result > 100
    return xs[i]

fn fine(x: Int) -> Int:
    requires x >= 0
    ensures result >= 1
    return x + 1
";
    let report = with_faults(src);
    let pick = function(&report, "pick");
    assert_eq!(pick.status, "proved");
    assert!(pick.no_input);
    // Nothing is planted where nothing can be called.
    assert!(pick.faults.is_none());
    assert!(!function(&report, "fine").no_input);
    let text = report.to_text();
    assert!(
        text.contains("but no input meets the `requires` lines together"),
        "{text}"
    );
    let json = report.to_json();
    assert_eq!(json["functions"][0]["no_input"], true);
    assert!(json["functions"][1].get("no_input").is_none());
}

#[test]
fn an_example_line_notices_what_the_proved_lines_do_not() {
    let src = "\
fn count_positive(xs: List[Int]) -> Int:
    ensures result >= 0 and result <= len(xs)
    example count_positive([0]) == 0
    example count_positive([1]) == 1
    n = 0
    for x in xs:
        if x > 0:
            n += 1
    return n
";
    let report = with_faults(src);
    let faults = function(&report, "count_positive")
        .faults
        .clone()
        .expect("faults");
    assert_eq!(
        (faults.planted, faults.noticed, faults.by_example),
        (6, 3, 3),
        "{faults:?}"
    );
    assert!(faults.unnoticed.is_empty());
    let text = report.to_text();
    assert!(
        text.contains(
            "faults: all 6 planted faults are noticed: 3 by a line, 3 more by an `example` line"
        ),
        "{text}"
    );
    assert_eq!(
        report.to_json()["functions"][0]["faults"]["noticed_by_example"],
        3
    );
    // One example is not enough for all three.
    let fewer = with_faults(&src.replace("    example count_positive([0]) == 0\n", ""));
    let faults = function(&fewer, "count_positive")
        .faults
        .clone()
        .expect("faults");
    assert_eq!((faults.noticed, faults.by_example), (3, 2), "{faults:?}");
    assert!(fewer.to_text().contains(
        "faults: 3 of 6 planted faults are noticed by a line, 2 more by an `example` line; these are not:"
    ));
    assert_eq!(faults.unnoticed.len(), 1);
    assert_eq!(
        faults.unnoticed[0].witness.as_deref(),
        Some("then count_positive([0]) returns 1, not 0")
    );
}

#[test]
fn an_unnoticed_fault_names_the_example_line_that_notices_it() {
    let report = with_faults(STRONG_AND_WEAK);
    let faults = function(&report, "count_positive")
        .faults
        .clone()
        .expect("faults");
    let lines: Vec<&str> = faults
        .unnoticed
        .iter()
        .filter_map(|u| u.example.as_deref())
        .collect();
    assert!(lines.contains(&"count_positive([0]) == 0"), "{lines:?}");
    assert!(report
        .to_text()
        .contains("add: example count_positive([0]) == 0"));
    // A fault that shows only in what is left in a list has no such line.
    let swap = function(&report, "swap_ends")
        .faults
        .clone()
        .expect("faults");
    assert!(swap.unnoticed.iter().any(|u| u
        .witness
        .as_deref()
        .is_some_and(|w| w.contains("leaves"))
        && u.example.is_none()));
}

#[test]
fn example_lines_written_into_the_text_close_the_gap() {
    let report = with_faults(STRONG_AND_WEAK);
    let before = function(&report, "count_positive")
        .faults
        .clone()
        .expect("faults");
    assert!(!before.unnoticed.is_empty());
    let (text, added) = with_example_lines(STRONG_AND_WEAK, &report);
    assert!(added
        .iter()
        .any(|(f, e)| f == "count_positive" && e == "count_positive([0]) == 0"));
    // The lines stand after the lines the function has, with its indentation.
    assert!(
        text.contains(
            "    ensures result >= 0 and result <= len(xs)\n    example count_positive(["
        ),
        "{text}"
    );
    // Nothing else of the text moved.
    let kept: String = text
        .lines()
        .filter(|l| !l.trim_start().starts_with("example "))
        .map(|l| format!("{l}\n"))
        .collect();
    assert_eq!(kept, STRONG_AND_WEAK);
    // Proved again: every added line holds, and the faults it was written for are noticed.
    let again = with_faults(&text);
    assert!(again.examples.iter().all(|e| e.ok), "{:?}", again.examples);
    let after = function(&again, "count_positive")
        .faults
        .clone()
        .expect("faults");
    assert_eq!(after.planted, before.planted);
    assert!(after.by_example >= 1, "{after:?}");
    assert!(
        after.unnoticed.iter().all(|u| u.example.is_none()),
        "{after:?}"
    );
    // A second pass has nothing to add.
    assert!(with_example_lines(&text, &again).1.is_empty());
}

#[test]
fn example_lines_use_the_words_of_the_function() {
    let src = "\
işlev mutlak(n: Int) -> Int:
    sağlar sonuç >= 0 or n < -1000000
    eğer n < 0:
        döndür 0 - n
    döndür n
";
    let report = with_faults(src);
    let (text, added) = with_example_lines(src, &report);
    assert!(!added.is_empty(), "{}", report.to_text());
    assert!(text.contains("\n    örnek mutlak("), "{text}");
    assert!(with_faults(&text).examples.iter().all(|e| e.ok));
}
