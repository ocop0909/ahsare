//! Lists and maps are shared inside the interpreter and copied only when one holder changes
//! them. These tests pin down that a program cannot tell: every name still behaves as if it had
//! its own copy, the secret rules still hold, and the shortcuts for `+=`, `x = x + y` and
//! indexing give the same results and the same errors as the plain path.
//!
//! The expected lines were taken from the interpreter as it was before the change. One line
//! changed since: a function that changes a list it is given changes the caller's list (v5).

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

/// Assignment, rows taken out of a grid and nested maps; a function's own changes reach
/// the caller's variable and no other name.
#[test]
fn a_copy_never_sees_changes_made_through_another_name() {
    let src = r#"var a = [1, 2, 3]
var b = a
b.push(4)
b[0] = 9
print(a, b)
var m = {"k": [1, 2]}
var n = m
n["k"].push(3)
n["new"] = 1
print(m, n)
fn grow(xs):
    xs.push(99)
    xs[0] = -1
    return xs
var c = grow(a)
print(a, c)
var grid = [[0, 0], [0, 0]]
var row = grid[0]
row[0] = 5
grid[1][1] = 7
print(grid, row)
var copy = grid
copy[0][0] = 1
print(grid, copy)
"#;
    assert_eq!(
        out(src),
        &[
            "[1, 2, 3] [9, 2, 3, 4]",
            "{\"k\": [1, 2]} {\"k\": [1, 2, 3], \"new\": 1}",
            "[-1, 2, 3, 99] [-1, 2, 3, 99]",
            "[[0, 0], [0, 7]] [5, 0]",
            "[[0, 0], [0, 7]] [[1, 0], [0, 7]]",
        ]
    );
}

/// A `for` walks the collection as it was when the loop started.
#[test]
fn changing_a_collection_inside_its_own_loop_does_not_change_the_loop() {
    let src = r#"var xs = [1, 2, 3]
var seen = []
for x in xs:
    if x == 1:
        xs.push(10)
        xs[1] = 20
    seen.push(x)
print(seen, xs)
var m = {"a": 1, "b": 2}
var keys = []
for k in m:
    m["z" + k] = 0
    keys.push(k)
print(keys, len(m))
"#;
    assert_eq!(out(src), &["[1, 2, 3] [1, 20, 3, 10]", "[\"a\", \"b\"] 4",]);
}

/// `+=` and `x = x + y` grow the value in place only when nobody else can see it.
#[test]
fn appending_in_place_keeps_other_holders_unchanged() {
    let src = r#"var a = [1]
var b = a
a += [2]
print(a, b)
var c = a
a = a + [3]
print(a, c)
a = a + a
print(a)
var s = "ab"
var t = s
s += "c"
s = s + s
print(s, t)
var m = {"l": [1], "s": "x"}
var keep = m
m["l"] += [2]
m["s"] += "y"
print(m, keep)
var g = [[1], [2]]
var g2 = g
g[0] += [5]
print(g, g2)
var n = 1
n = n + n
var f = 1.5
f = f + 1
print(n, f)
fn tail(xs):
    xs = xs + [0]
    xs += [0]
    return xs
print(tail(a), a)
"#;
    assert_eq!(
        out(src),
        &[
            "[1, 2] [1]",
            "[1, 2, 3] [1, 2]",
            "[1, 2, 3, 1, 2, 3]",
            "abcabc ab",
            "{\"l\": [1, 2], \"s\": \"xy\"} {\"l\": [1], \"s\": \"x\"}",
            "[[1, 5], [2]] [[1], [2]]",
            "2 2.5",
            "[1, 2, 3, 1, 2, 3, 0, 0] [1, 2, 3, 1, 2, 3]",
        ]
    );
}

