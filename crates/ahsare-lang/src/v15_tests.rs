//! Tests for the v15 changes (docs/DESIGN_V15.md): loop lines (`invariant`, `decreases`),
//! the type `List[Int]`, `ahsare prove` (contract and loop lines proved for every input),
//! and the run-time checks that proved lines no longer need.
//!
//! [`NATIVE_PROGRAMS`] and [`NATIVE_ERRORS`] are also compiled by the native differential
//! tests in `aot_dyn_tests.rs`, so every engine must print the same lines for them.

use super::*;
use crate::prove_report::proved_lines;

fn run_until_error(src: &str) -> (Vec<String>, String) {
    let run = run_source(src);
    let error = run.error.map(|e| e.to_string()).unwrap_or_default();
    (run.stdout, error)
}

/// The same, with the checks of proved lines left out.
fn run_trusting_proofs(src: &str) -> (Vec<String>, String) {
    set_proved_skipped(true);
    let out = run_until_error(src);
    set_proved_skipped(false);
    out
}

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

/// The lines whose check `run` and `build` leave out, as text.
fn skipped(src: &str) -> Vec<String> {
    crate::desugar::set_marks_kept(true);
    let marked = crate::lexer::lex(src).and_then(|t| crate::parser::parse(&t));
    crate::desugar::set_marks_kept(false);
    let lines = proved_lines(&marked.expect("the program parses"));
    lines
        .to_text()
        .lines()
        .skip(1)
        .map(str::to_string)
        .collect()
}

/// Programs with loop lines that hold, and the lines they print.
pub(crate) const NATIVE_PROGRAMS: &[(&str, &[&str])] = &[
    // Every kind of loop, both languages, and the four words as ordinary names.
    (
        r#"fn sum_to(n: Int) -> Int:
    requires n >= 0
    ensures result * 2 == n * (n + 1)
    total = 0
    for i in 0..n:
        invariant total * 2 == i * (i + 1)
        total += i + 1
    return total

fn halvings(n: Int) -> Int:
    requires n >= 1
    count = 0
    while n > 1:
        invariant n >= 1 and count >= 0
        decreases n
        n = n / 2
        count += 1
    return count

fn toplam(xs: List[Int]) -> Int:
    t = 0
    for x in xs:
        değişmez x >= 0
        t += x
    return t

fn geri_say(n: Int) -> Int:
    adım = 0
    while n > 0:
        değişmez adım >= 0
        azalır n
        n -= 1
        adım += 1
    return adım

invariant = 3
decreases = [1, 2]
değişmez = invariant + len(decreases)
azalır = "ok"
print(sum_to(10))
print(halvings(1000))
print(toplam([1, 2, 3]))
print(geri_say(4))
print(invariant, decreases, değişmez, azalır)
i = 0
while i < 3:
    invariant i >= 0
    decreases 3 - i
    i += 1
print(i)
"#,
        &["55", "9", "6", "4", "3 [1, 2] 5 ok", "3"],
    ),
    // A loop that never runs a pass, a loop left by `break`, a loop left by `return`.
    (
        r#"fn first_at_least(xs: List[Int], low: Int) -> Int:
    ensures result == -1 or xs[result] >= low
    for i in 0..len(xs):
        invariant i >= 0
        if xs[i] >= low:
            return i
    return -1

fn count_to(n: Int) -> Int:
    k = 0
    while true:
        invariant k >= 0
        if k >= n:
            break
        k += 1
    return k

print(first_at_least([], 3))
print(first_at_least([1, 5, 9], 4))
print(count_to(-2))
print(count_to(3))
"#,
        &["-1", "1", "0", "3"],
    ),
];

