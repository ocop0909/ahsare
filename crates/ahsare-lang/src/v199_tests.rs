//! Tests for docs/DESIGN_V199.md: a script list that only ever holds `True` and `False`,
//! read and set by place, is held as bytes in built programs.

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
    crate::aot_dyn::emit_dynamic_c99(&program, "flags.py").unwrap()
}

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

const SIEVE: &str = "n = 1000
flags = [True for i in range(n)]
flags[0] = False
flags[1] = False
seen = [False] * 10
def mark(j):
    global seen
    seen[j % len(seen)] = not seen[j % len(seen)]
i = 2
while i * i < n:
    if flags[i]:
        j = i * i
        while j < n:
            flags[j] = False
            j += i
    i += 1
count = 0
for f in flags:
    if f:
        count += 1
mark(3)
mark(13)
mark(4)
print(count, flags[-1], flags[997], len(flags), seen[4], seen[3])
try:
    print(flags[n])
except IndexError as e:
    print('index', e)
try:
    flags[-n - 1] = True
except IndexError as e:
    print('set', e)
flags = [False for i in range(3)]
print(len(flags), flags[True])
";

#[test]
fn a_list_of_true_and_false_is_bytes() {
    let src = python(SIEVE);
    let c = c_of(&src);
    assert!(c.contains("static uint8_t *pk_flags;"), "{c}");
    assert!(c.contains("static uint8_t *pk_seen;"), "{c}");
    same_as_interpreter(&src, &c);
}

const SHOWN: &str = "flags = [True for i in range(5)]
shown = [False] * 3
flags[2] = False
shown[0] = True
print(flags, shown.count(True))
";

#[test]
fn a_list_used_otherwise_stays_a_list() {
    let src = python(SHOWN);
    let c = c_of(&src);
    assert!(!c.contains("pk_flags"), "{c}");
    assert!(!c.contains("pk_shown"), "{c}");
    same_as_interpreter(&src, &c);
}
