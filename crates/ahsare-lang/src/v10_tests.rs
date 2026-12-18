//! Tests for the v10 changes (docs/DESIGN_V10.md): contract lines in a function head
//! (`requires`, `ensures`, `example`), the check of calls with literal arguments before the
//! program runs, and the counterexample search behind `ahsare test`.
//!
//! [`NATIVE_PROGRAMS`] and [`NATIVE_ERRORS`] are also compiled by the native differential
//! tests in `aot_dyn_tests.rs`, so every engine must print the same lines for them.

use super::*;

fn run(src: &str) -> Result<Vec<String>, String> {
    let run = run_source(src);
    match run.error {
        None => Ok(run.stdout),
        Some(e) => Err(e.to_string()),
    }
}

/// What the program printed before it stopped, and the error that stopped it.
fn run_until_error(src: &str) -> (Vec<String>, String) {
    let run = run_source(src);
    let error = run.error.map(|e| e.to_string()).unwrap_or_default();
    (run.stdout, error)
}

fn tested(src: &str) -> TestReport {
    test_source(src, &TestOptions::default())
}

fn function<'a>(report: &'a TestReport, name: &str) -> &'a FunctionResult {
    report
        .functions
        .iter()
        .find(|f| f.name == name)
        .unwrap_or_else(|| panic!("no result for `{name}` in {:?}", report.functions))
}

/// Programs with contract lines that hold, and the lines they print.
pub(crate) const NATIVE_PROGRAMS: &[(&str, &[&str])] = &[
    // `requires` and `ensures` with `result` and `old`, every way out of a function.
    (
        r#"fn clamp(x: Int, lo: Int, hi: Int) -> Int:
    requires lo <= hi
    ensures result >= lo and result <= hi
    if x < lo:
        return lo
    if x > hi:
        return hi
    return x

fn first_pos(xs):
    ensures result == -1 or xs[result] > 0
    for i in 0..len(xs):
        if xs[i] > 0:
            return i
    return -1

fn add_one(xs):
    ensures len(xs) == old(len(xs)) + 1
    xs.push(1)

fn safe_div(a, b):
    ensures result >= -1
    try:
        return a / b
    except e:
        return -1

fn main():
    print(clamp(5, 0, 3), clamp(-2, 0, 3), clamp(2, 0, 3))
    print(first_pos([0, -1, 4]), first_pos([]))
    a = [7]
    add_one(a)
    print(a)
    print(safe_div(6, 3), safe_div(6, 0))
    k = 4
    var total = 0
    for i in 0..k:
        total += clamp(i * 3, 1, 5)
    print(total)
"#,
        &["3 0 2", "2 -1", "[7, 1]", "2 -1", "14"],
    ),
    // The Turkish words, a method, and example lines (not run by a normal run).
    (
        r#"model Hesap:
    bakiye: Int

    fn çek(tutar: Int):
        gerektirir tutar > 0
        gerektirir tutar <= self.bakiye
        sağlar self.bakiye == eski(self.bakiye) - tutar
        self.bakiye -= tutar

fn kare(n: Int) -> Int:
    sağlar sonuç >= 0
    örnek kare(3) == 9
    örnek kare(-2) == 5
    return n * n

örnek kare(0) == 1

h = Hesap(bakiye: 100)
h.çek(30)
print(h.bakiye)
print(kare(-4))
"#,
        &["70", "16"],
    ),
    // The words stay free as names: a program from before this change keeps its meaning.
    (
        r#"fn requires(x):
    return x + 1

fn ensures(x):
    return x * 2

fn pick(result, old):
    example = result + old
    return example

requires = requires(1)
print(requires)
print(ensures(4))
print(pick(2, 3))
result = 5
old = [result]
print(old, result)
"#,
        &["2", "8", "5", "[5] 5"],
    ),
    // A word operator after the name, and a model of that name: still plain expressions.
    (
        r#"model example(a, b)

fn has(requires, xs):
    requires in xs
    requires not in xs
    return example(requires, 2)

p = has(1, [1, 2])
print(p.a + p.b)
"#,
        &["true", "false", "3"],
    ),
];

/// Programs a contract line stops: the lines printed before, and the error message.
pub(crate) const NATIVE_ERRORS: &[(&str, &[&str], &str)] = &[
    (
        r#"fn withdraw(balance: Int, amount: Int) -> Int:
    requires amount > 0
    requires amount <= balance
    return balance - amount

fn main():
    print("start")
    b = 120
    print(withdraw(b, 20))
    try:
        print(withdraw(b, 500))
    except e:
        print("caught")
    print("not reached")
"#,
        &["start", "100"],
        "Requirement not met: `withdraw` requires amount <= balance (line 3); here amount = 500, balance = 120",
    ),
    (
        r#"fn bad_abs(n: Int) -> Int:
    ensures result >= 0
    if n < -5:
        return n
    if n < 0:
        return -n
    return n

fn main():
    print(bad_abs(-3))
    k = -8
    print(bad_abs(k) else 0)
    print("not reached")
"#,
        &["3"],
        "Guarantee broken: `bad_abs` ensures result >= 0 (line 2); here result = -8",
    ),
    (
        r#"fn etiket(ad: String) -> String:
    gerektirir len(ad) > 0
    sağlar len(sonuç) == len(ad) + 2
    return "[" + ad + "]"

fn main():
    print(etiket("a"))
    boş = ""
    print(etiket(boş))
"#,
        &["[a]"],
        "Requirement not met: `etiket` requires len(ad) > 0 (line 2); here ad = \"\"",
    ),
];

