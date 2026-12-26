//! Tests for docs/DESIGN_V193.md: `any` and `all` of a generator stop at the first element
//! that settles the answer, in the interpreter and in built programs.

use crate::aot_dyn_tests::{compile_native, native_toolchain_ready};
use crate::AhsareInterpreter;
use std::process::Command;

fn python(src: &str) -> String {
    format!("{src}{}\n", crate::lexer::PYTHON_RULES_LINE)
}

fn interpreted(src: &str) -> String {
    AhsareInterpreter::from_source_keeping_output(src)
        .map_err(|(e, _)| e)
        .unwrap()
        .logs()
        .iter()
        .map(|l| format!("{l}\n"))
        .collect()
}

const LAZY: &str = "calls = []
def f(x):
    calls.append(x)
    return x > 1
r = any(f(x) for x in range(5))
print(r, calls)
calls.clear()
def prime(n):
    if not all(n % p for p in range(2, n) if p * p <= n):
        return False
    return True
print([n for n in range(2, 30) if prime(n)])
x = 77
for i in range(3):
    if all(f(x) for x in [i, 0, 5]) or i == 2:
        print(i, x)
print(calls)
calls.clear()
k = 0
while any(f(y) for y in [k, 9]) and k < 3:
    k += 1
print(k, calls)
calls.clear()
print(any(f(x) for x in [0, 3, 4]), calls)
calls.clear()
print(all([f(x) for x in [0, 3]]), calls)
try:
    print(any(1 // x for x in [1, 0]))
except Exception:
    print('error')
";

const WANT: &str = "True [0, 1, 2]
[2, 3, 5, 7, 11, 13, 17, 19, 23, 29]
2 77
[0, 1, 2, 0]
3 [0, 9, 1, 9, 2, 3]
True [0, 3]
False [0, 3]
True
";

#[test]
fn any_and_all_of_a_generator_stop_early() {
    let src = python(LAZY);
    assert_eq!(interpreted(&src), WANT);
}

#[test]
fn built_any_and_all_stop_early() {
    let src = python(LAZY);
    if !native_toolchain_ready() {
        return;
    }
    let tokens = crate::lexer::lex(&src).unwrap();
    let program = crate::parser::parse(&tokens).unwrap();
    crate::checker::check_program(&program).unwrap();
    let c = crate::aot_dyn::emit_dynamic_c99(&program, "lazy.py").unwrap();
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
    assert_eq!(String::from_utf8_lossy(&out.stdout), WANT);
}
