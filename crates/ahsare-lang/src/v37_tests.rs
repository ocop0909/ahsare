//! Tests for the v37 changes (docs/DESIGN_V37.md): a run leaves out the checks of the lines
//! proved for a function whose reach is sound, though another part of the program is not
//! shown to pass the declared kinds. Such a function tests the kinds of its arguments on
//! entry, and a call that passes other kinds runs every check.

use super::*;

fn run_until_error(src: &str) -> (Vec<String>, String) {
    let run = run_source(src);
    let error = run.error.map(|e| e.to_string()).unwrap_or_default();
    (run.stdout, error)
}

/// Runs `src` leaving out the checks of the lines in `known` (a proved-lines text).
fn run_with_known(src: &str, known: &str) -> (Vec<String>, String) {
    set_proved_skipped(true);
    set_proved_known(Some(known.to_string()));
    let out = run_until_error(src);
    set_proved_known(None);
    set_proved_skipped(false);
    out
}

/// What a run of `src` works out by itself.
fn worked_out(src: &str) -> crate::prove_report::ProvedLines {
    set_proved_skipped(true);
    set_proved_known(None);
    let _ = run_until_error(src);
    set_proved_skipped(false);
    let text = take_proved_found().expect("the run proved its lines");
    crate::prove_report::ProvedLines::from_text(&text).expect("the text reads back")
}

#[test]
fn a_guarded_line_is_checked_only_when_the_kinds_differ() {
    // The line is false, so it shows whether its check ran.
    let src = "\
fn f(n: Int) -> Int:
    ensures result > n
    return n

print(f(1))
print(f(1.5))
";
    let known = "ahsare proved lines 2\ng f n:Int\nge 2 f\n";
    let (out, error) = run_with_known(src, known);
    assert_eq!(out, vec!["1".to_string()]);
    assert!(error.contains("Guarantee broken"), "{error}");
}

