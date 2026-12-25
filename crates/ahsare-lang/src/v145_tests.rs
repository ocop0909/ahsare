//! Tests for docs/DESIGN_V145.md: a tuple key holding `True` or `2.0` is the same key as one
//! holding the whole number, and keeps the form it was first written in; so does `-0.0`.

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
fn tuple_keys_with_bools_and_whole_floats_are_one_key() {
    let out = py(r#"d = {(True, 1): "a", (2.0, 1): "b"}
d[(1, 1)] = "c"
d[(2, 1)] = "d"
print(d, len(d), d[(1.0, 1)], (True, 1) in d)
s = {(1, (2.0, False)), (1, (2, 0)), (True, (2, 0.0))}
print(s, len(s))
e = {}
for x in [0.5, 1.5, 2.0]:
    e[(x, 1)] = str(x)
print(e, sorted(str(k) for k in e))
del d[(1, 1.0)]
print(d)
d = {-0.0: 1}
d[0] = 2
print(d, {0: 1, -0.0: 2}, {(-0.0, 1): 3})
"#);
    let want = [
        "{(True, 1): 'c', (2.0, 1): 'd'} 2 c True",
        "{(1, (2.0, False))} 1",
        "{(0.5, 1): '0.5', (1.5, 1): '1.5', (2.0, 1): '2.0'} ['(0.5, 1)', '(1.5, 1)', '(2.0, 1)']",
        "{(2.0, 1): 'd'}",
        "{-0.0: 2} {0: 2} {(-0.0, 1): 3}",
    ];
    assert_eq!(out, want);
}
