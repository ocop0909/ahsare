//! Tests for the v5 changes (docs/DESIGN_V5.md): a function changes the list, map or record
//! it is given, and a name set on both ways of an `if`/`else` is visible after it.
//!
//! [`NATIVE_PROGRAMS`] and [`TWO_WAYS`] are also compiled by the native differential tests in
//! `aot_dyn_tests.rs`, so every engine must print the same lines for them.

use super::*;

fn run(src: &str) -> Result<Vec<String>, String> {
    match AhsareInterpreter::from_source_keeping_output(src) {
        Ok(interp) => Ok(interp.logs().to_vec()),
        Err((e, _)) => Err(e.to_string()),
    }
}

/// Programs with the lines they print.
pub(crate) const NATIVE_PROGRAMS: &[(&str, &[&str])] = &[
    // A function changes what it is given: a variable, an element, through recursion,
    // before an error; a second name of the same value is still a value of its own.
    (
        r#"fn fill(xs, n):
    for i in 0..n:
        xs.push(i)

fn set_cell(grid, r, c, v):
    grid[r][c] = v

fn count(m, k):
    m[k] = (m[k] else 0) + 1

fn deep(xs, n):
    if n == 0:
        return 0
    xs.push(n)
    return deep(xs, n - 1)

fn both(a, b):
    a.push(1)
    b.push(2)

fn fails(xs):
    xs.push(7)
    raise "stop"

fn maybe(x):
    if type(x) == "List":
        x.push(1)
    return x

a = [1]
fill(a, 3)
print(a)
g = [[0, 0], [0, 0]]
set_cell(g, 1, 0, 5)
fill(g[0], 2)
print(g)
m = {}
count(m, "x")
count(m, "x")
print(m)
d = []
r = deep(d, 3)
print(d, r)
e = [0]
f = [0]
both(e, f)
both(e, e + [])
print(e, f)
try:
    fails(f)
except err:
    print(err, f)
h = a
fill(h, 1)
print(a, h)
s = "abc"
print(maybe(s[0]), maybe([0]), s)
"#,
        &[
            "[1, 0, 1, 2]",
            "[[0, 0, 0, 1], [5, 0]]",
            "{\"x\": 2}",
            "[3, 2, 1] 0",
            "[0, 1, 1] [0, 2]",
            "stop [0, 2, 7]",
            "[1, 0, 1, 2] [1, 0, 1, 2, 0]",
            "a [0, 1] abc",
        ],
    ),
    // A parameter given a new value goes its own way from there; the caller keeps what it
    // had at that moment. `else` and nested calls pass the change on.
    (
        r#"fn grow(xs):
    xs.push(1)
    xs += [2]
    xs.push(3)
    return xs

fn reset(xs):
    xs.push(99)
    xs = []
    xs.push(1)
    return xs

fn renew(xs):
    let xs = [8]
    xs.push(9)
    return xs

fn safe_push(xs, v):
    xs.push(v)
    return len(xs)

fn walk(grid, r, c, seen):
    if r < 0 or r >= len(grid) or c < 0 or c >= len(grid[0]):
        return 0
    if grid[r][c] == 1 or seen[r][c]:
        return 0
    seen[r][c] = true
    return 1 + walk(grid, r + 1, c, seen) + walk(grid, r, c + 1, seen)

a = [0]
b = grow(a)
print(a, b)
c = [5]
d = reset(c)
print(c, d)
print(renew(c), c)
n = safe_push(c, 6) else -1
print(c, n)
g = [[0, 0, 1], [0, 1, 0], [0, 0, 0]]
seen = [[false, false, false], [false, false, false], [false, false, false]]
print(walk(g, 0, 0, seen))
print(seen[2], seen[0])
"#,
        &[
            "[0, 1] [0, 1, 2, 3]",
            "[5, 99] [1]",
            "[8, 9] [5, 99]",
            "[5, 99, 6] 3",
            "6",
            "[true, true, true] [true, true, false]",
        ],
    ),
    // Records and maps inside other values; a script-level list the function also names.
    (
        r#"model Bag(items, count):
    fn put(v):
        items.push(v)
        count += 1

fn stock(bag, v):
    bag.items.push(v)
    bag.count += 1

fn rename(m, to):
    m["name"] = to

log = []

fn note(xs, v):
    xs.push(v)
    return len(log)

fn check():
    local = [1]
    seen = note(local, 2)
    print(local, seen)
    seen = note(log, 9)
    print(log, seen)

b = Bag([], 0)
b.put(1)
stock(b, 2)
print(b.items, b.count)
bags = [Bag([], 0), Bag([], 0)]
stock(bags[1], 7)
bags[0].put(3)
print(bags[0].items, bags[1].items, bags[1].count)
rec = {"inner": {"name": "a"}}
rename(rec["inner"], "z")
print(rec)
check()
"#,
        &[
            "[1, 2] 2",
            "[3] [7] 1",
            "{\"inner\": {\"name\": \"z\"}}",
            "[1, 2] 0",
            "[9] 0",
        ],
    ),
    // A name set on both ways of `if`/`else` or `try`/`except` lives on after it.
    (
        r#"fn sign(n):
    if n < 0:
        s = "neg"
    else if n == 0:
        s = "zero"
    else:
        s = "pos"
    return s

fn early(n):
    if n < 0:
        return "bad"
    else:
        r = n * 2
    return r

x = 5
if x > 3:
    label = "big"
else:
    label = "small"
print(label, sign(-2), sign(0), sign(9), early(4), early(-1))
try:
    v = int("12")
except e:
    v = -1
try:
    w = int("twelve")
except e:
    w = -1
print(v, w)
for i in 0..3:
    if i == 1:
        t = "one"
    else:
        t = "other"
    print(t)
"#,
        &["big neg zero pos 8 bad", "12 -1", "other", "one", "other"],
    ),
    // Formats in a text (`{value:format}`, `fmt`) and `xs by key`.
    (
        r#"price = 3.14159
n = 42
name = "ada"
print("[{price:.2f}] [{price:8.2f}] [{price:<8.1f}] [{n:05}] [{n:>6}] [{n:<6}] [{n:^7}] [{name:>6}] [{name:8}] [{name:*^9}]")
print("[{-7:05}] [{2.5:.0f}] [{3:.2f}] [{1/3:.15f}] [{n:d}] [{0.1 + 0.2:.3f}] [{-0.004:.2f}] [{1e21:.1f}]")
print("[{n * 2 + 1:>5}] [{[1, 2]:>8}] [{"çay":·<6}] [{true:>6}] [{n:}]")
print(fmt(2.0 / 3, ".4f") + "|" + fmt("x", ">" + str(3)))
model P(name, score)
ps = [P("cem", 7), P("ada", 9), P("bob", 7), P("dan", 3)]
for p in ps by -p_key(it):
    print("{p.name:<5}{p.score:>3}")
fn p_key(p):
    return p.score
print([p.name for p in ps by [it.score, it.name]])
print([3, 1, 2] by -it, ["bb", "a", "ccc"] by it.len, reversed(["b", "c", "a"] by it))
m = {"x": 3, "y": 1, "z": 2}
print(m.keys by m[it], ps where it.score > 3 by it.name)
"#,
        &[
            r#"[3.14] [    3.14] [3.1     ] [00042] [    42] [42    ] [  42   ] [   ada] [ada     ] [***ada***]"#,
            r#"[-0007] [3] [3.00] [0.000000000000000] [42] [0.300] [-0.00] [1000000000000000000000.0]"#,
            r#"[   85] [  [1, 2]] [çay···] [  true] [42]"#,
            r#"0.6667|  x"#,
            r#"ada    9"#,
            r#"cem    7"#,
            r#"bob    7"#,
            r#"dan    3"#,
            r#"["dan", "bob", "cem", "ada"]"#,
            r#"[3, 2, 1] ["a", "bb", "ccc"] ["c", "b", "a"]"#,
            r#"["y", "z", "x"] [P { name: "ada", score: 9 }, P { name: "bob", score: 7 }, P { name: "cem", score: 7 }]"#,
        ],
    ),
    // A format that takes its width or places from a value.
    (
        r###"rw = 3
nw = 6
names = ["ali", "zeynep", "can"]
for i in 0..3:
    r = i + 1
    nm = names[i]
    print("{r:>{rw}}. {nm:<{nw}}|{r * 1.5:>{nw}.{i}f}|")
w = "x"
try:
    print("{rw:>{w}}")
except e:
    print(e)
"###,
        &[
            "  1. ali   |     2|",
            "  2. zeynep|   3.0|",
            "  3. can   |  4.50|",
            "Unknown format `>x`; write `.2f` (decimal places), `>8` `<8` `^8` (width, with the side the value goes to), `05` (zeros in front), or a mix such as `>10.2f`",
        ],
    ),
];

