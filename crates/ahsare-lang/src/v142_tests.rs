//! Tests for docs/DESIGN_V142.md: Python's `t = a, b` makes a tuple.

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
fn values_after_one_target_are_a_tuple() {
    let out = py(r#"def f():
    return 1, 2
t = 3, 4
one = 5,
print(t, one, f(), type(t).__name__, len(one))
d = {}
d["k"] = 1, 2
xs = [0, 0]
xs[0] = "a", "b"
print(d, xs)
for p in [(1, 2), (3, 4)]:
    q = p[0], p[1] + 1
    a, b = q
    print(q, a, b)
m = 1, 2; n = 3
print(m, n)
pair = (lambda: 0)(), 9
print(pair)
"#);
    let want = [
        "(3, 4) (5,) (1, 2) tuple 1",
        "{'k': (1, 2)} [('a', 'b'), 0]",
        "(1, 3) 1 3",
        "(3, 5) 3 5",
        "(1, 2) 3",
        "(0, 9)",
    ];
    assert_eq!(out, want);
}
