//! Differential tests for what the dynamic backend does with representations: plain C scalars
//! for names that only hold an Int, a Float or a Bool, reads without a reference of their own
//! in statements that change no variable, the lookup before the handler of `a else b`, field
//! caches, and the hash table of a map. Every program is compiled by the dynamic backend, also
//! where the typed backend would take it, and compared with `ahsare run`: the lines, and for a
//! program that stops with an error the first line of the error. On Linux the binaries run
//! under AddressSanitizer and UndefinedBehaviorSanitizer.

use crate::aot_dyn_tests::{assert_same_run, native_toolchain_ready};

const PROGRAMS: &[&str] = &[
    // Names that hold one kind of number, and names that do not.
    r#"a = 1
a = 2.5
b = 3
b = "x"
c = true
c = 0
print(a, b, c)
fn f(n):
    if n > 2:
        return n
    return "small"
print(f(1), f(5))
fn g(x):
    return x * 2
print(g(2), g(1.5), g("ab"))
fn h(k):
    k = k + 1
    return k
print(h(1), h(2))
t = 5 if a > 2 else 6
u = 5 if a > 2 else 6.5
v = 5 if a > 9 else "z"
print(t, u, v, 7 / 2, 7.0 / 2, 7 % 3, -7 / 2, -7 % 3, 2 ** 10, 1 < 2 < 3)
print(7.5 % 2, 7 % 2.5, 1 == 1.0, 2 < 2.5, 3.0 >= 3, not 0, not 2.5, 1 and 0.0, 0 or 0.5)
print(int(2.9), int(true), float(3), abs(-4), abs(-4.5), min(3, -3), max(3, -3), 5.even, 5.odd)
print(len("şey"), [1, 2].len, -(-5), -(2.5), 9 / 2 * 2 + 9 % 2)
"#,
    // Recursion with Int parameters, and functions whose result is sometimes Unit.
    r#"fn fib(n):
    if n < 2:
        return n
    return fib(n - 1) + fib(n - 2)
fn even(n):
    if n == 0:
        return true
    return odd(n - 1)
fn odd(n):
    if n == 0:
        return false
    return even(n - 1)
fn maybe(n):
    if n > 0:
        return n
fn scale(x, k):
    return x * k
print(fib(15), even(10), odd(7), maybe(3), maybe(0), scale(2, 3), scale(1.5, 2), scale(2, 0.5))
fn area(w, h) = w * h
total = 0.0
for i in 0..5:
    total += area(i, 2.5)
print(total, area(3, 4))
"#,
    // A function called later in a statement changes what an earlier read saw.
    r#"total = 0
log = []
fn bump(x):
    total += x
    return total
fn note(x):
    log.push(x)
    return x
fn pure(x):
    return x + 1
xs = [1, 2, 3]
r = total + bump(5) + total
print(r, total)
s = xs.len + note(xs.len) + pure(xs.len)
print(s, log)
ys = xs
ys2 = [xs, note(7), xs]
xs.push(4)
print(ys, ys2, xs)
fn grow(list):
    list.push(0)
    return list.len
q = [xs.len, grow(xs), xs.len, pure(xs.len)]
print(q, xs)
w = xs[0] + grow(xs) + xs[xs.len - 1]
print(w)
k = 10
fn setk():
    k += 89
    return 1
print(k + setk() + k)
f = 1.5
fn setf():
    f *= 2
    return f
print(f + setf() + f, [xs, xs.pop(), xs], xs)
"#,
    // A collection stored into itself is stored as it was.
    r#"xs = [1, 2, 3]
xs[0] = xs
print(xs)
ys = [[1], [2]]
ys[0] = ys[1]
ys[1][0] = 9
print(ys)
model P(a, b)
p = P(1, [2])
p.b = p
print(p)
m = {"a": 1}
m["b"] = m
print(m)
fn pick(v):
    return v[0]
zs = [[1, 2], [3]]
zs[1] = pick(zs)
zs[0][0] = 7
print(zs)
grid = [[0 for j in 0..3] for i in 0..3]
row = grid[1]
grid[1][1] = 5
row[0] = 8
print(grid, row)
"#,
    // Variables changed inside a `try` body keep the change when the error is caught.
    r#"n = 0
f = 1.5
s = "a"
xs = [1]
try:
    n = 5
    f = 2.5
    s = "b"
    xs = [2, 3]
    raise "x"
except e:
    print(n, f, s, xs, e)
fn g(a):
    k = 0
    t = "q"
    ok = false
    try:
        k = a + 1
        t = t + "w"
        ok = true
        if a > 0:
            raise "boom"
    except e:
        print("in g", k, t, ok, e)
    return k
print(g(4))
if true:
    m = 1
    w = "p"
    j = 0
    while j < 3:
        try:
            m = m * 2
            w = w + "x"
            j += 1
            if j == 2:
                raise "two"
        except e:
            print("loop", j, m, w, e)
    print(m, w, j)
fn h(a):
    total = 0
    for i in 0..a:
        try:
            total += i
            if i % 2 == 1:
                raise "odd"
            total += 100
        except e:
            total += 1000
    return total
print(h(5))
fn deep(n):
    if n == 0:
        raise "bottom"
    return deep(n - 1) + 1
c = 0
for i in 0..3:
    try:
        c += 1
        deep(i + 2)
        c += 10
    except e:
        c += 100
print(c)
"#,
    // `a else b`: found, missing, and the cases the plain lookup does not decide.
    r#"m = {"a": 1}
xs = [10, 20]
print(m["a"] else 0, m["zz"] else 0, xs[1] else -1, xs[5] else -1, xs[-1] else -1, xs[-3] else -1)
k = "a"
i = 7
print(m[k] else 0, xs[i] else 5, "abc"[1] else "?", "abc"[9] else "?", m[i] else "badkey", xs[k] else "badidx")
n = 5
print(n[0] else "notlist", (10 / 0) else "div", int("x") else -1)
counts = {}
for w in ["b", "a", "b", "c", "b", "a"]:
    counts[w] = (counts[w] else 0) + 1
print(counts, counts.keys, counts.values)
fn total(m, key):
    return (m[key] else 0) + (m["a"] else 100)
print(total(counts, "b"), total({}, "q"))
"#,
    // Records: the same field name in two models, fields through a helper, a field of a map.
    r#"model P(x, v)
model Q(v, x, name)
fn move(p):
    p.x += p.v
fn get(o):
    return o.x
ps = [P(1, 2), Q(3, 4, "q"), P(5, 6)]
for i in 0..ps.len:
    move(ps[i])
print(ps, get(ps[0]), get(ps[1]), [get(o) for o in ps], ps.x)
d = {"x": 5}
print(get(d), d.x)
p = ps[0]
p.x = 100
print(p, ps[0])
print(get(3) else "no field")
q = Q(1, 2, "n")
q.name = q.name + "!"
q.v = q.x * 1.5
print(q, q.v + q.x)
"#,
    // Maps: many keys added out of order, changed, removed, printed and compared in order.
    r#"m = {}
for i in 0..200:
    m["k{(i * 37) % 101}"] = i
print(m.len, m["k0"], m["k100"], m.keys[0], m.keys[100], m.values[3])
m.remove("k5")
m["k5a"] = -1
print(m.len, m.contains("k5"), m.contains("k5a"), m["k50"] else "none", m["k5"] else "gone")
a = {"z": 1, "b": 2, "m": 3}
b = {"m": 3, "z": 1}
b["b"] = 2
print(a == b, a, b, json_encode(a))
big = {}
for i in 0..40:
    big["w{39 - i}"] = i
copy = big
copy["w0"] = 100
print(big["w0"], copy["w0"], big.len, [k for k in big][0], [k for k in copy][39])
for key, value in a:
    print(key, value)
c = counts(["x", "y", "x", "b", "x", "a", "c", "d", "e", "f", "g", "h", "i", "j"])
print(c)
"#,
    // Text built in a loop, comprehensions over ranges, and their limits of size.
    r#"total = 0
longest = 0
for i in 0..200:
    line = "{i},{i * 2},{i % 7},{i / 4.0},{i > 100}"
    parts = line.split(",")
    total += int(parts[1]) + int(parts[2])
    if line.len > longest:
        longest = line.len
print(total, longest)
print("{-9223372036854775807 - 1} {0} {-7} {123456789012} {"a" * 50}{"b" * 50}{"c" * 50}")
sq = [i * i for i in 0..10 if i % 3 != 0]
fl = [i / 2.0 for i in 3..6]
em = [i for i in 5..5]
ne = [i for i in 9..2]
print(sq, fl, em, ne, [[i + j for j in 0..3] for i in 0..2], [true for i in 0..3])
lo = 2
hi = lo + 4
print([lo * hi for k in lo..hi], [x for x in 0..3 if [x, x][0] > 0])
"#,
    // Two names in a comprehension under a `try`: the names leave the roots before the
    // unpacked item does (this stopped with "unbalanced value roots").
    "fn f(m):\n    try:\n        print([k + 1 for k, v in m if v > 0])\n        raise \"x\"\n    except:\n        print(\"caught\")\n    try:\n        print([q for q, w in 5])\n    except:\n        print(\"caught2\")\n    return [a * b for a, b in [[1, 2], [3, 4]]]\nprint(f({1: 1, 2: 0, 3: 5}))\n",
    // A large map loses keys in constant time: the last entry fills the gap, the table
    // follows, and the keys still come out in order; a shared copy keeps its own.
    "m = {}\nfor i in 0..300:\n    m[i * 7 % 500] = i\n    m[\"k{i}\"] = i\nc = m\nfor i in 0..400:\n    if i % 3 == 0 and i in m:\n        m.remove(i)\n    if \"k{i * 2}\" in m:\n        m.remove(\"k{i * 2}\")\nt = 0\nfor i in 0..500:\n    t += m[i] else 0\nks = [k for k, v in m]\nprint(len(m), len(c), t, ks[0], ks[len(ks) - 1])\nprint(m)\nm[3] = 9\nm.remove(4)\nprint(m[3], 4 in m, len(m))\n",
    // Case mapping of ASCII texts byte by byte and of mixed ones, and the characters a
    // quoted text writes as `\u{..}` (combining marks, invisible and unassigned ones).
    "t = \"Item 9: value=27 ~[]^\"\nprint(t.upper(), t.lower(), \"aΣ b ß İ é\".upper(), \"ΑΣ ΣA\".lower())\nprint([\"i\u{307}\", \"a\u{200b}b\", \"\u{feff}x\", \"e\u{301}\", \"\u{378}\", \"\u{a0}\", \"😀\"])\n",
];

