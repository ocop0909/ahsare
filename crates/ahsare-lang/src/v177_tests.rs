//! Tests for docs/DESIGN_V177.md: `(r, c) in seen`, `d[(r, c)]` and `seen.add(v)` on a set
//! handed to a function answer as Python does, with no tuple made to ask.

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
fn tuple_keys_and_added_members_answer_as_python_does() {
    let out = py(r#"def visit(seen, d, cells):
    for r, c in cells:
        if (r, c) in seen or (r, c + 0.0) in d:
            continue
        seen.add((r, c))
        d[(r, c)] = len(seen)
        seen.add((r, -c))
    return (1, 1) in seen, (True, 2.0) in seen, (9, 9) not in d, d.get((1, 2)), d[(True, 2)]
s = set()
d = {}
print(visit(s, d, [(1, 1), (1, 2), (1, 1), (2, 1), (0, 0)]), sorted(s), sorted(d.items()))
def grow(seen, x):
    seen.add(x)
    seen.add([x, x][0] * 2)
    return seen
print(sorted(grow(set(), 3)), sorted(grow({1}, (2, 3)), key=str))
def wrong(m):
    try:
        m.add((1, 2))
    except AttributeError as e:
        return str(e)
print(wrong({}), wrong([1]))
pairs = [(1, 2), (3, 4)]
print((1, 2) in pairs, (2, 1) in pairs, (1, 2, 3) in {(1, 2, 3): 0}, (-0.0, 1) in {(0, 1)})
"#);
    let want = [
        r#"(True, True, True, 3, 3) [(0, 0), (1, -2), (1, -1), (1, 1), (1, 2), (2, -1), (2, 1)] [((0, 0), 7), ((1, 1), 1), ((1, 2), 3), ((2, 1), 5)]"#,
        r#"[3, 6] [(2, 3), (2, 3, 2, 3), 1]"#,
        r#"'dict' object has no attribute 'add' 'list' object has no attribute 'add'"#,
        r#"True False True True"#,
    ];
    assert_eq!(out, want);
}