#[test]
fn contract_lines_that_hold_change_nothing() {
    for (src, expected) in NATIVE_PROGRAMS {
        assert_eq!(run(src).unwrap(), *expected, "{src}");
    }
}

#[test]
fn a_broken_line_stops_the_program_and_cannot_be_caught() {
    for (src, printed, message) in NATIVE_ERRORS {
        let (logs, error) = run_until_error(src);
        assert_eq!(logs, *printed, "{src}");
        assert_eq!(error, format!("Runtime error: {message}"), "{src}");
    }
}

#[test]
fn a_requirement_points_at_the_call_and_a_guarantee_at_the_return() {
    let (src, _, _) = NATIVE_ERRORS[0];
    let run = run_source(src);
    assert!(run.error.is_some());
    assert_eq!(run.error_line, Some(11), "the calling line");
    let (src, _, _) = NATIVE_ERRORS[1];
    let run = run_source(src);
    assert!(run.error.is_some());
    assert_eq!(run.error_line, Some(4), "the returning line");
}

#[test]
fn a_literal_call_is_refused_before_anything_runs() {
    let src = r#"fn withdraw(balance: Int, amount: Int) -> Int:
    requires amount <= balance
    return balance - amount

print("start")
print(withdraw(120, 500))
"#;
    let (logs, error) = run_until_error(src);
    assert!(logs.is_empty(), "nothing may run: {logs:?}");
    assert!(
        error.contains(
            "Requirement not met: `withdraw` requires amount <= balance (line 2); \
             here amount = 500, balance = 120"
        ),
        "{error}"
    );
    let report = crate::check_report(src, "t.ahs").to_string();
    assert!(
        report.contains("\"ok\":false") && report.contains("\"line\":6"),
        "{report}"
    );

    // Not decided before the run: a line that reads a global, an argument that is not
    // written out.
    for src in [
        "limit = 3\nfn f(n):\n    requires n > limit\n    return n\n\nprint(\"start\")\nprint(f(0))\n",
        "fn f(n):\n    requires n > 0\n    return n\n\nprint(\"start\")\nk = 0\nprint(f(k))\n",
    ] {
        let (logs, error) = run_until_error(src);
        assert_eq!(logs, ["start"], "{src}");
        assert!(error.starts_with("Runtime error: Requirement not met"), "{error}");
    }
}

#[test]
fn contract_lines_only_stand_at_the_head_of_a_function() {
    let err = run("fn f(n):\n    x = n + 1\n    requires n > 0\n    return x\n").unwrap_err();
    assert!(err.contains("requires"), "{err}");
    let err = run("fn f(n):\n    ensures result > 0 and old(n) > 0\n    return n\nprint(result)\n")
        .unwrap_err();
    assert!(err.contains("result"), "{err}");
}

#[test]
fn checks_can_be_switched_off() {
    let (src, _, _) = NATIVE_ERRORS[0];
    set_contracts_checked(false);
    let off = run(src);
    set_contracts_checked(true);
    assert_eq!(off.unwrap(), ["start", "100", "-380", "not reached"]);
    assert!(run(src).is_err());
}

#[test]
fn the_check_report_lists_the_lines_of_a_function() {
    let (src, _) = NATIVE_PROGRAMS[0];
    let json = crate::check_report(src, "t.ahs").to_string();
    assert!(json.contains("\"requires\":[\"lo <= hi\"]"), "{json}");
    assert!(
        json.contains("\"ensures\":[\"result >= lo and result <= hi\"]"),
        "{json}"
    );
    assert!(!json.contains("__pre_"), "{json}");
    // A program without contract lines reports what it reported before.
    let plain = crate::check_report("fn f(n):\n    return n\nprint(f(1))\n", "t.ahs").to_string();
    assert!(
        !plain.contains("requires") && !plain.contains("examples"),
        "{plain}"
    );
}

const STATS: &str = r#"fn clamp(x: Int, lo: Int, hi: Int) -> Int:
    requires lo <= hi
    ensures result >= lo and result <= hi
    example clamp(5, 0, 3) == 3
    if x < lo:
        return lo
    if x > hi:
        return hi
    return x

fn median(xs: List) -> Float:
    ensures result >= min(xs) and result <= max(xs)
    example median([3, 1, 2]) == 2.0
    s = sorted(xs)
    n = len(s)
    if n % 2 == 1:
        return float(s[n / 2])
    return (s[n / 2 - 1] + s[n / 2]) / 2.0

fn bad_abs(n: Int) -> Int:
    ensures result >= 0
    example bad_abs(-3) == 3
    example bad_abs(4) == 5
    if n < -5:
        return n
    if n < 0:
        return -n
    return n