/// ASCII text takes a shortcut; text with other letters must give the same answers.
#[test]
fn indexing_text_lists_and_maps_gives_the_same_values_and_errors() {
    let src = r#"var s = "hello"
print(s[0], s[4], s[-1], len(s), s.len)
var t = "çığ ağaç"
print(t[0], t[1], t[2], t[-1], len(t), t.len)
var u = "aç"
u += "ı"
print(u[2], len(u))
try:
    print(s[5])
except e:
    print("E " + e)
try:
    print(t[8])
except e:
    print("E " + e)
try:
    print(s[-6])
except e:
    print("E " + e)
var xs = [1, 2, 3]
print(xs[-1], xs[0])
try:
    print(xs[3])
except e:
    print("E " + e)
var m = {"a": 1}
try:
    print(m["b"])
except e:
    print("E " + e)
print(m["b"] else 0)
"#;
    assert_eq!(
        out(src),
        &[
            "h o o 5 5",
            "ç ı ğ ç 8 8",
            "ı 3",
            "E String index 5 out of bounds (len=5)",
            "E String index 8 out of bounds (len=8)",
            "E String index -6 out of bounds (len=5)",
            "3 1",
            "E List index 3 out of bounds (len=3)",
            "E Key `b` not found in map",
            "0",
        ]
    );
}

/// Reads and writes of big collections must not copy the collection each time. With a copy per
/// read this program needs minutes; the test fails long before that.
#[test]
fn big_collections_are_not_copied_on_every_read() {
    let src = r#"var m = {}
for i in 0..20000:
    m["k{i}"] = i
var total = 0
for i in 0..20000:
    total += m["k{i}"]
print(total, len(m))
var grid = []
for r in 0..200:
    var row = []
    for c in 0..200:
        row.push(0)
    grid.push(row)
for r in 0..200:
    for c in 0..200:
        grid[r][c] = r * c
var sum = 0
for r in 0..200:
    for c in 0..200:
        sum += grid[r][c]
print(sum)
var xs = []
for i in 0..50000:
    xs += [i]
var acc = 0
for i in 0..50000:
    acc += xs[i]
print(acc, len(xs))
"#;
    let started = std::time::Instant::now();
    assert_eq!(
        out(src),
        ["199990000 20000", "396010000", "1249975000 50000"]
    );
    let took = started.elapsed();
    assert!(
        took < std::time::Duration::from_secs(30),
        "big collection loops took {took:?}; a read or an append is copying the whole collection"
    );
}

/// Built-ins skip the secret scan until a program has made a secret. From then on every
/// built-in call is checked again, also for values that were built earlier.
#[test]
fn secrets_are_still_refused_by_builtins() {
    let nested = r#"fn count(v):
    return len(v)
var plain = [1, 2, 3]
print(count(plain), len(plain))
var xs = [1, secret(2)]
count(xs)
"#;
    assert!(
        err(nested).contains("Cannot pass a secret value to `len`"),
        "{}",
        err(nested)
    );
    let appended = r#"fn count(v):
    return len(v)
var xs = ["a"]
var ys = xs
ys += [secret("b")]
print(count(xs))
count(ys)
"#;
    assert!(
        err(appended).contains("Cannot pass a secret value to `len`"),
        "{}",
        err(appended)
    );
}

/// A secret handed in by the host program is caught the same way.
#[test]
fn secrets_passed_in_by_the_host_are_still_refused() {
    let src = "fn count(v):\n    return len(v)\n";
    let mut interp = AhsareInterpreter::from_source(src).unwrap();
    assert_eq!(
        interp
            .eval_fn("count", &[Value::list(vec![Value::Int(1), Value::Int(2)])])
            .unwrap(),
        Value::Int(2)
    );
    let hidden = Value::list(vec![Value::Secret(Box::new(Value::Int(1)))]);
    let e = interp.eval_fn("count", &[hidden]).unwrap_err().to_string();
    assert!(e.contains("Cannot pass a secret value to `len`"), "{e}");
}

/// Host code that keeps a `Value` and the interpreter never share changes either.
#[test]
fn values_returned_to_the_host_are_independent() {
    let src = "var xs = [1, 2]\nfn get():\n    return xs\nfn grow():\n    xs.push(3)\n    return len(xs)\n";
    let mut interp = AhsareInterpreter::from_source(src).unwrap();
    let before = interp.eval_fn("get", &[]).unwrap();
    assert_eq!(interp.eval_fn("grow", &[]).unwrap(), Value::Int(3));
    assert_eq!(before, Value::list(vec![Value::Int(1), Value::Int(2)]));
    assert_eq!(
        interp.eval_fn("get", &[]).unwrap(),
        Value::list(vec![Value::Int(1), Value::Int(2), Value::Int(3)])
    );
}
