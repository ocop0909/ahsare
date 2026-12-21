//! Tests for docs/DESIGN_V28.md: in a program read by Python's rules, a name given an
//! element of a container (`h = d[k]`, `h = d.get(k)`, `t = obj.items`, `d[k] = b`) or another
//! name (`b = a`) shares the changes made through it, as in Python.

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

/// A whole program and what `python3` prints for it.
const SHARED: &str = r#"d = {"a": [1], "b": [2]}
g = d.get("z", [])
g.append(9)
print(d)
x = d["a"]
d["a"] = []
x.append(5)
print(d, x)
counts = {"k": 1}
n = counts["k"]
n += 1
print(counts, n)
grid = [[0, 0], [0, 0]]
for row in grid:
    row[0] = 1
print(grid)
r = grid[1]
r.append(3)
grid[0].append(4)
print(grid)
class P:
    def __init__(self):
        self.tags = []
p = P()
t = p.tags
t.append("x")
print(p.tags)
xs = [3, 1, 2]
a = xs[0]; xs[0] = xs[2]; xs[2] = a
print(xs)
people = {"ann": {"age": 3}}
q = people["ann"]
q["age"] += 1
print(people)
class Node:
    def __init__(self, v):
        self.v = v
        self.kids = []
root = Node(1)
cur = root
cur.kids.append(Node(2))
cur.v = 10
print(root.v, len(root.kids))
big = []
alias = big
for i in range(200000):
    alias.append(i)
print(len(big))
"#;

const SHARED_OUT: &[&str] = &[
    r#"{'a': [1], 'b': [2]}"#,
    r#"{'a': [], 'b': [2]} [1, 5]"#,
    r#"{'k': 1} 2"#,
    r#"[[1, 0], [1, 0]]"#,
    r#"[[1, 0, 4], [1, 0, 3]]"#,
    r#"['x']"#,
    r#"[2, 1, 3]"#,
    r#"{'ann': {'age': 4}}"#,
    r#"10 1"#,
    r#"200000"#,
];

#[test]
fn names_for_one_element_share_changes() {
    assert_eq!(out(&python(SHARED)), SHARED_OUT);
}

#[test]
fn an_ahsare_file_keeps_value_semantics() {
    let src = "d = {\"a\": [1]}\nh = d[\"a\"]\nh.push(2)\nprint(d, h)\n";
    assert_eq!(out(src), [r#"{"a": [1]} [1, 2]"#]);
    assert_eq!(out(&python(src)), ["{'a': [1, 2]} [1, 2]"]);
}

#[test]
fn grouping_with_get_and_a_store() {
    let src = "g = {}\nfor w in [\"ab\", \"ac\", \"b\"]:\n    b = g.get(w[0])\n    if b is None:\n        b = []\n        g[w[0]] = b\n    b.append(w)\nprint(g)\n";
    assert_eq!(out(&python(src)), ["{'a': ['ab', 'ac'], 'b': ['b']}"]);
}

#[test]
fn a_default_from_get_stays_out_of_the_map() {
    let src = "d = {}\nx = d.get(\"k\", [])\nx.append(1)\nprint(d, x)\n";
    assert_eq!(out(&python(src)), ["{} [1]"]);
}

#[test]
fn a_number_taken_out_is_a_copy() {
    let src = "c = {\"k\": 1}\nn = c[\"k\"]\nn += 1\nprint(c, n)\n";
    assert_eq!(out(&python(src)), ["{'k': 1} 2"]);
}

/// docs/DESIGN_V58.md: a change made in the test of an `if` goes back, `print(a.v)` keeps the
/// name, a store inside the container reads the name again, `c = b` names `b`'s element,
/// and a name that holds through a loop body is followed inside it.
const MORE: &str = r#"class Acct:
    def __init__(self, v):
        self.v = v
        self.log = []
    def take(self, k):
        if k > self.v:
            return False
        self.v -= k
        return True
    def put(self, k):
        self.v += k
xs = [Acct(10), Acct(20), Acct(30)]
d = {"a": Acct(1), "b": Acct(2)}
fails = 0
for step in range(12):
    a = xs[step % 3]
    if step % 4 == 0:
        a.put(5)
    elif not a.take(7):
        fails += 1
print(fails, [x.v for x in xs])
a = xs[0]
a.v += 1
print(xs[0].v, a.v)
a.v = 9
print(xs[0].v, a.v)
if a.take(4):
    print("took", xs[0].v)
b = d["a"]
c = b
c.put(3)
b.log.append("x")
d["a"].v += 10
print(d["a"].v, b.v, c.v, d["a"].log, c.log)
e = d["b"]
for i in range(3):
    e.put(i)
    xs[1].v += 1
    e.log.append(xs[1].v)
print(d["b"].v, d["b"].log, xs[1].v)
"#;

const MORE_OUT: &[&str] = &[
    "1 [1, 4, 14]",
    "2 2",
    "9 9",
    "took 5",
    "14 14 14 ['x'] ['x']",
    "5 [5, 6, 7] 7",
];

#[test]
fn changes_in_tests_prints_and_loops_go_back() {
    assert_eq!(out(&python(MORE)), MORE_OUT);
}

#[test]
fn an_alias_given_another_element_in_a_loop_is_not_put_back_late() {
    // The body gives `a` another element at its end: `a` is not followed into the next pass,
    // and nothing older is written over the second element.
    let src = "xs = [[0], [0]]\na = xs[0]\nfor i in range(2):\n    xs[1].append(i)\n    a = xs[1]\nprint(xs)\n";
    assert_eq!(out(&python(src)), ["[[0], [0, 0, 1]]"]);
}
