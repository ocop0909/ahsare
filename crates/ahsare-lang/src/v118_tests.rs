//! Tests for docs/DESIGN_V118.md: a call through a function value that holds one value (a
//! function written inside another and given out) goes straight to that function, in the
//! interpreter and in machine code; every other value still goes to the dispatcher.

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

const CLOSURES: &str = r#"def make(k):
    def f(x):
        return x * 10 + k
    return f
def pair(k):
    def g(x, y):
        return (x + k, y - k)
    return g
def two(a, b):
    def h(x):
        return x + a * b
    return h
def with_default(k):
    def d(x, y=5):
        return x + y + k
    return d
def plain(x):
    return -x
fs = [make(1), make(2), two(3, 4), plain, lambda x: x * 3, with_default(100)]
out = []
for i in range(300):
    for f in fs:
        out.append(f(i))
print(sum(out), out[:12])
p = pair(7)
print([p(i, i * 2) for i in range(4)])
table = {"a": make(5), "b": two(1, 1)}
print(table["a"](3), table["b"](3), with_default(1)(2, 3))
words = ["bb", "a", "ccc"]
order = {"a": 2, "bb": 0, "ccc": 1}
def keyer(m):
    def key(w):
        return m[w]
    return key
print(sorted(words, key=keyer(order)))
def div(k):
    def q(x):
        return x // k
    return q
z = div(0)
for v in [3, 4]:
    try:
        print(z(v))
    except ZeroDivisionError:
        print("ZeroDivisionError")
"#;

const CLOSURES_OUT: &[&str] = &[
    r#"1112400 [1, 2, 12, 0, 0, 105, 11, 12, 13, -1, 3, 106]"#,
    r#"[(7, -7), (8, -5), (9, -3), (10, -1)]"#,
    r#"35 4 6"#,
    r#"['bb', 'ccc', 'a']"#,
    r#"ZeroDivisionError"#,
    r#"ZeroDivisionError"#,
];

#[test]
fn closures_answer_as_python_does() {
    assert_eq!(py(CLOSURES), CLOSURES_OUT);
}

#[cfg(all(feature = "jit", not(target_arch = "wasm32")))]
#[test]
fn machine_code_calls_closures_as_the_interpreter_does() {
    let run = crate::stack::run_with_profile_stack(|| {
        crate::vmjit::eager(Some(1));
        let out = py(CLOSURES);
        crate::vmjit::eager(None);
        out
    });
    assert_eq!(run, CLOSURES_OUT);
}

#[test]
fn built_programs_call_closures_as_the_interpreter_does() {
    if native_toolchain_ready() {
        assert_same_run(&py_source(CLOSURES));
    }
}