#[test]
fn a_guarded_loop_line_is_checked_for_a_list_that_holds_other_kinds() {
    let src = "\
fn count(xs: List[Int]) -> Int:
    n = 0
    for i in 0..len(xs):
        invariant n < 0
        n += 1
    return n

print(count([1, 2]))
print(count([1, \"a\"]))
";
    let known = "ahsare proved lines 2\ng count xs:List[Int]\ngl 4\n";
    let (out, error) = run_with_known(src, known);
    assert_eq!(out, vec!["2".to_string()]);
    assert!(error.contains("Invariant broken"), "{error}");
}

/// A sort proved whole, called from an untyped function: the program as a whole is not
/// shown to pass `List[Int]`, the sort's own reach is sound.
const SORTS: &str = "\
fn sort_in_place(xs: List[Int]) -> Int:
    ensures xs == xs.sorted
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

fn sorted_copy(xs):
    ys = xs.copy()
    done = sort_in_place(ys)
    return ys

print(sorted_copy([3, 1, 2]))
";

#[test]
fn a_function_called_from_untyped_code_keeps_its_proofs() {
    let found = worked_out(SORTS);
    assert!(
        found.ensures.is_empty() && found.loops.is_empty(),
        "{found:?}"
    );
    assert!(
        found
            .guarded_ensures
            .contains(&("sort_in_place".to_string(), 2)),
        "{found:?}"
    );
    for line in [5, 6, 9, 10, 11, 12] {
        assert!(
            found.guarded_loops.contains(&line),
            "line {line}: {found:?}"
        );
    }
    assert_eq!(
        found.guards.get("sort_in_place"),
        Some(&vec![("xs".to_string(), "List[Int]".to_string())])
    );
    assert!(!found.guards.contains_key("sorted_copy"), "{found:?}");
    assert_eq!(
        run_until_error(SORTS),
        (vec!["[1, 2, 3]".into()], String::new())
    );
}

#[test]
fn a_function_that_reaches_an_unsound_one_keeps_its_checks() {
    // `outer` calls `inner` with a value of no declared kind: `outer` is not trusted, and
    // neither is anything that reaches it.
    let src = "\
fn inner(n: Int) -> Int:
    ensures result == n
    return n

fn outer(n: Int) -> Int:
    ensures result >= 0 or result < 0
    m = inner(\"x\")
    return n

print(outer(1))
";
    let found = worked_out(src);
    assert!(!found.guards.contains_key("outer"), "{found:?}");
    assert!(found.guards.contains_key("inner"), "{found:?}");
}

#[test]
fn the_proved_lines_text_reads_back_with_its_guards() {
    let text = "ahsare proved lines 2\ne 3 f\ng s xs:List[Int] n:Int\nge 9 s\ngl 12\n";
    let lines = crate::prove_report::ProvedLines::from_text(text).expect("reads");
    assert_eq!(lines.to_text(), text);
    // A text written before guarded lines existed still reads.
    assert!(crate::prove_report::ProvedLines::from_text("ahsare proved lines 1\nl 4\n").is_some());
}

#[test]
fn a_list_built_from_elements_of_a_list_of_whole_numbers_is_one() {
    // `out` starts empty and only gets elements of `xs`: it returns `List[Int]`, so the
    // function is trusted.
    let src = "\
fn uniq(xs: List[Int]) -> List[Int]:
    ensures len(result) <= len(xs)
    out = []
    for i in 0..len(xs):
        if i == 0 or xs[i] != xs[i - 1]:
            out.push(xs[i])
    return out

fn show(xs):
    return uniq(xs)

print(show([1, 1, 2]))
";
    let found = worked_out(src);
    assert!(found.guards.contains_key("uniq"), "{found:?}");
    assert!(
        found.guarded_ensures.contains(&("uniq".to_string(), 2)),
        "{found:?}"
    );
    // Elements of a list of unknown kind are not whole numbers.
    let loose = src.replace("fn uniq(xs: List[Int])", "fn uniq(xs: List)");
    let found = worked_out(&loose);
    assert!(!found.guards.contains_key("uniq"), "{found:?}");
}

/// The lines the error report adds after the plain diagnostic, without their lead.
fn report_lines(src: &str) -> Vec<String> {
    let mut read = |_: &std::path::Path| -> std::io::Result<String> {
        Err(std::io::ErrorKind::NotFound.into())
    };
    let bundle = crate::bundle_from(std::path::Path::new("main.ahs"), src.to_string(), &mut read)
        .unwrap_or_else(|e| panic!("{}", e.format_diagnostic()));
    let run = crate::run_source(&bundle.source);
    let error = run.error.expect("an error");
    let plain = bundle.format_diagnostic_at(&error, run.error_line);
    let full = bundle.format_repair(&error, run.error_line, run.fault.as_ref());
    full[plain.len()..]
        .lines()
        .filter(|l| !l.is_empty())
        .map(|l| l.trim_start_matches("   = ").to_string())
        .collect()
}

#[test]
fn a_broken_loop_line_shows_each_name_once_and_points_to_prove() {
    let lines = report_lines(
        "\
fn first_at_least(xs: List[Int], t: Int) -> Int:
    lo = 0
    while lo < len(xs) and xs[lo] <= t:
        invariant all([xs[j] < t for j in 0..lo])
        lo += 1
    return lo

print(first_at_least([1, 2, 2, 5], 2))
",
    );
    assert!(
        lines[0].starts_with("here, in `first_at_least`: xs = [1, 2, 2, 5] (len 4), t = 2, lo = "),
        "{lines:?}"
    );
    assert!(!lines[0].contains("j = "), "{lines:?}");
    assert_eq!(
        lines.last().map(String::as_str),
        Some("also: `ahsare prove` on this file checks the lines of every function at once and prints the smallest call that breaks each one")
    );
}

#[test]
fn an_error_that_is_no_broken_line_does_not_point_to_prove() {
    let lines = report_lines("xs = [1]\nprint(xs[3])\n");
    assert!(lines.iter().all(|l| !l.starts_with("also:")), "{lines:?}");
}

#[test]
fn the_entry_test_takes_whole_number_lists_of_every_form_and_nothing_else() {
    // The line is false, so a run of the checked body stops at it.
    let src = "\
fn count(xs: List[Int]) -> Int:
    n = 0
    for i in 0..len(xs):
        invariant n < 0
        n += 1
    return n

print(count([]))
print(count([4, 5, 6]))
print(count([i * 2 for i in 0..5]))
ys = [1, \"a\"]
ys.pop()
print(count(ys))
print(count([1.5, 2.5]))
";
    let known = "ahsare proved lines 2\ng count xs:List[Int]\ngl 4\n";
    let (out, error) = run_with_known(src, known);
    assert_eq!(out, vec!["0", "3", "5", "1"]);
    assert!(error.contains("Invariant broken"), "{error}");
}

#[test]
fn both_bodies_of_a_guarded_function_give_the_same_answers() {
    // A return inside a loop, a fall through to the end and a changed list: the body taken
    // for whole numbers and the checked one (a list that holds a text) agree.
    let src = "\
fn first_neg(xs: List[Int], k: Int) -> Int:
    ensures result >= -1
    for i in 0..len(xs):
        invariant i >= 0
        if xs[i] < 0:
            return i
        xs[i] = xs[i] + k
    return -1

a = [3, 4, -1, 5]
print(first_neg(a, 1))
print(a)
b = [3, 4, 5]
print(first_neg(b, 2))
print(b)
c = [3, \"x\"]
c.pop()
c.push(-2)
print(first_neg(c, 1))
print(c)
";
    let known = "ahsare proved lines 2\ng first_neg xs:List[Int] k:Int\nge 2 first_neg\ngl 4\n";
    let (out, error) = run_with_known(src, known);
    assert_eq!(error, "");
    assert_eq!(
        out,
        vec!["2", "[4, 5, -1, 5]", "-1", "[5, 6, 7]", "1", "[4, -2]"]
    );
    let (plain, _) = run_until_error(src);
    assert_eq!(out, plain);
}

#[test]
fn a_run_may_race_its_proofs_only_when_running_twice_shows_nothing_twice() {
    let lines = "fn f(n: Int) -> Int:\n    ensures result >= n\n    return n + 1\n\n";
    assert!(crate::proof_race_allowed(&format!("{lines}print(f(1))\n")));
    // Nothing to prove: nothing to race.
    assert!(!crate::proof_race_allowed("print(1)\n"));
    // A file written, the input read, a tool asked: a second run would do it again.
    for effect in [
        "file_write(\"out.txt\", \"x\")",
        "print(input())",
        "print(tool(\"desk.list\", {}))",
    ] {
        assert!(
            !crate::proof_race_allowed(&format!("{lines}{effect}\n")),
            "{effect}"
        );
    }
    // The proved lines a run keeps are the ones worked out without running.
    let source = format!("{lines}print(f(1))\n");
    set_proved_skipped(true);
    set_proved_known(None);
    let _ = run_source(&source);
    set_proved_skipped(false);
    assert_eq!(take_proved_found(), crate::proved_lines_text(&source));
}
