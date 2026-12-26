//! Tests for docs/DESIGN_V190.md: `sorted`, `max` and `min` by a key write the keys and the
//! elements of their comprehension into one flat list, and keys or lists of whole numbers
//! are sorted as plain numbers.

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
    crate::aot_dyn::emit_dynamic_c99(&program, "keys.py").unwrap()
}

/// The built program's output must be the interpreter's, under ASan and UBSan.
fn same_as_interpreter(src: &str, c: &str) {
    if !native_toolchain_ready() {
        return;
    }
    let want: String = AhsareInterpreter::from_source_keeping_output(src)
        .map_err(|(e, _)| e)
        .unwrap()
        .logs()
        .iter()
        .map(|l| format!("{l}\n"))
        .collect();
    let bin = compile_native(src, c);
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

const KEYS: &str = "data = [(i * 7919) % 1009 for i in range(3000)]
print(sorted(data, key=lambda x: -x)[:6], sorted(data, key=lambda x: x % 10)[:12])
print(max(data, key=lambda x: x % 1000), min(data, key=lambda x: (x % 3, -x)))
words = [str(i) for i in range(40)]
print(sorted(words, key=lambda w: len(w))[:15], sorted(words, key=lambda w: w)[:5])
pts = [[i % 10, i // 10] for i in range(500)]
pts.sort(key=lambda p: (p[1], -p[0]))
print(pts[:3], pts[-2:])
mixed = [3, 1.5, True, -2, 10**20]
print(sorted(mixed, key=lambda x: x), sorted([x for x in range(30) if x % 4], key=lambda x: (x % 5, x))[:6])
big = [10**19 + i for i in range(5)] + [-(10**19)]
print(sorted(big, key=lambda x: -x), max(big, key=lambda x: x % 7))
print(sorted(range(20), key=lambda x: 0) == list(range(20)), sorted([5, 3], key=lambda x: x, reverse=True))
try:
    print(sorted([1, 'a'], key=lambda x: x))
except Exception as e:
    print(type(e).__name__)
";

#[test]
fn keys_go_into_one_flat_list() {
    let src = python(KEYS);
    let c = c_of(&src);
    assert!(c.contains("ahs_by_rows("), "{c}");
    assert!(c.contains("ahs_best_by_rows("), "{c}");
    assert!(!c.contains("= ahs_f_by(t"), "{c}");
    same_as_interpreter(&src, &c);
}

const PLAIN: &str = "xs = [(i * 7919) % 100003 - 50000 for i in range(5000)]
a = sorted(xs)
xs.sort()
print(a[:4], a[-4:], xs == a, sorted([9, 2, 7]), sorted([]), sorted([2.5, 1, True]))
ys = [10**20, 3, -(10**19)]
ys.sort()
print(ys, sorted(['b', 'a']), sorted([[2, 1], [1, 9], [1, 2]]))
";

#[test]
fn lists_of_whole_numbers_sort_as_plain_numbers() {
    let src = python(PLAIN);
    let c = c_of(&src);
    same_as_interpreter(&src, &c);
}