/// Programs a broken loop line stops: what they print first, and the error.
pub(crate) const NATIVE_ERRORS: &[(&str, &[&str], &str)] = &[
    (
        r#"fn countdown(n: Int) -> Int:
    steps = 0
    while n > 0:
        invariant n >= 1
        n -= 2
        steps += 1
    return steps

print("start")
print(countdown(4))
print(countdown(5))
"#,
        &["start"],
        "Invariant broken: the loop on line 3 keeps n >= 1 (line 4); here n = 0",
    ),
    (
        r#"fn stuck(n: Int) -> Int:
    k = 0
    while k < n:
        decreases n - k
        if k == 2:
            k += 0
        else:
            k += 1
    return k

print(stuck(2))
print(stuck(3))
"#,
        &["2"],
        "Loop does not get closer to its end: the loop on line 3 has `decreases n - k` (line 4), and that amount did not get smaller in the last pass; here before the pass = 1, after it = 1",
    ),
    (
        r#"fn below(n: Int) -> Int:
    while n != 0:
        azalır n
        n -= 1
    return n

print(below(3))
print(below(-1))
"#,
        &["0"],
        "Loop does not get closer to its end: the loop on line 2 has `decreases n` (line 3), and that amount is below zero at the start of a pass; here n = -1",
    ),
    // Neither `a else b` nor `try` takes a broken loop line.
    (
        r#"fn total(xs: List[Int]) -> Int:
    t = 0
    for x in xs:
        değişmez x >= 0
        t += x
    return t

print(total([1, 2, 3]))
print(total([1, -2, 3]) else -1)
print("not reached")
"#,
        &["6"],
        "Invariant broken: the loop on line 3 keeps x >= 0 (line 4); here x = -2",
    ),
    (
        r#"fn sum_to(n: Int) -> Int:
    total = 0
    for i in 0..n:
        invariant total == i
        total += 1
    return total

fn main():
    print(sum_to(3))
    try:
        print(sum_to(-2))
    except e:
        print("caught")
    for i in 0..4:
        invariant i < 3
        print(i)
"#,
        &["3", "0", "0", "1", "2"],
        "Invariant broken: the loop on line 14 keeps i < 3 (line 15); here i = 3",
    ),
];

#[test]
fn loop_lines_that_hold_change_nothing() {
    for (src, expected) in NATIVE_PROGRAMS {
        let (logs, error) = run_until_error(src);
        assert_eq!(error, "", "{src}");
        assert_eq!(logs, *expected, "{src}");
        // With the proved checks left out the program prints the same.
        assert_eq!(run_trusting_proofs(src), (logs, error), "{src}");
        // And without any check at all.
        set_contracts_checked(false);
        let unchecked = run_until_error(src);
        set_contracts_checked(true);
        assert_eq!(unchecked.0, *expected, "{src}");
    }
}

#[test]
fn a_broken_loop_line_stops_the_program() {
    for (src, printed, message) in NATIVE_ERRORS {
        let (logs, error) = run_until_error(src);
        assert_eq!(logs, *printed, "{src}");
        assert_eq!(error, format!("Runtime error: {message}"), "{src}");
        // A line that does not hold is never proved, so trusting proofs changes nothing.
        assert_eq!(run_trusting_proofs(src), (logs, error), "{src}");
    }
}

#[test]
fn loop_lines_stand_only_at_the_head_of_a_loop_body() {
    for src in [
        "x = 3\ninvariant x > 0\nprint(x)\n",
        "fn f(n: Int) -> Int:\n    decreases n\n    return n\nprint(f(2))\n",
        "for i in 0..3:\n    print(i)\n    invariant i >= 0\n",
        "x = 3\nwhile x > 0: değişmez x >= 0\n",
    ] {
        let (_, error) = run_until_error(src);
        assert!(
            error.contains("lines stand at the head of a loop body"),
            "{error}\n{src}"
        );
    }
    let (_, error) = run_until_error("while true:\n    invariant 1 > 0\n");
    assert!(error.contains("and no body"), "{error}");
}

