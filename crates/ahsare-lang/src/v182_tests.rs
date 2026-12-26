//! Tests for docs/DESIGN_V182.md: a built Python program has whole numbers past 64 bits, as
//! the interpreter does, and keeps plain 64-bit numbers where they cannot grow that far.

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
    crate::aot_dyn::emit_dynamic_c99(&program, "big.py").unwrap()
}

/// The built program's output: (succeeded, stdout, stderr).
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

const BIG: &str = "a = 1
for i in range(100):
    a = a * 3 + i
print(a)
print(a % 1000000007, a // 12345678901234567890, -a // 7, (-a) % 7)
b = 2**100
print(b, b - 1, b > a, a < b, b == 2**100, str(b)[:5], len(str(a)))
print(float(b), int(2.0**80), abs(-b), -b, round(b), pow(b, 3, 10**9 + 7))
print(b >> 3, b << 5, (-b) >> 70, 1 << 70, b & (2**64 - 1), (b - 1) & 0xFFFF, b | 1, (-b) ^ 5)
d = {b: 1, 3: 2}
d[2**100] += 5
print(d, sorted([b, 5, -b, 3.5]), max(b, 7), min(-b, 0))
x = 12345678901234567890123
print(x * x, x // 97, x % 97, divmod(x, 1000))
print(int('123456789012345678901234567890'), int('-98765432109876543210'), isinstance(x, int), type(x).__name__)
print(x == x + 0, [x], (x, 1), f'{x}', x - x, (x * x) // x == x)
t = 0
for i in range(70):
    t += 2**i
print(t, t + 1, t * 0, 10**30 // 10**29, -9223372036854775808 - 1, 9223372036854775807 + 1)
";

#[test]
fn built_python_programs_have_numbers_past_64_bits() {
    if !native_toolchain_ready() {
        return;
    }
    let src = python(BIG);
    let want = interpreted(&src);
    assert!(
        want.contains("644221900915014163795576412207026590877634402451\n"),
        "{want}"
    );
    let (ok, out, err) = built(&src);
    assert!(ok, "{err}");
    assert_eq!(out, want);
}

#[test]
fn counters_and_bounded_sums_stay_plain_numbers() {
    // A loop counter, a length, a remainder and a sum of remainders cannot pass 64 bits:
    // they stay `int64_t`, with no check for a number past it.
    let src = python(
        "total = 0\nfor i in range(2000):\n    for j in range(2000):\n        total += (i * j + 7) % 13\nprint(total, len('abc') + 1)\n",
    );
    let c = c_of(&src);
    let body = c.split("static int ahs_program(void)").last().unwrap();
    assert!(!body.contains("ahs_w_"), "{body}");
    // A product of a name with itself in a loop may grow: it goes the way that can.
    let c = c_of(&python(
        "x = 3\nfor i in range(10):\n    x = x * x\nprint(x)\n",
    ));
    let body = c.split("static int ahs_program(void)").last().unwrap();
    assert!(
        body.contains("ahs_w_mul(") || body.contains("ahs_q_mul("),
        "{body}"
    );
}

#[test]
fn ahsare_programs_still_stop_at_64_bits() {
    if !native_toolchain_ready() {
        return;
    }
    let (ok, _, err) = built("let x = 9223372036854775807\nprint(x + 1)\n");
    assert!(!ok);
    assert!(err.contains("Integer overflow"), "{err}");
}