/// Programs that stop with an error: the lines before it and the error are compared.
const FAILING: &[&str] = &[
    "i = 9223372036854775807\nprint(1)\nj = i + 1\nprint(j)\n",
    "fn f(a, b):\n    return a * b\nprint(f(3, 4))\nprint(f(9223372036854775807, 2))\n",
    "x = 7\ny = x - 7\nprint(x)\nprint(x / y)\n",
    "x = 7.5\ny = x - 7.5\nprint(x)\nprint(x / y)\n",
    "x = 7.5\nprint(x % 0.0)\n",
    "x = 7\nprint(x % (x - 7))\n",
    "n = 0 - 9223372036854775807 - 1\nprint(n)\nprint(-n)\n",
    "n = 0 - 9223372036854775807 - 1\nprint(abs(n + 1))\nprint(abs(n))\n",
    "xs = [1, 2]\ni = 5\nprint(xs[1])\nprint(xs[i])\n",
    "xs = [1, 2]\ni = 5\nxs[1] = 3\nxs[i] = 4\n",
    "n = 5\nn.x = 1\n",
    "model P(x)\nmodel Q(y)\nfn get(o):\n    return o.y\nprint(get(Q(2)))\nprint(get(P(1)))\n",
    "model P(x)\nmodel Q(y)\nfn put(o):\n    o.y = 3\nq = Q(2)\nput(q)\nprint(q)\np = P(1)\nput(p)\n",
    "fn f(n):\n    return f(n + 1) + 1\nprint(f(0))\n",
    "i = 0\nwhile true:\n    i += 1\n",
    "print([i for i in 0..20000000].len)\n",
    "t = true\nprint(t + 1)\n",
    "s = 0\nfor i in 0..3:\n    s += i\nprint(s)\nprint(s < \"a\")\n",
    "m = {\"a\": 1}\nprint(m[\"a\"])\nprint(m[\"b\"])\n",
    "fn g(x):\n    if x > 1:\n        raise \"too big: {x}\"\n    return x\nprint(g(1))\nprint(g(2))\n",
    "fn peek():\n    return later\nprint(peek())\nlater = 5\n",
];

