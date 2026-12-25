//! Tests for docs/DESIGN_V144.md: `True`, `False` and a `Float` such as `2.0` as keys are
//! the same key as the whole number they equal, and print as Python first wrote them; a
//! text of as many characters as names is unpacked into them.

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
fn bool_and_whole_float_keys_print_as_python_wrote_them() {
    let out = py(r#"d = {}
for x in [3, -1, 0, 5, 2]:
    d.setdefault(x > 0, []).append(x)
print(d, d[True], d[1], 1 in d, True in d)
e = {1: "a"}
e[True] = "b"
e[1.0] = "c"
print(e, len(e))
f = {2.0: "x", 0.5: "y"}
f[2] = "z"
print(f, f[2], list(f), sorted(f))
s = {True, 1, 2.0, 2, 3}
print(s, len(s))
g = {False: 0}
del g[0]
print(g, {True: 1} == {1: 1})
print({True: [1.0]})
e2 = {True: 1, 1.0: 2}
print(e2, len(e2))
print([k + "-" + v for k, v in ["ab", "cd"]], {k: v for k, v in ["xy", "zw"]})
x2, y2 = "hi"
print(y2, x2)
try:
    p2, q2 = "abc"
except ValueError as err:
    print(err)
"#);
    let want = [
        "{True: [3, 5, 2], False: [-1, 0]} [3, 5, 2] [3, 5, 2] True True",
        "{1: 'c'} 1",
        "{2.0: 'z', 0.5: 'y'} z [2.0, 0.5] [0.5, 2.0]",
        "{True, 2.0, 3} 3",
        "{} True",
        "{True: [1.0]}",
        "{True: 2} 1",
        "['a-b', 'c-d'] {'x': 'y', 'z': 'w'}",
        "i h",
        "too many values to unpack (expected 2)",
    ];
    assert_eq!(out, want);
}
