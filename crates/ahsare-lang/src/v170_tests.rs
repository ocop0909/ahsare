//! Tests for docs/DESIGN_V170.md: a list used as a queue (`popleft()`, `pop(0)`) keeps a
//! place of its first item.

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
fn queues_taken_from_the_front_answer_as_python_does() {
    let out = py(r#"from collections import deque
def bfs(n):
    q = deque([0])
    seen = {0}
    order = []
    while q:
        u = q.popleft()
        order.append(u)
        for v in (u * 2 + 1, u * 3 + 2):
            if v < n and v not in seen:
                seen.add(v)
                q.append(v)
        if q and q[0] > n // 2:
            order.append(-len(q))
    return order
o = bfs(300)
print(len(o), o[:6], o[-3:])
work = [3, 1]
done = []
while work:
    x = work.pop(0)
    done.append(x)
    if x < 40:
        work.append(x * 2)
        work.append(x * 2 + 1)
print(len(done), done[-3:], len(work))
try:
    work.pop(0)
except IndexError as e:
    print("empty", e)
"#);
    assert_eq!(
        out,
        [
            "35 [0, 1, 2, 3, 5, 8] [287, -1, 255]",
            "110 [77, 78, 79] 0",
            "empty pop from empty list"
        ]
    );
}
