//! Tests for docs/DESIGN_V158.md: a loop over a written-out tuple or list walks its items
//! with no list made, and tuple keys of whole numbers are written in one pass.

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
fn loops_over_written_out_items_take_them_in_order_once() {
    let out = py(r#"def f(n):
    print("f", n)
    return n * 10
x = 5
for x in (x + 1, x + 2, f(3)):
    print(x)
print("after", x)
for a, b in ((1, "a"), (2, "b"), (f(1), -3.5)):
    if a == 2:
        continue
    print(a, b)
for w in [1, 2, 3, 4, 5]:
    if w == 3:
        break
else:
    print("no")
print("w", w)
k = 0
while k < 3:
    for e in (k, k + 1):
        if e == 2:
            break
    else:
        print("no break", k)
    k += 1
"#);
    let want = [
        "f 3", "6", "7", "30", "after 30", "f 1", "1 a", "10 -3.5", "w 3", "no break 0",
    ];
    assert_eq!(out, want);
}

#[test]
fn grid_steps_and_tuple_keys_answer_as_python_does() {
    let out = py(r#"dist = {(0, 0): 0}
todo = [(0, 0)]
while todo:
    x, y = todo.pop(0)
    for dx, dy in ((1, 0), (-1, 0), (0, 1), (0, -1)):
        nx, ny = x + dx, y + dy
        if 0 <= nx < 4 and 0 <= ny < 3 and (nx, ny) not in dist:
            dist[(nx, ny)] = dist[(x, y)] + 1
            todo.append((nx, ny))
print(len(dist), dist[(3, 2)], max(dist.values()))
d = {(1, 2): "a", (True, 2): "b", (1.0, 2): "c", (-1, 2**40): "d"}
print(d, (1, 2.0) in d, d[(-1, 2**40)])
"#);
    let want = [
        "12 5 5",
        "{(1, 2): 'c', (-1, 1099511627776): 'd'} True d",
    ];
    assert_eq!(out, want);
}
