//! Tests for docs/DESIGN_V33.md: Python's operators on sets and bits, `*args` and
//! `**kwargs`, `f(*xs)`, `nonlocal` and slice assignment, each against what `python3`
//! prints for the same program.

use super::*;

fn out(src: &str) -> Vec<String> {
    match AhsareInterpreter::from_source_keeping_output(src) {
        Ok(interp) => interp.logs().to_vec(),
        Err((e, logs)) => panic!("program failed: {e}\nafter output {logs:?}\n{src}"),
    }
}

fn python(src: &str) -> String {
    format!("{src}{}\n", crate::lexer::PYTHON_RULES_LINE)
}

fn same_as_python(src: &str, want: &str) {
    let want: Vec<String> = want.lines().map(str::to_string).collect();
    assert_eq!(out(&python(src)), want, "{src}");
}

#[test]
fn set_and_bit_operators_print_what_python_prints() {
    same_as_python(
        r#"a = {1, 2, 3}
b = {3, 4}
print(sorted(a | b), sorted(a & b), sorted(a - b), sorted(a ^ b))
a |= {9}
a -= {1}
print(sorted(a), 6 | 3, 6 & 3, 6 ^ 3, True | False)
d = {"x": 1} | {"y": 2, "x": 5}
print(d)
mask = 0
for bit in [0, 2]:
    mask |= 1 << bit if False else (1 if bit == 0 else 4)
print(mask, 5 & 1 == 1)
seen = set()
seen.add(3)
print(sorted(seen | {1}))
"#,
        r#"[1, 2, 3, 4] [3] [1, 2] [1, 2, 4]
[2, 3, 9] 7 2 5 True
{'x': 5, 'y': 2}
5 True
[1, 3]
"#,
    );
}

#[test]
fn star_arguments_print_what_python_prints() {
    same_as_python(
        r#"def f(*args, **kwargs):
    return len(args)
print(f(1, 2))
def area(w, h):
    return w * h
dims = [3, 4]
print(area(*dims))
def total(first, *rest):
    return first + sum(rest)
print(total(1, 2, 3, 4))
print(total(*[5, 6, 7]))
print(total(10))
def show(name, *items, sep=", ", **opts):
    out = name + ": " + sep.join(str(i) for i in items)
    for k in sorted(opts):
        out += " " + k + "=" + str(opts[k])
    return out
print(show("a", 1, 2, 3))
print(show("b", 4, sep="|", color="red", size=3))
opts = {"x": 1, "y": 2}
print(show("c", **opts))
def point(x, y, z=0):
    return [x, y, z]
print(point(**{"x": 1, "y": 2}))
print(point(*[1, 2], z=9))
xs = [1, 2, 3]
print(*xs)
print(*xs, sep="-")
print("start", *xs, "end")
rows = [[1, 2, 3], [4, 5, 6]]
print([list(p) for p in zip(*rows)])
print(max(*xs), min(*xs))
def deco(func):
    def wrapper(*args, **kwargs):
        print("calling")
        return func(*args, **kwargs)
    return wrapper
def add(a, b):
    return a + b
add2 = deco(add)
print(add2(2, 3))
def apply(g, *a):
    return g(*a)
print(apply(area, 6, 7))
print(apply(lambda p, q: p - q, 10, 4))
def count(*a):
    return len(a)
fns = [count]
print(fns[0](*[1, 2, 3]))
def mean(*nums):
    return sum(nums) / len(nums) if nums else 0
print(mean(1, 2, 3, 4))
print(mean())
"#,
        r#"2
12
10
18
10
a: 1, 2, 3
b: 4 color=red size=3
c:  x=1 y=2
[1, 2, 0]
[1, 2, 9]
1 2 3
1-2-3
start 1 2 3 end
[[1, 4], [2, 5], [3, 6]]
3 1
calling
5
42
6
3
2.5
0
"#,
    );
}

#[test]
fn nonlocal_prints_what_python_prints() {
    same_as_python(
        r#"def make_counter():
    count = 0
    def bump():
        nonlocal count
        count += 1
        return count
    return bump
c = make_counter()
c()
print(c())
def outer(start):
    total = start
    seen = 0
    def add(v):
        nonlocal total, seen
        total = total + v
        seen += 1
    for i in range(5):
        add(i)
    return total, seen
t, s = outer(100)
print(t, s)
def search(grid):
    best = None
    def visit(r):
        nonlocal best
        if best is None or r > best:
            best = r
    for row in grid:
        for v in row:
            visit(v)
    return best
print(search([[3, 9], [4, 1]]))
def acc():
    n = 0
    def inc(k=1):
        nonlocal n
        n += k
        return n
    def get():
        return n
    inc(); inc(5)
    return get()
print(acc())
"#,
        r#"2
110 5
9
6
"#,
    );
}

#[test]
fn slice_assignment_prints_what_python_prints() {
    same_as_python(
        r#"xs = [1, 2, 3, 4, 5]
xs[1:3] = [20, 30, 40]
print(xs)
xs[:2] = []
print(xs)
xs[-1:] = [9, 9]
print(xs)
xs[:] = range(3)
print(xs)
del xs[1:]
print(xs)
class B:
    def __init__(self):
        self.items = [1, 2, 3]
b = B()
b.items[0:1] = ["a", "b"]
print(b.items)
grid = [[0] * 4 for _ in range(2)]
grid[1][1:3] = [7, 7]
print(grid)
ys = list(range(10))
ys[::2] = [0] * 5
print(ys)
ys[1::3] = "abc"
print(ys)
ys[::-3] = [7, 7, 7, 7]
print(ys)
s = bytearray([1]) * 8
s[0] = s[1] = 0
s[4::2] = bytes(2)
print(list(s), sum(s))
try:
    ys[::2] = [1]
except ValueError as e:
    print("ValueError", e)
"#,
        r#"[1, 20, 30, 40, 4, 5]
[30, 40, 4, 5]
[30, 40, 4, 9, 9]
[0, 1, 2]
[0]
['a', 'b', 2, 3]
[[0, 0, 0, 0], [0, 7, 7, 0]]
[0, 1, 0, 3, 0, 5, 0, 7, 0, 9]
[0, 'a', 0, 3, 'b', 5, 0, 'c', 0, 9]
[7, 'a', 0, 7, 'b', 5, 7, 'c', 0, 7]
[0, 0, 1, 1, 0, 1, 0, 1] 4
ValueError attempt to assign sequence of size 1 to extended slice of size 5
"#,
    );
}

/// The same lines in a file of Ahsare's own: each was an error before, so nothing changes.
#[test]
fn the_new_lines_run_in_an_ahsare_file_too() {
    assert_eq!(
        out("fn total(first, *rest) = first + sum(rest)\nprint(total(1, 2, 3))\nxs = [4, 5]\nprint(total(*xs))\nprint(6 | 3, 6 & 3, 1 << 4)\n"),
        ["6", "9", "7 2 16"]
    );
}

#[test]
fn a_spread_into_too_many_parameters_says_so() {
    let e = AhsareInterpreter::from_source(&python(
        "def f(a):\n    return a\nxs = [2]\nprint(f(1, *xs))\n",
    ))
    .err()
    .map(|e| e.to_string())
    .unwrap_or_default();
    assert!(e.contains("takes 1 argument(s) without a name"), "{e}");
    let e = AhsareInterpreter::from_source(&python(
        "def f():\n    def g():\n        nonlocal q\n    return g\n",
    ))
    .err()
    .map(|e| e.to_string())
    .unwrap_or_default();
    assert!(e.contains("`nonlocal q` names no variable"), "{e}");
}
