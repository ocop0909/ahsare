//! Tests for docs/DESIGN_V29.md: method calls on a `class` object lend the object itself, a
//! function value is called without going through its dispatcher, `.py` remainders are one
//! instruction, `str(..)` and `type(..)` are answered in the loop, and two texts compare in
//! place. Every program prints what it printed before; the outputs here are Python's.

use super::*;

fn out(src: &str) -> Vec<String> {
    match AhsareInterpreter::from_source_keeping_output(src) {
        Ok(interp) => interp.logs().to_vec(),
        Err((e, logs)) => panic!("program failed: {e}\nafter output {logs:?}\n{src}"),
    }
}

fn fails(src: &str) -> String {
    match AhsareInterpreter::from_source_keeping_output(src) {
        Ok(interp) => panic!("program ran: {:?}\n{src}", interp.logs()),
        Err((e, _)) => e.to_string(),
    }
}

fn python(src: &str) -> String {
    format!("{src}{}\n", crate::lexer::PYTHON_RULES_LINE)
}

const COUNTER: &str = r#"class Counter:
    def __init__(self, start):
        self.n = start
        self.log = []
    def add(self, k):
        self.n += k
        self.log.append(k)
        return self.n
    def boom(self, k):
        self.n += k
        if k > 2:
            raise ValueError("too big")
        return self.n

c = Counter(10)
for i in range(5):
    c.add(i)
print(c.n, c.log)
try:
    c.boom(1)
    c.boom(5)
except ValueError as e:
    print("caught", e, c.n)
cs = [Counter(1), Counter(2)]
for x in cs:
    x.add(3)
print([x.n for x in cs])
def helper(obj):
    return obj.add(7)
print(helper(c), c.n)
def total(n):
    acc = Counter(0)
    for i in range(n):
        acc.add(i % 7)
    return acc.n
print(total(3000))
"#;

#[test]
fn methods_change_their_object_in_a_loop() {
    assert_eq!(
        out(&python(COUNTER)),
        [
            "20 [0, 1, 2, 3, 4]",
            "caught too big 26",
            "[4, 5]",
            "33 33",
            "8994"
        ]
    );
}

#[test]
fn a_method_on_a_missing_name_still_fails() {
    let src = "class A:\n    def __init__(self):\n        self.n = 0\n    def inc(self):\n        self.n += 1\ny = A()\nz.inc()\n";
    let e = fails(&python(src));
    assert!(e.contains("Unknown symbol: z"), "{e}");
}

#[test]
fn a_method_used_inside_a_function_changes_the_script_object() {
    let src = r#"class A:
    def __init__(self):
        self.n = 0
    def inc(self, k):
        self.n += k
        return self.n
a = A()
def f():
    a.inc(2)
    return a.n
print(f(), a.n)
b = [A()]
b[0].inc(3)
print(b[0].n)
"#;
    assert_eq!(out(&python(src)), ["2 2", "3"]);
}

const VALUES: &str = r#"def mul(a, b):
    return a * b
k = 10
ops = {"add": lambda a, b: a + b, "mul": mul, "far": lambda a, b: a + b + k}
names = ["add", "mul", "far"]
s = 1
for i in range(9):
    s = ops[names[i % 3]](s, i % 4)
print(s)
f = ops["add"]
print(f(2, 3), f("a", "b"))
fs = [lambda x: x + 1, lambda x: x * 2]
print([h(5) for h in fs])
def apply(fun, v):
    return fun(v)
print(apply(lambda q: q - 1, 9))
print(apply(str, 12), apply(len, "abc"))
def run(n):
    t = {"add": lambda a, b: a + b, "sub": lambda a, b: a - b}
    order = ["add", "sub", "add"]
    s = 0
    for i in range(n):
        s = t[order[i % 3]](s, i % 5)
    return s
print(run(3000))
"#;

#[test]
fn function_values_are_called_as_before() {
    assert_eq!(
        out(&python(VALUES)),
        ["49", "5 ab", "[6, 10]", "8", "12 3", "2000"]
    );
}

