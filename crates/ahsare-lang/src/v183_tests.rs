//! Tests for docs/DESIGN_V183.md: a statement of plain arithmetic on whole-number names that
//! can grow past 64 bits runs on `int64_t`s while they are Ints, and goes on with numbers
//! past 64 bits from the step that leaves them.

use crate::aot_dyn_tests::{compile_native, native_toolchain_ready};
use crate::AhsareInterpreter;
use std::process::Command;

fn python(src: &str) -> String {
    format!("{src}{}\n", crate::lexer::PYTHON_RULES_LINE)
}

fn c_of(src: &str) -> String {
    let tokens = crate::lexer::lex(src).unwrap();
    let program = crate::parser::parse(&tokens).unwrap();
    crate::checker::check_program(&program).unwrap();
    crate::aot_dyn::emit_dynamic_c99(&program, "fast.py").unwrap()
}

fn built(src: &str) -> (bool, String, String) {
    let bin = compile_native(src, &c_of(src));
    let out = Command::new(&bin)
        .env("ASAN_OPTIONS", "detect_leaks=1")
        .output()
        .unwrap();
    let _ = std::fs::remove_file(&bin);
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn interpreted(src: &str) -> String {
    let interp = AhsareInterpreter::from_source_keeping_output(src)
        .map_err(|(e, _)| e)
        .unwrap();
    interp.logs().iter().map(|l| format!("{l}\n")).collect()
}

/// Collatz steps, and numbers that leave 64 bits in the middle of a loop (in a sum, a
/// product, a negation, a condition) and come back below it.
const GROWING: &str = "best = 0
for n in range(1, 3000):
    x = n
    steps = 0
    while x != 1:
        if x % 2 == 0:
            x = x // 2
        else:
            x = 3 * x + 1
        steps += 1
    if steps > best:
        best = steps
print(best)
a = 1
for i in range(90):
    a = a * 7 + i
    if a > 10 ** 30:
        a = a % 1000003
    b = -a - 1
print(a, b)
c = 9223372036854775000
for i in range(3):
    c += 500
    print(c, c - 1000 < c, -c)
c = c - 10 ** 19
print(c, c * c)
";

#[test]
fn growing_numbers_take_the_fast_form_and_leave_it_right() {
    let src = python(GROWING);
    let c = c_of(&src);
    assert!(c.contains("goto ahs_slow"), "no fast form in:\n{c}");
    if !native_toolchain_ready() {
        return;
    }
    let want = interpreted(&src);
    let (ok, out, err) = built(&src);
    assert!(ok, "{err}");
    assert_eq!(out, want);
}

#[test]
fn a_name_given_a_text_has_no_fast_form() {
    let c = c_of(&python(
        "x = 3\nfor i in range(70):\n    x = x * x + i\nx = 'done'\nprint(x)\n",
    ));
    let body = c.split("static int ahs_program(void)").last().unwrap();
    assert!(!body.contains("goto ahs_slow"), "{body}");
}
