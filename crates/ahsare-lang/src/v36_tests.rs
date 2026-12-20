//! Tests for the v36 changes (docs/DESIGN_V36.md): `ahsare prove` and `ahsare test` try the
//! functions of a program whose own top-level statements stop with an error (an input file
//! that is not there, a line broken on the program's own input), without those statements.

use super::*;
use crate::contracts::without_script;

fn proved(src: &str) -> ProveReport {
    prove_source(src, &ProveOptions::default())
}

const READS_INPUT: &str = "\
LIMIT = 3

fn biggest(a: Int, b: Int) -> Int:
    ensures result >= a and result >= b
    if a > b:
        return a
    return b

fn capped(n: Int) -> Int:
    ensures result <= LIMIT
    if n > LIMIT:
        return LIMIT
    return n

lines = file_read(\"no-such-input-file-for-this-test.txt\").lines
for line in lines:
    print(biggest(int(line), LIMIT))
";

#[test]
fn a_script_that_cannot_read_its_input_still_has_its_functions_proved() {
    let report = proved(READS_INPUT);
    assert!(report.error.is_none(), "{:?}", report.error);
    let (message, line) = report
        .script_stopped
        .clone()
        .expect("the script's error is kept");
    assert!(
        message.contains("no-such-input-file-for-this-test.txt"),
        "{message}"
    );
    assert_eq!(line, Some(15));
    assert_eq!(report.functions.len(), 2);
    assert_eq!(
        report.functions[0].status, "proved",
        "{:?}",
        report.functions[0]
    );
    // The prover does not follow a script name, so `capped` is tried with calls: `LIMIT` is
    // there for them, kept as a plain value.
    let capped = &report.functions[1];
    assert_eq!(capped.status, "open", "{capped:?}");
    assert!(
        capped.calls > 0 && capped.counterexample.is_none(),
        "{capped:?}"
    );
    let text = report.to_text();
    assert!(
        text.starts_with("note: the script's own statements stopped at line 15"),
        "{text}"
    );
    assert_eq!(
        report.to_json()["script_stopped"]["line"],
        serde_json::json!(15)
    );
}

#[test]
fn a_function_broken_by_the_scripts_own_input_gets_its_counterexample() {
    let src = "\
fn last_index(xs: List[Int]) -> Int:
    ensures result < len(xs)
    return len(xs)

print(last_index([1, 2, 3]))
";
    let report = proved(src);
    assert!(report.error.is_none(), "{:?}", report.error);
    assert!(report.script_stopped.is_some());
    let f = &report.functions[0];
    assert_eq!(f.status, "failed", "{f:?}");
}

#[test]
fn a_script_that_runs_is_used_as_before() {
    let src = "\
fn twice(n: Int) -> Int:
    ensures result == n + n
    return 2 * n

print(twice(4))
";
    let report = proved(src);
    assert!(report.script_stopped.is_none());
    assert!(!report.to_text().contains("note:"));
    assert!(report.to_json().get("script_stopped").is_none());
    assert_eq!(report.functions[0].status, "proved");
}

#[test]
fn ahsare_test_tries_the_functions_without_the_script_too() {
    let report = test_source(READS_INPUT, &TestOptions::default());
    assert!(report.error.is_none(), "{:?}", report.error);
    assert!(report.script_stopped.is_some());
    assert!(
        report.functions.iter().all(|f| f.status == "ok"),
        "{:?}",
        report.functions
    );
}

#[test]
fn only_definitions_and_plain_values_are_kept() {
    let src = "\
import json
LIMIT = 3
let NAMES = [\"a\", \"b\"]
@dataclass
class P:
    x: int
model Point(x, y)
fn f(a):
    return a
def g(b):
    return b
data = file_read(\"x\")
total = sum([1,
    2])
for i in 0..3:
    print(i)
if LIMIT > 2:
    print(\"big\")
print(\"done\")
";
    let bare = without_script(src).expect("something is blanked");
    assert_eq!(bare.lines().count(), src.lines().count());
    let kept: Vec<&str> = bare.lines().filter(|l| !l.is_empty()).collect();
    assert_eq!(
        kept,
        vec![
            "import json",
            "LIMIT = 3",
            "let NAMES = [\"a\", \"b\"]",
            "@dataclass",
            "class P:",
            "    x: int",
            "model Point(x, y)",
            "fn f(a):",
            "    return a",
            "def g(b):",
            "    return b",
        ]
    );
}

#[test]
fn a_program_of_definitions_only_is_left_alone() {
    assert_eq!(without_script("fn f(a):\n    return a\nN = 2\n"), None);
}