#[test]
fn a_function_value_goes_as_deep_as_a_plain_call() {
    // Each call through a value used to count twice towards the call limit.
    let src = "def down(n):\n    if n == 0:\n        return 0\n    return 1 + table[\"d\"](n - 1)\ntable = {\"d\": down}\nprint(table[\"d\"](50))\n";
    assert_eq!(out(&python(src)), ["50"]);
}

#[test]
fn a_failing_function_value_still_names_the_operation() {
    let src = "ops = {\"add\": lambda a, b: a + b}\nprint(ops[\"add\"](1, \"a\"))\n";
    assert!(fails(&python(src)).contains("Cannot apply `+` to Int and String"));
}

const REMAINDERS: &str = r#"xs = [-7, 7, 0, -1, 9223372036854775807, -9223372036854775807 - 1]
print([x % 3 for x in xs], [x % 1 for x in xs], [x % 1073741824 for x in xs])
print(7.5 % 2, -7.5 % 2)
for i in range(-3, 4):
    print(i % 3, i % -3)
def run(n):
    s = 0
    t = 0.0
    vs = [3, -4, 5.5, -2.25, 7]
    for i in range(n):
        s = s + (i - 500) % 7 + (s % 1000) % 13
        if i > n - 5:
            t = t + vs[i % 5] % 3
    print(t)
    return s
print(run(3000))
def mixed(n):
    got = []
    for i in range(n):
        v = i if i < n - 3 else 2.5 * i
        got.append(v % 4)
    return got[-6:]
print(mixed(3000))
"#;

#[test]
fn python_remainders_take_the_sign_of_the_divisor() {
    assert_eq!(
        out(&python(REMAINDERS)),
        [
            "[2, 1, 0, 2, 1, 1] [0, 0, 0, 0, 0, 0] [1073741817, 7, 0, 1073741823, 1073741823, 0]",
            "1.5 0.5",
            "0 0",
            "1 -2",
            "2 -1",
            "0 0",
            "1 -2",
            "2 -1",
            "0 0",
            "6.25",
            "27098",
            "[2, 3, 0, 0.5, 3.0, 1.5]"
        ]
    );
}

#[test]
fn a_remainder_of_text_fails_as_before() {
    let src = "def bad(n):\n    for i in range(n):\n        v = i if i < n - 1 else \"z\"\n        w = v % 3\n    return w\nprint(bad(3000))\n";
    // A text on the left formats (docs/DESIGN_V85.md): "z" takes no value, as in Python.
    assert!(fails(&python(src)).contains("not all arguments converted during string formatting"));
}

#[test]
fn str_and_type_are_answered_in_the_loop() {
    let src = r#"d = {}
for i in range(20):
    k = str(i % 7)
    d[k] = d.get(k, 0) + 1
print(d)
print(str(True), str(False), str(None), str(1.5), str(-3), str("x"), str([1, "a"]), str({"a": 1}))
"#;
    assert_eq!(
        out(&python(src)),
        [
            "{'0': 3, '1': 3, '2': 3, '3': 3, '4': 3, '5': 3, '6': 2}",
            "True False None 1.5 -3 x [1, 'a'] {'a': 1}"
        ]
    );
    let src = "print(type(1), type(\"s\"), type([1]), type({\"a\": 1}), type(1.5), type(true))\nmodel Pt:\n    x: Int\np = Pt(x: 1)\nfor i in 0..3:\n    print(type(p))\n";
    assert_eq!(
        out(src),
        ["Int String List Map Float Bool", "Pt", "Pt", "Pt"]
    );
}

#[test]
fn two_texts_compare_by_their_characters() {
    let src = r#"xs = ["b", "a", "ab", "", "B", "é"]
got = []
for x in xs:
    for y in xs:
        if x < y:
            got.push("{x}<{y}")
        if x == y and x <= y and x >= y and not (x != y):
            got.push("=")
print(" ".join(got))
"#;
    assert_eq!(
        out(src),
        ["= b<é a<b = a<ab a<é ab<b = ab<é <b <a <ab = <B <é B<b B<a B<ab = B<é ="]
    );
}
