//! Tests for docs/DESIGN_V186.md: a parameter a function passes on to itself as `p - k` or
//! `p + k` stays a plain number, since calls go only so deep; a running sum is bounded by
//! where it starts, or by the bound of `while name < e`.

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
    crate::aot_dyn::emit_dynamic_c99(&program, "rec.py").unwrap()
}

const FIB: &str = "def depth(n, k):
    if n <= 0:
        return k
    return depth(n - 1, k + n % 7)
def up(n, acc):
    if n >= 50:
        return acc
    return up(n + 1, acc * 3 + n)
print(depth(40, 0), up(0, 1))
";

#[test]
fn a_counter_passed_to_the_same_function_stays_plain() {
    let src = python(FIB);
    let c = c_of(&src);
    assert!(c.contains("f_depth(int64_t a0, int64_t a1)"), "{c}");
    // `acc * 3` grows at every call: that parameter is a value that can pass 64 bits.
    assert!(c.contains("f_up(int64_t a0, AV a1)"), "{c}");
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

/// A sum that starts near 2^63 goes past it; a sum in `while j < n` from a start that is
/// never below 0 stays a plain number.
const SUMS: &str = "x = 9223372036854775000
for i in range(1000):
    x += 1
print(x)
y = 9223372036854775000
for i in range(1000):
    y = y + i
print(y)
n = 300000
flags = [True] * n
count = 0
i = 2
while i * i < n:
    if flags[i]:
        j = i * i
        while j < n:
            flags[j] = False
            j += i
    i += 1
for f in flags:
    if f:
        count += 1
print(count)
";

#[test]
fn running_sums_start_where_the_name_starts() {
    let src = python(SUMS);
    let c = c_of(&src);
    let body = c.split("static int ahs_program(void)").last().unwrap();
    assert!(
        body.contains("int64_t v_j_")
            || body.contains("static int64_t g_j;")
            || c.contains("static int64_t g_j;"),
        "{c}"
    );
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
    assert!(want.starts_with("9223372036854776000\n"), "{want}");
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
