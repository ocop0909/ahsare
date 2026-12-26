//! Tests for docs/DESIGN_V174.md: in a program whose class takes `+`, `*` or `<`, two
//! numbers are worked out without the call of the operator's function.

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
fn numbers_and_objects_beside_a_class_with_operators_answer_as_python_does() {
    let out = py(r#"class V:
    def __init__(self, v):
        self.v = v
    def __add__(self, o):
        return V(self.v + (o.v if isinstance(o, V) else o))
    def __radd__(self, o):
        return V(o + self.v)
    def __mul__(self, k):
        return V(self.v * k)
    def __lt__(self, o):
        return self.v < o.v
s = 0
for i in range(1000):
    s = s + i * 3 - 1
t = V(0)
for i in range(10):
    t = t + V(i) * 2
print(s, t.v, (1 + V(2)).v, (V(1) + 2.5).v, V(1) < V(2), 3 < 4, "a" + "b", [1] + [2], 2**62 + 2**62, 0.1 + 0.2, True + 1)
"#);
    assert_eq!(
        out,
        ["1497500 90 3 3.5 True True ab [1, 2] 9223372036854775808 0.30000000000000004 2"]
    );
}
