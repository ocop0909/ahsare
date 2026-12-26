//! Tests for docs/DESIGN_V201.md: `getattr` and `hasattr` of a number, a text, a list or
//! `None`, as Python answers them.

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
fn attributes_of_values_that_are_no_objects() {
    let out = py(r#"class B:
    def __init__(self, p):
        self.p = p
for v in [5, 2.5, "s", None, [1], (1, 2), True]:
    b = B(v)
    print(getattr(b.p, "x", "dflt"), hasattr(b.p, "x"), hasattr(b.p, "upper"), hasattr(b.p, "append"), hasattr(b.p, "real"), hasattr(b.p, "count"))
try:
    getattr(5, "x")
except AttributeError as e:
    print("AE", e)
try:
    getattr(None, "x")
except AttributeError as e:
    print("AE", e)
"#);
    let want = [
        r#"dflt False False False True False"#,
        r#"dflt False False False True False"#,
        r#"dflt False True False False True"#,
        r#"dflt False False False False False"#,
        r#"dflt False False True False True"#,
        r#"dflt False False False False True"#,
        r#"dflt False False False True False"#,
        r#"AE 'int' object has no attribute 'x'"#,
        r#"AE 'NoneType' object has no attribute 'x'"#,
    ];
    assert_eq!(out, want);
}
