//! Tests for docs/DESIGN_V166.md: `@cache` of two or three small whole numbers keeps its
//! results under one number, and finds them as Python does for `True`, `2.0` and others.

use std::path::Path;

use crate::{source_for_path, AhsareInterpreter};

fn py(src: &str) -> Vec<String> {
    let src = source_for_path(Path::new("t.py"), src.to_string());
    match AhsareInterpreter::from_source(&src) {
        Ok(i) => i.logs,
        Err(e) => panic!("{e}\n{src}"),
    }
}

#[test]
fn cached_functions_of_several_arguments_answer_as_python_does() {
    let out = py(r#"from functools import lru_cache, cache
calls = []
@lru_cache(maxsize=None)
def ways(n, k):
    if n == 0:
        return 1
    if n < 0 or k == 0:
        return 0
    return ways(n - k, k) + ways(n, k - 1)
@cache
def f(a, b, c):
    calls.append((a, b, c))
    return a, b, c
print(ways(20, 20), ways(5.0, 3), ways(True, 1))
print(f(1, 2, 3), f(True, 2.0, 3), f(-1, 2, 3), f(1048576, 0, 0), f("a", 2, 3), f((1, 2), 0, 1))
print(f(1, 2, 3), f(-1, 2, 3), f(1048576, 0, 0), len(calls), calls)
"#);
    let want = [
        r#"627 5 1"#,
        r#"(1, 2, 3) (1, 2, 3) (-1, 2, 3) (1048576, 0, 0) ('a', 2, 3) ((1, 2), 0, 1)"#,
        r#"(1, 2, 3) (-1, 2, 3) (1048576, 0, 0) 5 [(1, 2, 3), (-1, 2, 3), (1048576, 0, 0), ('a', 2, 3), ((1, 2), 0, 1)]"#,
    ];
    assert_eq!(out, want);
}
