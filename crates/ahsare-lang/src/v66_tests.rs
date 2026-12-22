//! Tests for docs/DESIGN_V66.md: the helpers of `a, b = pair` and `for a, b in xs` answer
//! before the tables of named functions, with the same results and errors.

use super::*;

fn out(src: &str) -> Vec<String> {
    match AhsareInterpreter::from_source_keeping_output(src) {
        Ok(interp) => interp.logs().to_vec(),
        Err((e, logs)) => panic!("program failed: {e}\nafter output {logs:?}\n{src}"),
    }
}

fn python(src: &str) -> String {
    format!("{src}{}\n", crate::lexer::PYTHON_RULES_LINE)
}

#[test]
fn pairs_unpack_in_loops_and_lines() {
    let src = "pairs = [(1, 2), (3, 4), [5, 6]]\nt = 0\nfor a, b in pairs:\n    t += a * b\nx, y = pairs[0]\nfor dr, dc in ((1, 0), (0, 1)):\n    t += dr - dc\nprint(t, x, y)\n";
    assert_eq!(out(&python(src)), ["44 1 2"]);
}

#[test]
fn a_list_of_the_wrong_length_still_stops() {
    let src = "try:\n    p, q = [1, 2, 3]\nexcept Exception as e:\n    print(e)\nfor a, b in [(1, 2), (3,)]:\n    print(a, b)\n";
    let err = AhsareInterpreter::from_source_keeping_output(&python(src))
        .err()
        .expect("the second pair is too short");
    assert_eq!(
        err.1,
        ["Cannot unpack a list of 3 element(s) into 2 names", "1 2"]
    );
    assert!(err
        .0
        .to_string()
        .contains("Cannot unpack a list of 1 element(s) into 2 names"));
}
