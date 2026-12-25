//! Tests for docs/DESIGN_V160.md: a Float exactly halfway between its two shortest spellings
//! is written with the even last digit, as Python writes it.

use super::*;

/// Halfway values as Python's `repr` spells them (each reads back to the same double).
/// Found by comparing 30,000 random doubles with Python 3.13.
const HALFWAY: &[&str] = &[
    "1013309916158341.2",
    "2176668113968469.2",
    "821598813853159.2",
    "1748434484280762.2",
    "741366317204357.2",
    "-120717837593192.12",
    "1534211430579831.2",
];

#[test]
fn halfway_floats_take_the_even_digit() {
    for text in HALFWAY {
        let x: f64 = text.parse().unwrap();
        assert_eq!(crate::pyrt::python_float(x), *text, "{x:e}");
    }
    // Not halfway: untouched.
    for (x, want) in [(0.125, "0.125"), (2.5, "2.5"), (0.1 + 0.2, "0.30000000000000004"), (1e22, "1e+22"), (5e-324, "5e-324"), (9007199254740993.0, "9007199254740992.0")] {
        assert_eq!(crate::pyrt::python_float(x), want);
    }
}

#[test]
fn python_programs_print_them_so() {
    let src = format!(
        "xs = [{}]\nfor x in xs:\n    print(x, [x], f\"{{x}}\")\n{}\n",
        HALFWAY.join(", "),
        crate::lexer::PYTHON_RULES_LINE
    );
    let interp = AhsareInterpreter::from_source_keeping_output(&src).map_err(|(e, _)| e).unwrap();
    let want: Vec<String> = HALFWAY.iter().map(|t| format!("{t} [{t}] {t}")).collect();
    assert_eq!(interp.logs(), want.as_slice());
}
