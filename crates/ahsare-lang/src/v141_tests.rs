//! Tests for docs/DESIGN_V141.md: `next(iter(x))` gives the first item without a list of
//! them all.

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
fn next_of_iter_is_the_first_item() {
    let out = py(r#"s = {5, 3, 9}
print(next(iter(s)), next(iter([4, 5])), next(iter("ab")), next(iter({"a": 1, "b": 2})), next(iter(set()), "none"), next(iter(range(3, 9))))
d = set(range(0, 40, 3))
d |= {100, 200}
while d:
    v = next(iter(d))
    d.discard(v)
    print(v, end=" ")
print()
it = iter([1, 2, 3])
print(next(it), next(it), list(it))
try:
    next(iter(set()))
except StopIteration:
    print("stop")
"#);
    let want = [
        "9 4 a a none 3",
        "0 33 3 36 100 6 39 200 9 12 15 18 21 24 27 30 ",
        "1 2 [3]",
        "stop",
    ];
    assert_eq!(out, want);
}
