//! Tests for docs/DESIGN_V160.md: a tuple of names an `if` uses more than once is made
//! once, before the `if`.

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
fn a_tuple_used_twice_in_an_if_is_one_tuple_with_the_same_values() {
    let out = py(r#"seen = {}
order = []
x, y = 0, 0
for step in range(6):
    nx = (x + step) % 3
    ny = (y + 2 * step) % 2
    if (nx, ny) not in seen:
        seen[(nx, ny)] = step
        order.append((nx, ny))
    else:
        order.append(seen[(nx, ny)])
    if (nx, ny) in seen and nx > 0:
        nx = nx + 10
        order.append((nx, ny))
print(order)
print(seen)
a, b = 1, 2
t = (a, b)
if (a, b) is not t:
    print((a, b) is (a, b), (a, b) == t)
"#);
    let want = [
        "[(0, 0), (1, 0), (11, 0), (2, 0), (12, 0), 0, 1, (11, 0), 2, (12, 0)]",
        "{(0, 0): 0, (1, 0): 1, (2, 0): 2}",
        "False True",
    ];
    assert_eq!(out, want);
}
