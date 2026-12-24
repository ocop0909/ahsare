//! Tests for docs/DESIGN_V119.md: `a & b`, `a | b`, `a - b` and `set(items)` walk the
//! members with the hashes they already have and fill the result's table once; members and
//! the order Python walks them in stay what they were. `xs.clear()` of a name empties the
//! list, map or set in place. `m[k].append(v)` with a whole-number key adds where the list
//! is. A name a `global` line gives the script is the script's wherever the script sets it.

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

const CLEARS: &str = r#"from collections import defaultdict, Counter, deque
m = {1: 2, 3: 4}; alias = m
m.clear(); print(m, alias, len(alias))
m[5] = 6; print(alias)
s = {1, 2, 3}; s.clear(); s.add(9); print(s, type(s).__name__)
xs = [1, 2, 3]; ys = xs; xs.clear(); print(xs, ys); xs.append(4); print(ys)
d = defaultdict(list); d[1].append(2); d.clear(); d[3].append(4); print(dict(d))
c = Counter("hello"); c.clear(); c["a"] += 1; print(c)
class Box:
    def __init__(self): self.items = [1, 2]
b = Box(); b.items.clear(); print(b.items)
def f(m):
    m.clear()
g = {1: 1}; f(g); print(g)
q = deque([1, 2]); q.clear(); print(len(q))
memo = {}
def ways(n):
    if n <= 1: return 1
    if n in memo: return memo[n]
    memo[n] = ways(n - 1) + ways(n - 2)
    return memo[n]
print(ways(50)); memo.clear(); print(len(memo), ways(10))
t = (1, 2)
try:
    t.clear()
except AttributeError as e:
    print("AttributeError")
"#;

const CLEARED: [&str; 13] = [
    "{} {} 0",
    "{5: 6}",
    "{9} set",
    "[] []",
    "[4]",
    "{3: [4]}",
    "Counter({'a': 1})",
    "[]",
    "{}",
    "0",
    "20365011074",
    "0 89",
    "AttributeError",
];

#[test]
fn clear_empties_lists_maps_and_sets_in_place() {
    let out = py(CLEARS);
    assert_eq!(out, CLEARED);
}

#[test]
fn clear_in_a_built_program_gives_what_the_interpreter_gives() {
    if !crate::aot_dyn_tests::native_toolchain_ready() {
        return;
    }
    let src = r#"m = {1: 2, 3: 4}
m.clear()
m[5] = 6
s = {1, 2, 3}
s.clear()
s.add(9)
xs = [1, 2, 3]
xs.clear()
xs.append(4)
memo = {}
def ways(n):
    if n <= 1: return 1
    if n in memo: return memo[n]
    memo[n] = ways(n - 1) + ways(n - 2)
    return memo[n]
w = ways(50)
memo.clear()
print(m, s, xs, w, len(memo), ways(10))
"#;
    crate::aot_dyn_tests::assert_same_run(&source_for_path(Path::new("t.py"), src.to_string()));
}

#[test]
fn append_to_a_list_under_a_whole_number_key() {
    let out = py(r#"from collections import defaultdict
d = defaultdict(list)
for i in range(3000):
    d[i % 10].append(i)
m = {k: [] for k in range(-3, 3)}
for i in range(60):
    m[i % 6 - 3].append(i)
print(len(d), d[7][:3], sum(len(v) for v in d.values()), m[-3][:3], m[2][-1])
"#);
    assert_eq!(out, ["10 [7, 17, 27] 3000 [0, 6, 12] 59"]);
}

#[test]
fn a_global_line_gives_the_script_its_name_wherever_the_script_sets_it() {
    // Set after other lines of the script.
    let out = py(r#"x = 5
calls = 0
best = None
def track(v):
    global calls, best
    calls += 1
    if best is None or v > best:
        best = v
for v in [4, 9, 2, 9]:
    track(v)
print(calls, best)
"#);
    assert_eq!(out, ["4 9"]);
    // Set inside a block of the script.
    let out = py(r#"data = [3, 1, 2]
if len(data) > 0:
    total = 0
def add(v):
    global total
    total = total + v
for d in data:
    add(d)
print(total)
"#);
    assert_eq!(out, ["6"]);
    // Set only by functions.
    let out = py(r#"items = []
def setup():
    global count
    count = 10
setup()
def bump():
    global count
    count += 1
bump()
print(count)
"#);
    assert_eq!(out, ["11"]);
}