#[test]
fn a_typed_list_reads_like_a_list() {
    let src = "fn first(xs: List[Int]) -> Int:\n    requires len(xs) > 0\n    return xs[0]\n\nfn pairs(xs: List[List[Int]]) -> Int:\n    return len(xs)\n\nprint(first([4, 5]))\nprint(pairs([[1], [2, 3]]))\n";
    assert_eq!(
        run_until_error(src),
        (vec!["4".into(), "2".into()], String::new())
    );
}

const PROOFS: &str = r#"fn clamp(x: Int, lo: Int, hi: Int) -> Int:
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

fn drifts(n: Int) -> Int:
    requires n >= 0
    while n > 0:
        invariant n >= 1
        n -= 2
    return n
"#;

#[test]
fn prove_settles_lines_for_every_input() {
    let report = proved(PROOFS);
    for name in ["clamp", "bsearch", "sum_to", "gcd"] {
        let f = function(&report, name);
        assert_eq!(f.status, "proved", "{name}: {f:?}");
        assert!(f.no_error, "{name}: {f:?}");
        assert!(
            f.lines.iter().all(|l| l.status == "proved"),
            "{name}: {f:?}"
        );
        assert!(f.counterexample.is_none());
    }
    // A binary search needs no loop line of its own: the facts are found.
    assert_eq!(function(&report, "bsearch").lines.len(), 2);
    // The remainder of a division gets smaller: the loop ends.
    assert!(function(&report, "gcd")
        .lines
        .iter()
        .any(|l| l.kind == "decreases" && l.status == "proved"));
    assert_eq!((report.proved(), report.failed(), report.open()), (4, 2, 0));
    assert!(!report.ok());
}

#[test]
fn a_wrong_line_comes_back_as_a_call_that_was_run() {
    let report = proved(PROOFS);
    let bad = function(&report, "bad_abs");
    assert_eq!(bad.status, "failed");
    let found = bad.counterexample.as_ref().expect("a counterexample");
    assert!(found.call.starts_with("bad_abs(-"), "{}", found.call);
    assert!(
        found.message.starts_with("Guarantee broken"),
        "{}",
        found.message
    );
    // The call really breaks the line.
    let (_, error) = run_until_error(&format!("{PROOFS}\nprint({})\n", found.call));
    assert!(
        error.contains("Guarantee broken: `bad_abs` ensures result >= 0"),
        "{error}"
    );

    let drifts = function(&report, "drifts");
    assert_eq!(drifts.status, "failed");
    let found = drifts.counterexample.as_ref().expect("a counterexample");
    assert!(
        found.message.starts_with("Invariant broken"),
        "{}",
        found.message
    );
    let (_, error) = run_until_error(&format!("{PROOFS}\nprint({})\n", found.call));
    assert!(error.contains("Invariant broken"), "{error}");
}

#[test]
fn the_report_reads_the_same_as_text_and_json() {
    let report = proved(PROOFS);
    let text = report.to_text();
    assert!(
        text.contains("function  proved  clamp: for every Int x, lo, hi that meets `requires`"),
        "{text}"
    );
    assert!(
        text.contains("ensures result >= lo and result <= hi  (line 3)"),
        "{text}"
    );
    assert!(
        text.contains("no such input stops it with an error"),
        "{text}"
    );
    assert!(
        text.contains("function  FAILED  bad_abs: counterexample bad_abs(-"),
        "{text}"
    );
    assert!(
        text.trim_end().ends_with("4 proved, 2 failed, 0 open"),
        "{text}"
    );
    let json = report.to_json().to_string();
    assert!(
        json.contains(&format!("\"prove_report_version\":{PROVE_REPORT_VERSION}")),
        "{json}"
    );
    for key in [
        "\"functions\"",
        "\"status\":\"proved\"",
        "\"status\":\"failed\"",
        "\"counterexample\"",
        "\"no_error\":true",
    ] {
        assert!(json.contains(key), "{key} in {json}");
    }
}

