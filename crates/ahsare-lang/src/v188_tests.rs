//! Tests for docs/DESIGN_V188.md: an operator of an object goes straight to its class's
//! method, and a method whose machine code would only hand its work over stays a list.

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
fn operators_of_objects_call_their_class_method() {
    let out = py(r#"class V:
    def __init__(self, x, y):
        self.x = x
        self.y = y
    def __add__(self, o):
        return V(self.x + o.x, self.y + o.y)
    def __sub__(self, o):
        return V(self.x - o.x, self.y - o.y)
    def __mul__(self, k):
        return V(self.x * k, self.y * k)
    def __lt__(self, o):
        return self.x * self.x + self.y * self.y < o.x * o.x + o.y * o.y
    def __repr__(self):
        return "V(%s, %s)" % (self.x, self.y)
class W(V):
    def __mul__(self, k):
        return W(self.x * k * 10, self.y)
class U(V):
    pass
class D:
    def __init__(self, n):
        self.n = n
    def __add__(self, o, extra=100):
        return D(self.n + o + extra)
    def __sub__(self, o):
        return self.n - o
    def __gt__(self, o):
        return self.n > o
ps = [V(i, -i) for i in range(5)]
total = V(0, 0)
for k in range(300):
    p = ps[k % 5]
    total = total + p * 0.5 - V(1, 1)
print(total)
w = W(1, 2) * 3
u = U(1, 2) * 3
print(w, type(w).__name__, u, type(u).__name__, W(1, 1) + V(2, 2))
d = D(1)
for i in range(3):
    d = d + i
print(d.n, D(5) - 1, D(5) > 4, D(5) > 9)
print(sorted([V(3, 0), V(1, 1), V(0, 2), W(0, 1)]))
print(min(ps[1:], key=lambda v: v.x), V(1, 0) < V(0, 2), 2 * 3 + 4)
"#);
    let want = [
        r#"V(0.0, -600.0)"#,
        r#"V(30, 2) W V(3, 6) V V(3, 3)"#,
        r#"304 4 True False"#,
        r#"[V(0, 1), V(1, 1), V(0, 2), V(3, 0)]"#,
        r#"V(1, -1) True 10"#,
    ];
    assert_eq!(out, want);
}

#[test]
fn methods_whose_operators_meet_objects_give_pythons_answer() {
    let out = py(r#"class Vec:
    __slots__ = ("x", "y")
    def __init__(self, x, y):
        self.x = x
        self.y = y
    def __add__(self, o):
        return Vec(self.x + o.x, self.y + o.y)
    def __mul__(self, k):
        return Vec(self.x * k, self.y * k)
class Body:
    def __init__(self, p, v):
        self.p = p
        self.v = v
    def step(self, dt):
        self.p = self.p + self.v * dt
bodies = [Body(Vec(i, -i), Vec(1, 2)) for i in range(20)]
for t in range(300):
    for b in bodies:
        b.step(1)
print(sum(b.p.x + b.p.y for b in bodies), bodies[3].p.x, bodies[3].p.y)
"#);
    assert_eq!(out, [r#"18000 303 597"#]);
}