/// The function gets what the place holds when the call starts, after every argument was
/// evaluated; the place itself is found from the index values as they were read.
#[test]
fn a_later_argument_may_change_the_lent_variable_first() {
    assert_eq!(run(LATER_ARGUMENT).unwrap(), LATER_ARGUMENT_LINES);
}

pub(crate) const LATER_ARGUMENT: &str = r#"items = [1]
k = 0
fn bump():
    k += 1
    items += [5]
    return 0
fn tag(xs, n):
    xs.push(n)
tag(items, bump())
print(items)
rows = [[0], [1], [2]]
tag(rows[k], bump())
print(rows, k)
"#;
pub(crate) const LATER_ARGUMENT_LINES: &[&str] = &["[1, 5, 0]", "[[0], [1, 0], [2]] 2"];

/// One variable changed in two ways in one call: an error in every engine, never a silent
/// loss of one of the changes. (program, the variable, the function)
pub(crate) const TWO_WAYS: &[(&str, &str, &str)] = &[
    (
        "fn both(a, b):\n    a.push(1)\n    b.push(2)\ne = [0]\nboth(e, e)\n",
        "e",
        "both",
    ),
    (
        "total = []\nfn touch(xs):\n    xs.push(1)\n    total.push(5)\ntouch(total)\n",
        "total",
        "touch",
    ),
    (
        "fn two(grid, row):\n    grid[0].push(1)\n    row.push(2)\ng = [[0]]\ntwo(g, g[0])\n",
        "g",
        "two",
    ),
];