fn main():
    print(clamp(5, 0, 3))
"#;

#[test]
fn the_search_finds_the_input_that_breaks_a_function() {
    let report = tested(STATS);
    assert!(report.error.is_none(), "{:?}", report.error);
    assert!(!report.ok());

    let examples: Vec<(usize, bool)> = report.examples.iter().map(|e| (e.line, e.ok)).collect();
    assert_eq!(examples, [(4, true), (13, true), (22, true), (23, false)]);
    let wrong = &report.examples[3];
    assert_eq!(wrong.function.as_deref(), Some("bad_abs"));
    assert_eq!(wrong.sides, Some(("4".to_string(), "5".to_string())));

    let clamp = function(&report, "clamp");
    assert_eq!((clamp.status, clamp.calls), ("ok", 300));
    assert!(
        clamp.rejected > 0,
        "some made-up input must break `lo <= hi`"
    );

    // An empty list is allowed by `median`'s lines and stops it: found and cut down.
    let median = function(&report, "median");
    assert_eq!(median.status, "failed");
    let found = median.counterexample.as_ref().unwrap();
    assert_eq!((found.call.as_str(), found.kind), ("median([])", "error"));

    let bad = function(&report, "bad_abs");
    let found = bad.counterexample.as_ref().unwrap();
    assert_eq!(found.kind, "guarantee");
    assert!(found
        .message
        .starts_with("Guarantee broken: `bad_abs` ensures result >= 0"));
    assert!(found.call.starts_with("bad_abs(-"), "{}", found.call);
    assert_eq!(found.line, Some(25));

    // The program's own entry function is not called and nothing it prints is kept.
    let text = report.to_text();
    assert!(
        text.contains("median([])") && text.contains("bad_abs(-"),
        "{text}"
    );
}

#[test]
fn the_search_is_the_same_for_the_same_seed() {
    let a = tested(STATS).to_json();
    let b = tested(STATS).to_json();
    assert_eq!(a, b);
    let other = test_source(
        STATS,
        &TestOptions {
            seed: 7,
            calls: 50,
            ..TestOptions::default()
        },
    );
    // Edge values come first and may take up to twice the asked number of calls.
    let calls = function(&other, "clamp").calls;
    assert!((50..=100).contains(&calls), "{calls}");
    assert_eq!(function(&other, "median").status, "failed");
    assert_eq!(other.to_json()["seed"], 7);
}

#[test]
fn a_call_that_breaks_another_function_is_a_counterexample() {
    let src = r#"fn half(n: Int) -> Int:
    requires n % 2 == 0
    ensures result * 2 == n
    return n / 2

fn quarter(n: Int) -> Int:
    requires n % 2 == 0
    return half(half(n))
"#;
    let report = tested(src);
    assert_eq!(function(&report, "half").status, "ok");
    let found = function(&report, "quarter").counterexample.clone().unwrap();
    assert_eq!(found.kind, "requirement");
    assert!(
        found.message.contains("`half` requires n % 2 == 0"),
        "{}",
        found.message
    );
}

#[test]
fn what_cannot_be_tested_is_skipped_with_the_reason() {
    let src = r#"model Point:
    x: Int

fn shift(p: Point, by: Int) -> Int:
    requires by > 0
    return p.x + by

fn untyped(a):
    requires a > 0
    return a

fn writes(n: Int) uses FS:
    requires n > 0
    return n

fn never(n: Int) -> Int:
    requires n > 0
    var i = 0
    while true:
        i += 1
    return i

fn own_error(n: Int) -> Int:
    requires n >= 0
    if n > 3:
        raise "too many"
    return n
"#;
    let report = test_source(
        src,
        &TestOptions {
            steps: 2_000,
            calls: 40,
            ..TestOptions::default()
        },
    );
    for name in ["shift", "untyped", "writes"] {
        let f = function(&report, name);
        assert_eq!(f.status, "skipped", "{name}");
        assert!(f.reason.is_some(), "{name}");
    }
    assert!(function(&report, "untyped")
        .reason
        .as_ref()
        .unwrap()
        .contains("a: Int"));
    // No call came to an end: reported, not passed over.
    let never = function(&report, "never");
    assert_eq!(never.status, "failed");
    let note = never.counterexample.as_ref().unwrap().note.clone().unwrap();
    assert!(note.contains("came to an end"), "{note}");
    // A function's own `raise` is an answer, not a fault.
    let own = function(&report, "own_error");
    assert_eq!(own.status, "ok");
    assert!(own.raised > 0);
}

#[test]
fn a_program_that_does_not_start_is_reported() {
    let report = tested("fn f(n: Int):\n    requires n > 0\n    return n +\n");
    assert!(report.error.is_some());
    assert!(!report.ok());
    // A program without contract lines has nothing to test and passes.
    let report = tested("fn f(n):\n    return n\nprint(f(1))\n");
    assert!(report.ok());
    assert!(report.functions.is_empty() && report.examples.is_empty());
}