#[test]
fn specialised_programs_match_the_interpreter() {
    if !native_toolchain_ready() {
        return;
    }
    for src in PROGRAMS {
        assert_same_run(src);
    }
}

#[test]
fn specialised_programs_stop_with_the_interpreters_error() {
    if !native_toolchain_ready() {
        return;
    }
    for src in FAILING {
        assert_same_run(src);
    }
}

/// A path in the system's temporary directory, written the way an Ahsare text literal takes
/// it (forward slashes: a backslash would start an escape).
fn temp_path(name: &str) -> String {
    std::env::temp_dir()
        .join(format!("ahsare_native_{}_{name}", std::process::id()))
        .to_string_lossy()
        .replace('\\', "/")
}

#[test]
fn files_are_read_and_written_as_the_interpreter_does() {
    if !native_toolchain_ready() {
        return;
    }
    let note = temp_path("note.txt");
    let missing = temp_path("missing.txt");
    let bytes = temp_path("bytes.bin");
    std::fs::write(&bytes, [0xFFu8, 0xFE, b'a']).unwrap();
    assert_same_run(&format!(
        "fn save(path, text) uses FS:\n    return file_write(path, text)\nfn load(path) uses FS:\n    return file_read(path)\nprint(save(\"{note}\", \"bir\\niki ığüşöç\\n\"))\nt = load(\"{note}\")\nprint(t.len, t.lines)\nprint(save(\"{note}\", \"\"))\nprint(load(\"{note}\").len)\ntry:\n    print(load(\"{missing}\"))\nexcept e:\n    print(\"caught\")\nprint(load(\"{note}\") else \"other\")\n"
    ));
    // The system's own words for a missing file, and a failure `else` does not take.
    assert_same_run(&format!(
        "print(\"before\")\nprint(file_read(\"{missing}\") else \"other\")\n"
    ));
    assert_same_run(&format!("print(file_read(\"{bytes}\"))\n"));
    assert_same_run("fn load(path) uses FS:\n    return file_read(path)\nprint(load(5))\n");
    assert_same_run(&format!(
        "fn save(path, text) uses FS:\n    return file_write(path, text)\nprint(save(\"{note}\", [1]))\n"
    ));
    let _ = std::fs::remove_file(&note);
    let _ = std::fs::remove_file(&bytes);
}

