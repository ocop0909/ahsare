//! Tests for docs/DESIGN_V173.md: a Python loop of two names updates names set before it,
//! and a loop at the top of a script that numbers its items walks a counter.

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
fn loop_names_set_before_the_loop_hold_the_last_item_after_it() {
    let out = py(r#"xs = [3, 4]
ps = [(1, 2), (5, 6)]
d = {'a': 1, 'b': 2}
def tuple_pairs():
    i = 99
    for i, k in ps:
        pass
    return i, k
def zipped():
    i = 99
    for i, k in zip(xs, xs):
        pass
    return i, k
def numbered():
    k = 99
    for i, k in enumerate(xs):
        pass
    return i, k
def numbered_set_inside():
    i = 99
    for i, k in enumerate(xs):
        i = i * 10
    return i, k
def items():
    v = 0
    for k, v in d.items():
        pass
    return k, v
def written_out():
    a = 0
    for a, b in [(7, 8), (9, 10)]:
        pass
    return a, b
def stopped():
    i = -1
    for i, x in enumerate(xs):
        if x == 3:
            break
    return i, x
print(tuple_pairs(), zipped(), numbered(), numbered_set_inside(), items(), written_out(), stopped())
i = 99
for i, k in enumerate([3, 4]):
    pass
print(i, k)
total = 0
for n, (a, b) in enumerate(ps):
    total += n * a + b
print(total, n, a, b)
for i, x in enumerate(xs, 5):
    print(i, x)
print(i, x)
"#);
    let want = [
        r#"(5, 6) (4, 4) (1, 4) (10, 4) ('b', 2) (9, 10) (0, 3)"#,
        r#"1 4"#,
        r#"13 1 5 6"#,
        r#"5 3"#,
        r#"6 4"#,
        r#"6 4"#,
    ];
    assert_eq!(out, want);
}

#[test]
fn a_numbered_loop_at_the_top_of_a_script_counts_its_items() {
    let out = py(r#"nums = [(i * 7) % 11 for i in range(30)]
seen = {}
pairs = 0
i = -1
for i, x in enumerate(nums):
    if 11 - x in seen:
        pairs += 1
    seen[x] = i
print(pairs, i, x, len(seen))
for i, x in enumerate([]):
    pass
print(i, x)
"#);
    assert_eq!(out, ["22 29 5 11", "29 5"]);
}
