//! Tests for docs/DESIGN_V136.md: the forms that change a set itself (`pop`, `|=`, `^=`, `-=`,
//! `update` and the three `*_update` methods) do it as CPython does, order included.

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
fn sets_change_in_place_as_python_changes_them() {
    let out = py(r#"a = {5, 3, 9, 1}
while a:
    print(a.pop(), a)
s = set(range(20))
x = [s.pop() for _ in range(5)]
s.add(1)
print(x, s.pop(), s)
b = {1, 2, 3, 40, 72}
c = b
b.difference_update([3, 99])
b.intersection_update({1, 2, 40, 7})
b.symmetric_difference_update([40, 8, 8])
print(b, c is b)
d = set({x * 9 % 682 for x in range(21)})
d ^= d
d |= {474759, -892916, 18, -30, 43, 177, 430518, -5}
print(d)
e = set(range(60))
e -= set(range(0, 60, 2))
print(e)
f = set(range(100, 140, 3))
f ^= {101, 103, 1000}
print(f)
h = 0
for i in range(10):
    h ^= i * 7
print(h)
"#);
    let want = [
        "9 {3, 5, 1}",
        "3 {5, 1}",
        "5 {1}",
        "1 set()",
        "[0, 1, 2, 3, 4] 5 {1, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19}",
        "{8, 1, 2} True",
        "{-30, 474759, 43, -892916, 177, 18, 430518, -5}",
        "{1, 3, 5, 7, 9, 11, 13, 15, 17, 19, 21, 23, 25, 27, 29, 31, 33, 35, 37, 39, 41, 43, 45, 47, 49, 51, 53, 55, 57, 59}",
        "{130, 100, 133, 101, 136, 1000, 106, 139, 109, 112, 115, 118, 121, 124, 127}",
        "63",
    ];
    assert_eq!(out, want);
}

#[test]
fn pop_keeps_its_place_and_pops_a_big_set_in_one_pass() {
    let out = py(r#"s = set(range(10))
for _ in range(3):
    s.pop()
s.intersection_update(set(range(10)))
s.update(range(10))
print("iupd", s.pop())
s.clear()
s.update(range(10))
print("clear", s.pop())
t = s.copy()
t.update(range(10))
print("copy", t.pop())
b = set(range(0, 30000, 2))
total = 0
while len(b) > 3:
    total += b.pop()
print(total, b)
"#);
    let want = [
        "iupd 3",
        "clear 4",
        "copy 0",
        "224895012 {29994, 29996, 29998}",
    ];
    assert_eq!(out, want);
}
