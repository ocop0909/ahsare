//! Tests for docs/DESIGN_V175.md: `a + b` of two lists grows a list just made in place,
//! and slices of a list with whole-number bounds are cut where the list is.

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
fn joined_and_cut_lists_answer_as_python_and_leave_other_holders_alone() {
    let out = py(r#"def f(x):
    return x
a = [1, 2]
b = a + [3]
c = f(a) + [4]
d = a[:] + a
e = (1, 2) + (3,)
g = [] + [1, 2]
h = [1.5] + [2.5, 3.5]
k = ['x'] + [1, 2.0]
n = [[1]] + [[2]]
n[0].append(9)
m = bytearray(b'ab') + b'cd'
xs = list(range(6))
parts = [xs[:2], xs[2:], xs[-2:], xs[:-4], xs[None:3], xs[4:1], xs[10:], xs[-10:2], xs[True:3]]
t = tuple(xs)[1:3] + (9,)
try:
    bad = [1] + (2,)
except TypeError as err:
    bad = str(err)
def grow(ys):
    out = []
    for i in range(len(ys)):
        out.append([ys[i]] + ys[:i] + ys[i + 1:])
    return out
print(a, b, c, d, e, g, h, k, n, m)
print(parts, t, bad)
print(grow([1, 2, 3]), a)
"#);
    let want = [
        r#"[1, 2] [1, 2, 3] [1, 2, 4] [1, 2, 1, 2] (1, 2, 3) [1, 2] [1.5, 2.5, 3.5] ['x', 1, 2.0] [[1, 9], [2]] bytearray(b'abcd')"#,
        r#"[[0, 1], [2, 3, 4, 5], [4, 5], [0, 1], [0, 1, 2], [], [], [0, 1], [1, 2]] (1, 2, 9) can only concatenate list (not "tuple") to list"#,
        r#"[[1, 2, 3], [2, 1, 3], [3, 1, 2]] [1, 2]"#,
    ];
    assert_eq!(out, want);
}