/// One function per kind of mistake, each called with a value of the wrong kind inside a
/// `try` that prints the message: the built program words every one as the interpreter does.
const WORDING: &str = r#"model P:
    x: Int
fn up(a):
    return a.upper()
fn has(a, b):
    return a.contains(b)
fn cut(a, b):
    return a.split(b)
fn rep(a, b):
    return a.repeat(b)
fn times(a, b):
    return a * b
fn plus(a, b):
    return a + b
fn below(a, b):
    return a < b
fn at(a, b):
    return a[b]
fn span(a, b):
    return [i for i in a..b]
fn put(a, b):
    a[b] = 1
    return a
fn got(a, b):
    return a.get(b, 0)
fn drop_key(a, b):
    a.remove(b)
    return a
fn show(tag, text):
    print(tag, text)
try:
    show("up", up(5))
except e:
    show("up", e)
try:
    show("up", up(P(1)))
except e:
    show("up", e)
try:
    show("up", up([1]))
except e:
    show("up", e)
try:
    show("has", has("ab", 5))
except e:
    show("has", e)
try:
    show("has", has({"a": 1}, 5))
except e:
    show("has", e)
try:
    show("cut", cut("a b", true))
except e:
    show("cut", e)
try:
    show("rep", rep("ab", 1.5))
except e:
    show("rep", e)
try:
    show("rep", rep("ab", 9223372036854775807))
except e:
    show("rep", e)
try:
    show("times", times("ab", 9223372036854775807))
except e:
    show("times", e)
try:
    show("times", times([1, 2, 3], 9223372036854775807))
except e:
    show("times", e)
try:
    show("times", times([1, 2, 3], 6148914691236517206))
except e:
    show("times", e)
try:
    show("plus", plus([0 for i in 0..300], [0 for i in 0..300]).len)
except e:
    show("plus", e)
try:
    show("below", below(true, false))
except e:
    show("below", e)
try:
    show("below", below("a", 1))
except e:
    show("below", e)
try:
    show("at", at({"a": 1}, 1))
except e:
    show("at", e)
try:
    show("at", at(5, 1))
except e:
    show("at", e)
try:
    show("span", span(0, 1.5))
except e:
    show("span", e)
try:
    show("span", span("a", 3))
except e:
    show("span", e)
try:
    show("put", put(5, 0))
except e:
    show("put", e)
try:
    show("put", put(P(1), 0))
except e:
    show("put", e)
try:
    show("put", put({"a": 1}, 0))
except e:
    show("put", e)
try:
    show("got", got({"a": 1}, 0))
except e:
    show("got", e)
try:
    show("drop", drop_key({"a": 1}, 0))
except e:
    show("drop", e)
"#;

#[test]
fn mistakes_of_kind_are_worded_as_the_interpreter_words_them() {
    if !native_toolchain_ready() {
        return;
    }
    assert_same_run(WORDING);
}
