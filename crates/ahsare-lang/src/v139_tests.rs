//! Tests for docs/DESIGN_V139.md: CPython's table of a set of whole numbers kept with the
//! set and changed in place, and the forms whose order hangs on it.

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
fn a_set_changed_over_and_over_keeps_pythons_order() {
    let out = py(r#"s = set(range(18))
t = s
s &= set(list(s)[::2] + [2653])
print(s, t is s, len(t))
a = {33825, 195935, 137211, 11276, 769901, 288230376150786126, 38962, 5, 6, 7, 8, 9, 10}
print(a.intersection(list(a)[::-1]))
b = {1, 2, 3, 40}
print(b.difference(range(3)), b.difference([2, 9]))
c = {288230376151265337, 77855}
c.pop()
c.pop()
v = 288230376150778780
c |= {v, v + 1, v * 3}
print(c)
d = set()
for i in range(3000):
    d.add(i * 7919 % 10007)
    if i % 3 == 0:
        d.discard(i * 31 % 10007)
    if i % 50 == 0:
        d -= {i, i + 1, i + 2}
        d ^= {i * 5, i * 5 + 1}
        d &= set(range(0, 10007, 1 + i % 4))
print(len(d), list(d)[:12])
while len(d) > 5:
    d.pop()
print(d)
"#);
    let want = [
        "{0, 2, 4, 6, 8, 10, 12, 14, 16} True 9",
        "{33825, 5, 6, 7, 8, 9, 10, 11276, 769901, 288230376150786126, 38962, 137211, 195935}",
        "{3, 40} {40, 1, 3}",
        "{864691128452336340, 288230376150778780, 288230376150778781}",
        "1010 [0, 2049, 4098, 6147, 8196, 9, 2058, 4107, 6156, 8205, 18, 2067]",
        "{6129, 8178, 4089, 6138, 8187}",
    ];
    assert_eq!(out, want);
}