#[test]
fn what_is_not_settled_is_said_to_be_open() {
    // The product of two unknown numbers is beyond the decision procedure.
    let src = "fn area(w: Int, h: Int) -> Int:\n    requires w >= 2 and h >= 2 and w <= 1000 and h <= 1000\n    ensures result % w == 0\n    return w * h\n";
    let report = proved(src);
    let f = function(&report, "area");
    assert_eq!(f.status, "open", "{f:?}");
    assert!(f.counterexample.is_none());
    assert!(report.ok());
}

#[test]
fn an_open_line_after_a_loop_names_the_loop_that_needs_a_line() {
    let src = "fn sum_to(n: Int) -> Int:\n    requires n >= 0\n    ensures result * 2 == n * (n + 1)\n    total = 0\n    for i in 0..n:\n        total += i + 1\n    return total\n";
    let report = proved(src);
    let f = function(&report, "sum_to");
    assert_eq!(f.status, "open");
    assert!(
        f.hints
            .iter()
            .any(|h| h.contains("the loop on line 5 changes `total` and has no `invariant` line")),
        "{:?}",
        f.hints
    );
    // With the line the same function is proved.
    let with_line = src.replace(
        "        total += i + 1",
        "        invariant total * 2 == i * (i + 1)\n        total += i + 1",
    );
    assert_eq!(function(&proved(&with_line), "sum_to").status, "proved");
}

#[test]
fn a_long_script_does_not_stand_in_the_way_of_a_proof() {
    let src = "fn double(n: Int) -> Int:\n    requires n >= 0 and n <= 1000\n    ensures result >= n\n    return n + n\n\nt = 0\nfor i in 0..3000000:\n    t += double(i % 7)\nprint(t)\n";
    let mut opts = ProveOptions::default();
    opts.test.steps = 2_000;
    let report = prove_source(src, &opts);
    assert_eq!(function(&report, "double").status, "proved");
}

#[test]
fn proved_lines_lose_their_check_and_no_others() {
    // Everything proved: both lines of `clamp` go.
    let clamp = "fn clamp(x: Int, lo: Int, hi: Int) -> Int:\n    requires lo <= hi\n    ensures result >= lo and result <= hi\n    if x < lo:\n        return lo\n    if x > hi:\n        return hi\n    return x\n\nprint(clamp(5, 1, 3))\n";
    assert_eq!(skipped(clamp), ["e 3 clamp", "r 2 clamp"]);
    // A call that may break `requires` keeps that check; the proved `ensures` still goes.
    let unknown_call = format!("{clamp}xs = [9, 2]\nprint(clamp(4, xs[0], xs[1]))\n");
    assert_eq!(skipped(&unknown_call), ["e 3 clamp"]);
    let (logs, error) = run_trusting_proofs(&unknown_call);
    assert_eq!(logs, ["3"]);
    assert!(error.contains("Requirement not met"), "{error}");
    // A line that is wrong for some input keeps its check, whatever the script calls.
    let wrong = "fn total(xs: List[Int]) -> Int:\n    t = 0\n    for x in xs:\n        invariant x >= 0\n        t += x\n    return t\n\nprint(total([1, 2, 3]))\nprint(total([1, -2, 3]) else -1)\n";
    assert!(skipped(wrong).is_empty(), "{:?}", skipped(wrong));
    // A value of another kind than the function declares: nothing is left out, because a
    // proof reads a parameter as the kind it is declared to be.
    let mistyped = "fn half(n: Int) -> Int:\n    ensures result * 2 <= n + 1\n    return n / 2\n\nprint(half(7))\nprint(half(7.5))\n";
    assert!(skipped(mistyped).is_empty(), "{:?}", skipped(mistyped));
    assert_eq!(run_trusting_proofs(mistyped), run_until_error(mistyped));
}