pub(crate) fn two_ways_message(root: &str, callee: &str) -> String {
    format!(
        "`{root}` was changed in two ways during the call of `{callee}` (through a parameter and by its own name, or through two parameters); change it in one way only"
    )
}

#[test]
fn native_programs_run_on_the_interpreter() {
    for (src, expected) in NATIVE_PROGRAMS {
        assert_eq!(run(src).unwrap(), *expected, "{src}");
    }
}

#[test]
fn one_variable_changed_in_two_ways_is_an_error() {
    for (src, root, callee) in TWO_WAYS {
        let e = run(src).unwrap_err();
        assert!(e.contains(&two_ways_message(root, callee)), "{e}\n{src}");
    }
    // Reading the script-level list while a copy of it is changed is fine.
    let src = "log = [1]\nfn add(xs):\n    xs.push(len(log))\nadd(log)\nadd(log)\nprint(log)\n";
    assert_eq!(run(src).unwrap(), ["[1, 1, 2]"]);
}

#[test]
fn a_function_that_only_reads_gets_its_argument_as_before() {
    // No parameter is changed: the caller's list is untouched and nothing is moved.
    let src = "fn total(xs):\n    t = 0\n    for x in xs:\n        t += x\n    xs = []\n    return t\na = [1, 2]\nprint(total(a), a)\n";
    assert_eq!(run(src).unwrap(), ["3 [1, 2]"]);
}

#[test]
fn a_name_set_on_one_way_only_stays_inside_its_block() {
    let e = run("x = 5\nif x > 3:\n    only = 1\nprint(only)\n").unwrap_err();
    assert!(e.contains("Unknown symbol: only"), "{e}");
    // An explicit `let` keeps the name inside the branch.
    let e = run("x = 5\nif x > 3:\n    let a = 1\nelse:\n    let a = 2\nprint(a)\n").unwrap_err();
    assert!(e.contains("Unknown symbol: a"), "{e}");
    // A loop body may not run at all, so it adds no name.
    let e = run("for i in 0..2:\n    last = i\nprint(last)\n").unwrap_err();
    assert!(e.contains("Unknown symbol: last"), "{e}");
}

/// Formats and sort keys that cannot work, with the message every engine gives.
pub(crate) const FORMAT_ERRORS: &[(&str, &str)] = &[
    (
        r#"print(fmt("ada", "05"))"#,
        "Format `05` is for a number, found String",
    ),
    (
        r#"print(fmt(1.5, "d"))"#,
        "Format `d` is for an Int, found Float; use `.0f`",
    ),
    (
        r#"w = "x8"
print(fmt(3, w))"#,
        "Unknown format `x8`; write `.2f` (decimal places), `>8` `<8` `^8` (width, with the side the value goes to), `05` (zeros in front), or a mix such as `>10.2f`",
    ),
    (r#"print(fmt(3, "20000"))"#, "A format width is at most 10000"),
    (
        r#"print(fmt(3.5, ".16f"))"#,
        "A format has from 0 to 15 decimal places",
    ),
    (
        r#"print([{"a": 1}, {"a": 2}] by it)"#,
        "`by` cannot order Map and Map values",
    ),
    (
        r#"print([1, "a"] by it)"#,
        "`by` cannot order Int and String values",
    ),
];

#[test]
fn a_format_or_sort_key_that_cannot_work_is_an_error() {
    for (src, message) in FORMAT_ERRORS {
        let err = run(src).unwrap_err();
        assert!(err.contains(message), "{src}\n{err}");
    }
}

/// A format written inside a text is checked before the program runs.
#[test]
fn a_format_in_a_text_is_checked_when_the_program_is_read() {
    for (src, part) in [
        (r#"print("{3.5:.2}")"#, "Unknown format `.2`"),
        (r#"print("{3:8x}")"#, "Unknown format `8x`"),
        (
            r#"print("{:>4}")"#,
            "A format needs a value in front of the `:`",
        ),
    ] {
        let err = run(&format!("x = 1\nprint(x)\nif x > 5:\n    {src}\n")).unwrap_err();
        assert!(err.contains(part), "{src}\n{err}");
    }
    // A `:` inside brackets or quotes is not a format.
    assert_eq!(
        run(r#"m = {"a:b": 1}
print("{m["a:b"]} {{"k": 2}["k"]} {[1, 2, 3][1..3]}")"#)
        .unwrap(),
        ["1 2 [2, 3]"]
    );
}

/// A program's own `fmt` does not change formats inside a text.
#[test]
fn a_function_named_fmt_leaves_text_formats_alone() {
    assert_eq!(
        run("fn fmt(a, b):\n    return \"mine\"\nprint(\"{2.5:.2f}\", fmt(1, 2))\n").unwrap(),
        ["2.50 mine"]
    );
}
