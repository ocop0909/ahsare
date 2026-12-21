//! Tests for docs/DESIGN_V24.md: a function as a value, a function inside a function and
//! `class`, written as in Python and read as functions, records and texts; the truth of
//! `()` and of a record; a name set in a block living to the end of its function.

use super::*;

fn out(src: &str) -> Vec<String> {
    match AhsareInterpreter::from_source_keeping_output(src) {
        Ok(interp) => interp.logs().to_vec(),
        Err((e, logs)) => panic!("program failed: {e}\nafter output {logs:?}\n{src}"),
    }
}

fn err(src: &str) -> String {
    match AhsareInterpreter::from_source(src) {
        Ok(interp) => panic!("expected an error, got output {:?}\n{src}", interp.logs()),
        Err(e) => e.to_string(),
    }
}

/// Programs that every engine runs: the interpreter here, the built program in
/// `aot_dyn_tests.rs`.
pub(crate) const NATIVE_PROGRAMS: &[(&str, &[&str])] = &[
    (
        r#"class Shape:
    sides = 0
    def __init__(self, name):
        self.name = name
    def area(self):
        return 0
    def describe(self):
        return f"{self.name} with area {self.area()}"

class Rect(Shape):
    sides = 4
    def __init__(self, w, h):
        super().__init__("rect")
        self.w = w
        self.h = h
    def area(self):
        return self.w * self.h

class Square(Rect):
    def __init__(self, s):
        super().__init__(s, s)
        self.name = "square"

shapes = [Shape("blob"), Rect(2, 3), Square(4)]
for s in shapes:
    print(s.describe())
print(isinstance(shapes[2], Rect), isinstance(shapes[0], Rect), isinstance(shapes[1], Shape))
print(sum(s.area() for s in shapes))
print(max(shapes, key=lambda s: s.area()).name)
print(sorted([s.name for s in shapes]))
print(shapes[1].sides, shapes[0].sides)
"#,
        &[
            r#"blob with area 0"#,
            r#"rect with area 6"#,
            r#"square with area 16"#,
            r#"true false true"#,
            r#"22"#,
            r#"square"#,
            r#"["blob", "rect", "square"]"#,
            r#"4 0"#,
        ],
    ),
    (
        r#"class Stack:
    def __init__(self):
        self.items = []
    def push(self, x):
        self.items.append(x)
    def pop(self):
        return self.items.pop()
    def peek(self):
        return self.items[-1]
    def __len__(self):
        return len(self.items)
    def empty(self):
        return len(self.items) == 0

class Counter2:
    def __init__(self):
        self.counts = {}
    def add(self, key, n=1):
        self.counts[key] = self.counts.get(key, 0) + n
    def get(self, key):
        return self.counts.get(key, 0)
    def top(self):
        return sorted(self.counts.items(), key=lambda kv: (-kv[1], kv[0]))

s = Stack()
for i in range(5):
    s.push(i * i)
print(s.pop(), s.peek(), s.empty())
xs = [3, 1]
xs.append(7)
print(xs.pop(), xs)
c = Counter2()
for w in "the cat and the hat and the bat".split():
    c.add(w)
c.add("cat", n=5)
print(c.get("the"), c.get("dog"), c.top()[:2])
d = {"a": 1}
print(d.get("a"), d.get("z", 0))
seen = set()
seen.add(3)
print(len(seen))
"#,
        &[
            r#"16 9 false"#,
            r#"7 [3, 1]"#,
            r#"3 0 [["cat", 6], ["the", 3]]"#,
            r#"1 0"#,
            r#"1"#,
        ],
    ),
    (
        r#"def make_adder(n):
    def add(x):
        return x + n
    return add

def compose(f, g):
    return lambda x: f(g(x))

def apply_twice(f, x):
    return f(f(x))

def square(x):
    return x * x

add5 = make_adder(5)
print(add5(1), make_adder(10)(1))
print(apply_twice(square, 3), apply_twice(add5, 0))
h = compose(square, add5)
print(h(1))
ops = {"sq": square, "add5": add5, "neg": lambda x: -x}
for name in sorted(ops):
    print(name, ops[name](4))
fs = [square, add5]
print([f(2) for f in fs])
print(list(map(square, [1, 2, 3])), sorted([3, -1, 2], key=abs))

def walk(tree):
    out = []
    def visit(node, depth):
        if isinstance(node, list):
            for child in node:
                visit(child, depth + 1)
        else:
            out.append((node, depth))
    visit(tree, 0)
    return out
print(walk([1, [2, [3, 4]], 5]))

def counter_demo():
    total = 0
    items = []
    def record(v):
        items.append(v)
        return len(items)
    record(3)
    record(4)
    return items, total
print(counter_demo())

def run(callback, n=2):
    return [callback(i) for i in range(n)]
print(run(lambda i: i * 10), run(square, n=4))
"#,
        &[
            r#"6 11"#,
            r#"81 10"#,
            r#"36"#,
            r#"add5 9"#,
            r#"neg -4"#,
            r#"sq 16"#,
            r#"[4, 7]"#,
            r#"[1, 4, 9] [-1, 2, 3]"#,
            r#"[[1, 1], [2, 2], [3, 3], [4, 3], [5, 1]]"#,
            r#"[[3, 4], 0]"#,
            r#"[0, 10] [0, 1, 4, 9]"#,
        ],
    ),
    (
        r#"from dataclasses import dataclass

@dataclass
class Point:
    x: int
    y: int = 0

    def dist(self, other):
        return abs(self.x - other.x) + abs(self.y - other.y)

class Node:
    def __init__(self, val, nxt=None):
        self.val = val
        self.next = nxt

class Grid:
    def __init__(self, w, h):
        self.w = w
        self.h = h
        self.cells = [[0] * w for _ in range(h)]
        self.pos = Point(0, 0)
    def move(self, dx, dy):
        self.pos.x += dx
        self.pos.y += dy
        self.cells[self.pos.y][self.pos.x] += 1
    def total(self):
        return sum(sum(row) for row in self.cells)

p = Point(1, 2)
q = Point(4)
print(p.x, p.y, q.y, p.dist(q), p == Point(1, 2))
g = Grid(3, 2)
g.move(1, 0)
g.move(1, 1)
g.move(0, 0)
print(g.pos.x, g.pos.y, g.total(), g.cells)
head = None
for v in [3, 2, 1]:
    head = Node(v, head)
node = head
vals = []
while node is not None:
    vals.append(node.val)
    node = node.next
print(vals)
class Empty:
    pass
e = Empty()
print(isinstance(e, Empty))
"#,
        &[
            r#"1 2 0 5 true"#,
            r#"2 1 3 [[0, 1, 0], [0, 0, 2]]"#,
            r#"[1, 2, 3]"#,
            r#"true"#,
        ],
    ),
    (
        r#"class ParseError(Exception):
    pass

class Tokenizer:
    def __init__(self, text):
        self.text = text
        self.pos = 0
    def next(self):
        while self.pos < len(self.text) and self.text[self.pos] == " ":
            self.pos += 1
        if self.pos >= len(self.text):
            return None
        ch = self.text[self.pos]
        if ch.isdigit():
            start = self.pos
            while self.pos < len(self.text) and self.text[self.pos].isdigit():
                self.pos += 1
            return ("num", int(self.text[start:self.pos]))
        self.pos += 1
        if ch in "+-*/()":
            return ("op", ch)
        raise ParseError("bad char " + ch)

def tokens(text):
    t = Tokenizer(text)
    out = []
    while True:
        tok = t.next()
        if tok is None:
            break
        out.append(tok)
    return out

def evaluate(text):
    toks = tokens(text)
    pos = 0
    def peek():
        return toks[pos] if pos < len(toks) else None
    result = 0
    sign = 1
    for kind, val in toks:
        if kind == "num":
            result += sign * val
        elif val == "-":
            sign = -1
        else:
            sign = 1
    return result

print(tokens("12 + 3"))
print(evaluate("12 + 3 - 5"))
try:
    tokens("1 ? 2")
except ParseError as e:
    print("caught", e)
for line in ["1+1", "2 $"]:
    try:
        print(evaluate(line))
    except ParseError as err:
        print("error:", err)
last = None
for i in range(3):
    if i == 1:
        found = i
    last = i
print(found, last, i)
"#,
        &[
            r#"[["num", 12], ["op", "+"], ["num", 3]]"#,
            r#"10"#,
            r#"caught bad char ?"#,
            r#"2"#,
            r#"error: bad char $"#,
            r#"1 2 2"#,
        ],
    ),
    (
        r#"import sys
def fmt(t):
    return '%02d:%02d' % (t // 60, t % 60)
def classify(n):
    if n > 10:
        label = "big"
    for i in range(n):
        if i * i > n:
            break
    if n > 3:
        return label if n > 10 else i
    return i
def first_missing(xs):
    found = None
    for i, (name, count) in enumerate(xs):
        if not count:
            found = name
    if not found:
        return "none"
    return found
def main():
    fn = {"a": 1}.get("b")
    if fn is None:
        print("no fn")
    print(fmt(75), classify(20), classify(5), classify(2))
    print(first_missing([("a", 1), ("b", 0)]), first_missing([("a", 1)]))
    node = None
    if not node:
        print("empty")
if __name__ == "__main__":
    import threading
    sys.setrecursionlimit(100000)
    threading.stack_size(64 * 1024 * 1024)
    t = threading.Thread(target=main)
    t.start()
    t.join()
"#,
        &[r#"no fn"#, r#"01:15 big 3 1"#, r#"b none"#, r#"empty"#],
    ),
    (
        r#"def stats(vals, words):
    halves = [v // 2 for v in vals]
    thirds = [(v + 1) // 3 for v in vals]
    mid = (len(vals) - 1) // 2
    out = []
    for i, w in enumerate(words, 1):
        if w == "skip":
            continue
        if w == "stop":
            break
        out.append(str(i) + w)
    for k, ch in enumerate("ab"):
        out.append(ch * (k + 1))
    seen = {}
    for w in words:
        seen[w] = seen.get(w, 0) + 1
    return halves, thirds, mid, out, seen, k, ch
print(stats([-7, 7, 0, 13, -1], ["a", "skip", "b", "stop", "a"]))
print(7.5 // 2, -7.5 // 2, -9223372036854775807 // 3)
"#,
        &[
            r#"[[-4, 3, 0, 6, -1], [-2, 2, 0, 4, 0], 2, ["1a", "3b", "a", "bb"], {"a": 2, "b": 1, "skip": 1, "stop": 1}, 1, "b"]"#,
            r#"3 -4 -3074457345618258603"#,
        ],
    ),
];

#[test]
fn classes_closures_and_function_values_run_as_in_python() {
    for (src, want) in NATIVE_PROGRAMS {
        assert_eq!(out(src), *want, "{src}");
    }
}

#[test]
fn a_changed_loop_element_is_put_back_and_str_is_used() {
    let src = r#"class Item:
    def __init__(self, name, n):
        self.name = name
        self.n = n
        self.tags = []
    def bump(self, by=1):
        self.n += by
    def __str__(self):
        return f"{self.name}:{self.n}"
items = [Item("a", 1), Item("b", 5), Item("c", 9)]
for it in items:
    if it.n > 8:
        break
    it.bump()
    if it.n > 5:
        it.tags.append("big")
        continue
    it.bump(by=10)
print(items[0], items[1], str(items[2]), items[1].tags)
shelf = {"x": [Item("p", 0)]}
for it in shelf["x"]:
    it.n = 7
print(f"{shelf['x'][0]}")
"#;
    assert_eq!(out(src), ["a:12 b:6 c:9 [\"big\"]", "p:7"]);
}

#[test]
fn the_empty_value_is_false_and_a_record_is_true() {
    let src = "model P(x)\nfn f(v):\n    if v: return \"yes\"\n    return \"no\"\n\
print(f(()), f(P(1)), not (), not P(0), any([(), 0]), all([P(1), 1]))\n\
while (): print(\"never\")\n";
    assert_eq!(out(src), ["no yes true false false true"]);
    assert!(err("if secret(1): 1\n").contains("secret"));
}

#[test]
fn what_python_has_and_this_does_not_says_so() {
    // `nonlocal` is there since docs/DESIGN_V33.md.
    assert_eq!(
        out("def f():\n    n = 0\n    def g():\n        nonlocal n\n        n += 1\n    g()\n    return n\nprint(f())\n"),
        ["1"]
    );
    let decorator = err("class A:\n    @staticmethod\n    def f():\n        return 1\n");
    assert!(
        decorator.contains("A decorator inside a class"),
        "{decorator}"
    );
    let called = err("def f(a):\n    return a\nops = [f]\nprint(ops[0](1, 2, 3))\n");
    assert!(
        called.contains("A value is called with 3 argument(s)"),
        "{called}"
    );
    let base = err("class A(B):\n    pass\n");
    assert!(base.contains("is not a class declared above it"), "{base}");
}

/// Nothing here changes a program that ran: a name that is both a function and a variable
/// stays the variable, a block's name still ends with its block in an `fn` function, and
/// an `fn` function's call line still shows its value. (A `def` function's own name that
/// the script also has changed with docs/DESIGN_V62.md.)
#[test]
fn programs_that_ran_before_run_the_same() {
    assert_eq!(
        out("fn double(x) = x * 2\ndouble = 5\nprint(double)\n"),
        ["5"]
    );
    let scoped = err("fn f(c):\n    if c:\n        t = 1\n    return t\nprint(f(true))\n");
    assert!(scoped.contains("nknown symbol"), "{scoped}");
    // A `def` function that sets `t` has its own `t`, as in Python, though the script has
    // one too (docs/DESIGN_V62.md; before, this read the script's 10).
    assert_eq!(
        out("t = 10\ndef f(c):\n    if c:\n        t = 1\n    return t\nprint(f(True))\n"),
        ["1"]
    );
    assert_eq!(out("fn two() = 2\ntwo()\n"), ["2"]);
}
