//! Tests for docs/DESIGN_V147.md: a `lambda` parameter with a default, worked out where the
//! lambda is written.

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
fn lambda_defaults_are_taken_where_the_lambda_is_written() {
    let out = py(r#"fs = [lambda x, i=i: x + i for i in range(3)]
print([f(10) for f in fs])
g = lambda a, b=2: a * b
print(g(3))
def make():
    out = []
    for k in range(3):
        out.append(lambda k=k: k * k)
    return [h() for h in out]
print(make())
n = 5
add = lambda x, n=n: x + n
n = 100
print(add(1), sorted([3, 1, 2], key=lambda v, s=-1: s * v))
"#);
    let want = ["[10, 11, 12]", "6", "[0, 1, 4]", "6 [3, 2, 1]"];
    assert_eq!(out, want);
}
