//! Tests for docs/DESIGN_V206.md: a list or map in a field of an object changed in one
//! step (`self.items.append(x)`, `self.seen[k] = v`, `self.stack.pop()`).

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
fn fields_that_hold_lists_and_maps_changed_in_place() {
    let out = py(r#"class Box:
    def __init__(self):
        self.items = [1, 2]
        self.seen = {}
        self.count = {"a": 0}
        self.n = 0
    def step(self, i):
        out = []
        self.items.append(i)
        self.seen[i % 5] = i
        self.seen["k" + str(i % 3)] = i * 2
        self.count["a"] += 1
        self.items[0] = i
        self.items[-1] = i * 3
        if len(self.items) > 6:
            out.append(self.items.pop())
            out.append(self.items.pop(0))
        alias = self.items
        self.items.append(-i)
        out.append(len(alias))
        try:
            self.count["b"] += 1
        except KeyError as e:
            out.append("KeyError")
        try:
            self.items[99] = 0
        except IndexError:
            out.append("IndexError")
        try:
            self.missing.append(1)
        except AttributeError:
            out.append("AttributeError")
        return out
b = Box()
res = []
for i in range(3000):
    res.extend(b.step(i))
print(len(res), res[:8], res[-8:])
print(b.items, sorted(map(str, b.seen.items())), b.count)
g = Box()
g.items.append(5)
g.seen["x"] = 1
print(g.items.pop(), g.items, g.seen)
"#);
    let want = [
        r#"17996 [4, 'KeyError', 'IndexError', 'AttributeError', 6, 'KeyError', 'IndexError', 'AttributeError'] ['IndexError', 'AttributeError', 8997, 2999, 6, 'KeyError', 'IndexError', 'AttributeError']"#,
        r#"[-2994, -2995, -2996, -2997, -2998, -2999] ["('k0', 5994)", "('k1', 5996)", "('k2', 5998)", '(0, 2995)', '(1, 2996)', '(2, 2997)', '(3, 2998)', '(4, 2999)'] {'a': 3000}"#,
        r#"5 [1, 2] {'x': 1}"#,
    ];
    assert_eq!(out, want);
}
