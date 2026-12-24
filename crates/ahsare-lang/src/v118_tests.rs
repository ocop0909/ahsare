//! Tests for docs/DESIGN_V118.md: `a & b`, `a | b`, `a - b` and `set(items)` walk the
//! members with the hashes they already have and fill the result's table once; members and
//! the order Python walks them in stay what they were.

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
fn set_operations_give_what_python_gives() {
    let out = py(r#"a = set(range(0, 3000, 2))
b = set(range(0, 3000, 3))
c = {7, 3, 3, 12, 9, 40, 1}
print(len(a & b), len(a | b), len(a - b), len(b - a), len(a ^ b))
print(sorted(a & b)[:6], sorted(a | b)[-4:], sorted(a - b)[:5])
print(list(c & {1, 3, 9, 100}), list(c | {2, 64}), list(c - {3, 40}))
print(sorted(set([5, 5, 1, 9, 1, 0, -3]) | {(1, 2)}, key=str))
print(a.union(c) == a | c, a.intersection(c) == a & c, a.difference(c) == a - c)
print(len(set(range(100000)) - set(range(50, 99999))))
"#);
    assert_eq!(
        out,
        [
            "500 2000 1000 500 1500",
            "[0, 6, 12, 18, 24, 30] [2994, 2996, 2997, 2998] [2, 4, 8, 10, 14]",
            "[1, 3, 9] [64, 1, 2, 3, 7, 40, 9, 12] [1, 12, 9, 7]",
            "[(1, 2), -3, 0, 1, 5, 9]",
            "True True True",
            "51",
        ]
    );
}

#[test]
fn a_set_made_with_room_still_takes_out_and_finds_members() {
    // The table made at its final size at the start must behave as one grown step by step.
    let out = py(
        r#"s = set([3, 1, 3, 2, 9, 9, 4, 4, 4, 5, 6, 7, 8, 10, 11, 12])
s.discard(3)
s.add(100)
print(len(s), 3 in s, 100 in s, 12 in s, sorted(s)[:4])
u = set(range(20)) | set(range(10, 40))
for x in range(0, 40, 2):
    u.discard(x)
print(len(u), 39 in u, 38 in u, sorted(u)[:5])
d = set(range(30)) - {1, 2}
d.add(1)
print(len(d), 1 in d, 2 in d)
"#,
    );
    assert_eq!(
        out,
        [
            "12 False True True [1, 2, 4, 5]",
            "20 True False [1, 3, 5, 7, 9]",
            "29 True False",
        ]
    );
}
