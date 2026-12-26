//! Tests for docs/DESIGN_V200.md: a field of a record a place's record holds, read by
//! machine code in one step.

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
fn a_field_of_a_field_through_shapes_that_change() {
    let out = py(r#"class Vec2:
    def __init__(self, x, y):
        self.x = x
        self.y = y
class Other:
    def __init__(self, y, x):
        self.y = y
        self.x = x
class Body:
    def __init__(self, p):
        self.p = p
    def step(self):
        self.p = Vec2(self.p.x + 1, self.p.y + 2)
    def total(self):
        return self.p.x + self.p.y
bs = [Body(Vec2(i, i * 0.5)) for i in range(50)]
for t in range(300):
    for b in bs:
        b.step()
print(sum(b.p.x for b in bs), sum(b.total() for b in bs))
bs[3].p = Other(10, 20)
bs[4].p = Vec2(2.5, True)
out = []
for b in bs[:6]:
    out.append(b.total())
print(out)
bs[5].p = None
try:
    print(bs[5].total())
except AttributeError as e:
    print("AttributeError")
"#);
    let want = [
        r#"16225 46837.5"#,
        r#"[900.0, 901.5, 903.0, 30, 3.5, 907.5]"#,
        r#"AttributeError"#,
    ];
    assert_eq!(out, want);
}
