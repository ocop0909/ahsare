//! Tests for docs/DESIGN_V189.md: machine code reads and sets fields of objects, makes
//! them and returns them, with what the instruction list gives.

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
fn objects_made_and_set_in_machine_code() {
    let out = py(r#"class Vec2:
    def __init__(self, x, y):
        self.x = x
        self.y = y
class Body:
    def __init__(self, p):
        self.p = p
        self.tag = "b"
    def step(self):
        self.p = Vec2(self.p.x + 1, self.p.y + 2)
        self.tag = [self.p.x]
        return self.p
bs = [Body(Vec2(i, i)) for i in range(50)]
last = None
for t in range(200):
    for b in bs:
        last = b.step()
print(sum(b.p.x for b in bs), bs[7].p.y, bs[7].tag, last.x)
"#);
    assert_eq!(out, [r#"11225 407 [207] 249"#]);
}

#[test]
fn functions_return_whole_values() {
    let out = py(r#"class P:
    def __init__(self, a):
        self.a = a
def pick(i, x):
    if i % 3 == 0:
        return [i, x]
    if i % 3 == 1:
        return "s" + str(i)
    return P(i)
def same(x):
    return x
out = []
for i in range(3000):
    v = pick(i, i * 2)
    w = same(v)
    if i % 997 == 0:
        out.append(w if not isinstance(w, P) else w.a)
print(out, same(None), same((1, 2)), same({"k": 1})["k"])
"#);
    assert_eq!(out, [r#"[[0, 0], 's997', 1994, [2991, 5982]] None (1, 2) 1"#]);
}
