//! Tests for docs/DESIGN_V205.md: in a program whose classes take `+`, `-` or `*`, two plain
//! numbers are added, taken away or multiplied with no call in built programs.

use crate::aot_dyn_tests::{compile_native, native_toolchain_ready};
use crate::AhsareInterpreter;
use std::process::Command;

fn python(src: &str) -> String {
    format!("{src}{}\n", crate::lexer::PYTHON_RULES_LINE)
}

const PROGRAM: &str = "class Money:
    def __init__(self, c):
        self.c = c
    def __add__(self, o):
        return Money(self.c + o.c)
    def __mul__(self, k):
        return Money(self.c * k)
total = Money(0)
for i in range(100):
    total = total + Money(i)
s = 0
for i in range(100000):
    s = s + i * 3
big = 9223372036854775000
for i in range(100):
    big = big + i
f = 0.5
for i in range(10):
    f = f * 1.5
print(total.c, (total * 2).c, s, big, f)
";

#[test]
fn numbers_beside_a_class_with_operators_skip_the_call() {
    let src = python(PROGRAM);
    let tokens = crate::lexer::lex(&src).unwrap();
    let program = crate::parser::parse(&tokens).unwrap();
    crate::checker::check_program(&program).unwrap();
    let c = crate::aot_dyn::emit_dynamic_c99(&program, "money.py").unwrap();
    // `s = s + i * 3` adds two numbers: no call of the operator's function there.
    // A number handed to the operator's function would be boxed there: `ahs_int(..)`.
    let boxed = c
        .lines()
        .filter(|l| l.contains("f_____py__o__add(") && l.contains("ahs_int("))
        .count();
    assert_eq!(boxed, 0, "{c}");
    if !native_toolchain_ready() {
        return;
    }
    let want: String = AhsareInterpreter::from_source_keeping_output(&src)
        .map_err(|(e, _)| e)
        .unwrap()
        .logs()
        .iter()
        .map(|l| format!("{l}\n"))
        .collect();
    assert_eq!(
        want,
        "4950 9900 14999850000 9223372036854779950 28.83251953125\n"
    );
    let bin = compile_native(&src, &c);
    let out = Command::new(&bin)
        .env("ASAN_OPTIONS", "detect_leaks=1")
        .output()
        .unwrap();
    let _ = std::fs::remove_file(&bin);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout), want);
}
