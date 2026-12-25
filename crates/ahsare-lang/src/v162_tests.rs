//! Tests for docs/DESIGN_V162.md: a comprehension over `zip` of two lists reads their
//! places, with no list of pairs made.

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
fn comprehensions_over_zip_answer_as_python_does() {
    let out = py(r#"a = [1, 2, 3, 4]
b = [10, 20, 30]
t = (5, 6, 7)
print(sum(x * y for x, y in zip(a, b)), [x - y for x, y in zip(a, b) if x % 2])
print([(x, y) for x, y in zip("ab", b)], [x + y for x, y in zip(t, a)])
print([x * 2 for x, y in zip(a, {1: 2, 3: 4})], [[x * y for x, y in zip(r, c)] for r in [a, b] for c in [b, t]])
x = 100
print([x for x, y in zip(a, b)], x, [y // 2 for x, y in zip(a, b)], sum(abs(x - y) % 7 for x, y in zip(a, b)))
"#);
    let want = [
        "140 [-9, -27]",
        "[('a', 10), ('b', 20)] [6, 8, 10]",
        "[2, 4] [[10, 40, 90], [5, 12, 21], [100, 400, 900], [50, 120, 210]]",
        "[1, 2, 3] 100 [5, 10, 15] 12",
    ];
    assert_eq!(out, want);
}
