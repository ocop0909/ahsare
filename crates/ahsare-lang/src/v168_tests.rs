//! Tests for docs/DESIGN_V168.md: an `__init__` that only sets fields from its arguments
//! makes the record with those fields at once.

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
fn objects_made_at_once_answer_as_python_does() {
    let out = py(r#"class Vec:
    def __init__(self, x, y=0):
        """A point."""
        self.x = x
        self.y = y
    def plus(self, o):
        return Vec(self.x + o.x, self.y + o.y)
    def grow(self):
        self.size = abs(self.x) + abs(self.y)
        return self
class Box:
    def __init__(self, items):
        self.items = list(items)
        self.n = len(self.items)
class Named(Vec):
    def __init__(self, name, x):
        super().__init__(x, x)
        self.name = name
v = Vec(1, 2)
for i in range(5):
    v = v.plus(Vec(i))
b = Box((3, 4))
b.items.append(5)
n = Named("p", 3)
print(v.x, v.y, Vec(7).y, v.grow().size, b.items, b.n, n.name, n.plus(v).x, Vec(1) == Vec(1, 0))
"#);
    assert_eq!(out, ["11 2 0 13 [3, 4, 5] 2 p 14 False"]);
}

#[test]
fn a_function_that_only_makes_a_record_gives_it() {
    let src = "model P:\n    x: Int\n    y: Int\nfn make(a: Int, b: Int) -> P:\n    return P(x: a, y: b)\nlet p = make(1, 2)\nprint(p.x + p.y)\n";
    let i = AhsareInterpreter::from_source(src).expect("runs");
    assert_eq!(i.logs, ["3"]);
}
