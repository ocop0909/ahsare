//! Tests for docs/DESIGN_V180.md: `enumerate(xs, start)` walks a counter that starts at the
//! start read once, before the loop.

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
fn numbered_loops_with_a_start_count_as_python_counts() {
    let out = py(r#"names = ["ann", "bob", "cy"]
for n, name in enumerate(names, 1):
    print(n, name)
print(n, name)
s = 10
for i, ch in enumerate("ab", start=s):
    s += 100
    print(i, ch, s)
print(i)
def ranks(xs, first):
    out = []
    for r, x in enumerate(xs, first):
        first += 7
        out.append((r, x))
        if r == first - 5:
            break
    return out, r
print(ranks([5, 6, 7, 8], 3), ranks([], 0) if False else "skip")
k = -2
for k, v in enumerate({"p": 1, "q": 2}, k):
    pass
print(k, v)
total = 0
for i, x in enumerate(range(1000), 1):
    total += i * x
print(total)
"#);
    let want = [
        r#"1 ann"#,
        r#"2 bob"#,
        r#"3 cy"#,
        r#"3 cy"#,
        r#"10 a 110"#,
        r#"11 b 210"#,
        r#"11"#,
        r#"([(3, 5), (4, 6), (5, 7), (6, 8)], 6) skip"#,
        r#"-1 q"#,
        r#"333333000"#,
    ];
    assert_eq!(out, want);
}
