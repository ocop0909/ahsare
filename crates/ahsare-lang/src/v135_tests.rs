//! Tests for docs/DESIGN_V135.md: a set of whole numbers is walked in CPython's order after
//! copies, written-out sets and members taken out.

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
fn sets_are_walked_in_the_order_python_walks_them() {
    let out = py(r#"b = {17, 8, 27, 3, 13, 3, 1, 11}
print(b)
print(b & b, set(b), b.copy(), b | b)
a = {0, 1, 4, 9, 16, 25, 36, 49, 64}
c = set(a)
c.discard(0)
c.discard(1)
c.add(32)
c.add(33)
print(c)
c = set(x * x for x in range(26))
c.add(345)
print(c ^ a)
d = set(range(-11, 144))
print(d | {-4})
e = set(range(40)) - {3}
print(e - set())
f = set()
print(f | {29, 61, 93, 125, 5})
g = set(range(30))
for i in range(0, 30, 3):
    g.discard(i)
for i in range(100, 140, 7):
    g.add(i)
print(g)
"#);
    let want = [
        "{1, 17, 3, 8, 27, 11, 13}",
        "{1, 17, 3, 8, 27, 11, 13} {1, 17, 3, 8, 27, 11, 13} {1, 17, 3, 8, 27, 11, 13} {1, 17, 3, 8, 27, 11, 13}",
        "{32, 64, 33, 4, 36, 9, 16, 49, 25}",
        "{256, 144, 400, 529, 289, 169, 441, 576, 196, 324, 81, 345, 225, 100, 484, 361, 625, 121}",
        "{0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 69, 70, 71, 72, 73, 74, 75, 76, 77, 78, 79, 80, 81, 82, 83, 84, 85, 86, 87, 88, 89, 90, 91, 92, 93, 94, 95, 96, 97, 98, 99, 100, 101, 102, 103, 104, 105, 106, 107, 108, 109, 110, 111, 112, 113, 114, 115, 116, 117, 118, 119, 120, 121, 122, 123, 124, 125, 126, 127, 128, 129, 130, 131, 132, 133, 134, 135, 136, 137, 138, 139, 140, 141, 142, 143, -11, -10, -9, -8, -7, -6, -5, -4, -3, -2, -1}",
        "{0, 1, 2, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39}",
        "{61, 93, 5, 125, 29}",
        "{1, 2, 4, 5, 7, 8, 10, 11, 13, 14, 135, 16, 17, 19, 20, 22, 23, 25, 26, 128, 28, 29, 100, 107, 114, 121}",
    ];
    assert_eq!(out, want);
}
