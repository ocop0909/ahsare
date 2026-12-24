//! Tests for docs/DESIGN_V114.md: `s.isalpha()` and its kin answered in place for an ASCII
//! text, and maps searched with a whole-number key written on the stack. What every other
//! case prints is what the library's helpers print (non-ASCII texts keep their old answers).

use std::path::Path;

use crate::aot_dyn_tests::{assert_same_run, native_toolchain_ready};
use crate::{source_for_path, AhsareInterpreter};

fn py_source(src: &str) -> String {
    source_for_path(Path::new("t.py"), src.to_string())
}

fn py(src: &str) -> Vec<String> {
    let src = py_source(src);
    match AhsareInterpreter::from_source(&src) {
        Ok(i) => i.logs,
        Err(e) => panic!("{e}\n{src}"),
    }
}

const TESTS: &str = r#"words = ["abc", "ABC", "aB3", "123", "", " \t\n", "x y", "Ünï", "çok", "ÇOK", "١٢٣", "5", "a_b", "\x0b", "Hello World", "HELLO 1", "hello 1", "1", "ß"]
for w in words:
    print(repr(w), w.isalpha(), w.isdigit(), w.isalnum(), w.isspace(), w.isupper(), w.islower(), w.isnumeric(), w.isdecimal())
s = "The 3 quick Foxes"
print(sum(1 for c in s if c.isupper()), sum(1 for c in s if c.isdigit()), [c for c in s if c.isspace()])
def f(t):
    return t.isalpha()
print([f(x) for x in ["ab", "a1", "日本"]])
"#;

const TESTS_OUT: &[&str] = &[
    r#"'abc' True False True False False True False False"#,
    r#"'ABC' True False True False True False False False"#,
    r#"'aB3' False False True False False False False False"#,
    r#"'123' False True True False False False True True"#,
    r#"'' False False False False False False False False"#,
    r#"' \t\n' False False False True False False False False"#,
    r#"'x y' False False False False False True False False"#,
    r#"'Ünï' True False True False False False False False"#,
    r#"'çok' True False True False False True False False"#,
    r#"'ÇOK' True False True False True False False False"#,
    r#"'١٢٣' False False False False False False False False"#,
    r#"'5' False True True False False False True True"#,
    r#"'a_b' False False False False False True False False"#,
    r#"'\x0b' False False False False False False False False"#,
    r#"'Hello World' False False False False False False False False"#,
    r#"'HELLO 1' False False False False True False False False"#,
    r#"'hello 1' False False False False False True False False"#,
    r#"'1' False True True False False False True True"#,
    r#"'ß' True False True False False True False False"#,
    r#"2 1 [' ', ' ', ' ']"#,
    r#"[True, False, False]"#,
];

const KEYS: &str = r#"from collections import defaultdict
m = {1: "a", -5: "b", 2**40: "c", True: "t"}
print(m[1], m[-5], m[2**40], 1 in m, 3 in m, -5 in m, m.get(2, "no"), m.get(-5, "no"), m.get(True))
alias = m
alias[7] = "seven"
print(m, len(m))
d = defaultdict(list)
for i in range(20):
    d[i % 4].append(i)
    d[(i % 3) * -1].append(-i)
print(dict(d))
c = {}
for i in range(30):
    c[i % 5] = c.get(i % 5, 0) + i
print(c)
n = {0: [1]}
n[0].append(2)
k = n
k[0].append(3)
print(n, k is n)
try:
    print(m[99])
except KeyError as e:
    print("KeyError", e)
x = {2.0: "two", 3: "three"}
print(x[2], x.get(3.0), 2 in x)
memo = {}
def fib(i):
    if i in memo:
        return memo[i]
    r = i if i < 2 else fib(i - 1) + fib(i - 2)
    memo[i] = r
    return r
print(fib(40), len(memo))
"#;

const KEYS_OUT: &[&str] = &[
    r#"t b c True False True no b t"#,
    r#"{1: 't', -5: 'b', 1099511627776: 'c', 7: 'seven'} 4"#,
    r#"{0: [0, 0, -3, 4, -6, 8, -9, 12, -12, -15, 16, -18], 1: [1, 5, 9, 13, 17], -1: [-1, -4, -7, -10, -13, -16, -19], 2: [2, 6, 10, 14, 18], -2: [-2, -5, -8, -11, -14, -17], 3: [3, 7, 11, 15, 19]}"#,
    r#"{0: 75, 1: 81, 2: 87, 3: 93, 4: 99}"#,
    r#"{0: [1, 2, 3]} True"#,
    r#"KeyError 99"#,
    r#"two three True"#,
    r#"102334155 41"#,
];

#[test]
fn text_tests_answer_as_the_helpers_do() {
    assert_eq!(py(TESTS), TESTS_OUT);
}

#[test]
fn whole_number_keys_are_found_without_a_text() {
    assert_eq!(py(KEYS), KEYS_OUT);
}

#[cfg(all(feature = "jit", not(target_arch = "wasm32")))]
#[test]
fn machine_code_answers_as_the_interpreter_does() {
    let run = crate::stack::run_with_profile_stack(|| {
        crate::vmjit::eager(Some(1));
        let a = py(TESTS);
        let b = py(KEYS);
        crate::vmjit::eager(None);
        (a, b)
    });
    assert_eq!(run.0, TESTS_OUT);
    assert_eq!(run.1, KEYS_OUT);
}

#[test]
fn built_programs_answer_as_the_interpreter_does() {
    if native_toolchain_ready() {
        assert_same_run(&py_source(TESTS));
        assert_same_run(&py_source(KEYS));
    }
}