#[test]
fn a_line_that_cannot_be_read_is_not_proved() {
    // Reading the `requires` line divides by zero; inside `else` that is the fallback.
    let src = "fn f(x: Int, y: Int) -> Int:\n    requires (y % 0) >= x\n    return 1\n\nprint(f(-4, 5) else -7)\n";
    assert!(skipped(src).is_empty(), "{:?}", skipped(src));
    assert_eq!(run_trusting_proofs(src), run_until_error(src));
    assert_eq!(run_until_error(src).0, ["-7"]);
    // The smallest number has no remainder by -1: not "free of errors in range".
    let rem = "fn r(x: Int) -> Int:\n    ensures result == 0\n    return x % -1\n";
    let report = proved(rem);
    let f = function(&report, "r");
    assert!(!(f.no_error && f.in_range), "{f:?}");
}

#[test]
fn the_proved_lines_survive_being_written_down() {
    let lines = skipped(PROOFS);
    assert!(lines.contains(&"e 3 clamp".to_string()), "{lines:?}");
    let text = format!("ahsare proved lines 1\n{}\n", lines.join("\n"));
    let back = crate::prove_report::ProvedLines::from_text(&text).expect("it parses");
    assert_eq!(back.to_text(), text);
    assert!(crate::prove_report::ProvedLines::from_text("something else").is_none());
    // Lines handed over from an earlier run are used as they are.
    let src = "fn f(n: Int) -> Int:\n    ensures result > n\n    return n\n\nprint(f(1))\n";
    set_proved_skipped(true);
    set_proved_known(Some("ahsare proved lines 1\ne 2 f\n".into()));
    let trusted = run_until_error(src);
    set_proved_known(None);
    let worked_out = run_until_error(src);
    set_proved_skipped(false);
    assert_eq!(trusted, (vec!["1".into()], String::new()));
    assert!(worked_out.1.contains("Guarantee broken"), "{worked_out:?}");
}

/// The bodies of the fenced blocks of `doc` that are marked `lang`.
fn fenced(doc: &str, lang: &str) -> Vec<String> {
    let doc = doc.replace("\r\n", "\n");
    let open = format!("```{lang}\n");
    let mut out = Vec::new();
    let mut rest = doc.as_str();
    while let Some(start) = rest.find(&open) {
        let body = &rest[start + open.len()..];
        let end = body.find("```").expect("closing fence");
        out.push(body[..end].to_string());
        rest = &body[end + 3..];
    }
    out
}

/// The skill folder (`skills/ahsare`) tells a model what `prove` will say. Every program on
/// its pages is run or proved here, so the pages cannot drift from the language.
#[test]
fn the_skill_pages_say_what_the_language_does() {
    let page = include_str!("../../../skills/ahsare/references/language.md");
    let proving = include_str!("../../../skills/ahsare/references/proving.md");
    let mut ran = 0;
    for doc in [page, proving] {
        for block in fenced(doc, "ahsare") {
            let (code, expected) = block
                .split_once("# output:\n")
                .expect("an `# output:` part");
            let expected: Vec<&str> = expected
                .lines()
                .map(|l| l.strip_prefix("# ").unwrap_or(l))
                .collect();
            assert_eq!(
                run_until_error(code),
                (
                    expected.iter().map(|l| l.to_string()).collect(),
                    String::new()
                ),
                "{code}"
            );
            ran += 1;
        }
    }
    let mut proved_functions = 0;
    for block in fenced(proving, "ahsare-prove") {
        let (code, names) = block.rsplit_once("# proved: ").expect("a `# proved:` line");
        let report = proved(code);
        let named: Vec<&str> = names.split_whitespace().collect();
        assert_eq!(
            report
                .functions
                .iter()
                .map(|f| f.name.as_str())
                .collect::<Vec<_>>(),
            named,
            "{code}"
        );
        for f in &report.functions {
            assert_eq!(f.status, "proved", "{}: {f:?}\n{code}", f.name);
            proved_functions += 1;
        }
    }
    assert!(
        ran >= 1 && proved_functions >= 10,
        "{ran} run, {proved_functions} proved"
    );
    // The page's own example is proved as well.
    let example = &fenced(page, "ahsare")[0];
    assert_eq!(function(&proved(example), "largest").status, "proved");
}
