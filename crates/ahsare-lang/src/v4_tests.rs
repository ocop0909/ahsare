//! Tests for the v4 additions (docs/DESIGN_V4.md): loop control, script-level names inside
//! functions, the wider operator set and the larger standard library.
//!
//! [`NATIVE_PROGRAMS`] is also compiled by the native differential test in
//! `aot_dyn_tests.rs`, so every program in it must print the same lines in every engine.

use super::*;

/// Output lines of a program run from source.
fn out(src: &str) -> Vec<String> {
    match AhsareInterpreter::from_source_keeping_output(src) {
        Ok(interp) => interp.logs().to_vec(),
        Err((e, logs)) => panic!("program failed: {e}\nafter output {logs:?}\n{src}"),
    }
}

/// The error a program stops with.
fn err(src: &str) -> String {
    match AhsareInterpreter::from_source(src) {
        Ok(interp) => panic!("expected an error, got output {:?}\n{src}", interp.logs()),
        Err(e) => e.to_string(),
    }
}

/// Programs every engine must agree on (interpreter, dynamic C runtime under sanitizers).
pub(crate) const NATIVE_PROGRAMS: &[&str] = &[
    // break / continue in `for` over a list, a range, `while`, `repeat`, nested loops.
    r#"fn first_big(xs, limit):
    var found = -1
    for x in xs:
        if x <= limit:
            continue
        found = x
        break
    return found
print(first_big([1, 5, 9, 12], 6), first_big([1, 2], 6))
var total = 0
for i in 0..10:
    if i % 2 == 0:
        continue
    if i > 7:
        break
    total += i
print(total)
var n = 0
while true:
    n += 1
    if n >= 5:
        break
print(n)
for i in 0..3:
    for j in 0..3:
        if j == 2:
            break
        if i == 1:
            continue
        print("{i}{j}")
repeat 5:
    n += 1
    if n > 7:
        break
print(n)
"#,
    // Leaving a loop from inside `try` and from inside a handler releases what the body
    // owned (strings, lists) and restores the handler chain.
    r#"words = ["a", "bb", "ccc", "dddd"]
seen = []
for w in words:
    label = "word {w}"
    try:
        parts = [label, w]
        if w.len == 2:
            continue
        if w.len == 4:
            break
        seen.push(parts[0])
    except e:
        print(e)
print(seen)
for w in words:
    copy = "{w}{w}"
    try:
        raise copy
    except e:
        other = [e, copy]
        if e == "bbbb":
            continue
        if e == "cccccc":
            break
        print(other)
try:
    raise "still caught"
except e:
    print(e)
"#,
    // Turkish forms, and the words as ordinary names outside a loop.
    r#"devam = 3
kır = 4
print(devam + kır)
toplam = 0
için i içinde 0..10:
    eğer i == 2:
        devam
    eğer i == 5:
        kır
    toplam += i
print(toplam)
"#,
    // Script-level names inside functions: read, updated in place, assigned when declared
    // with `var`; a plain assignment in a function is a local; a name read before the
    // statement binding it ran is an error `try` can catch.
    r#"LIMIT = 10
names = ["a"]
print(LIMIT)
var hits = 0
step = 2
fn over(x) = x > LIMIT
fn add(n):
    names.push(n)
    hits = hits + 1
fn bump():
    step += 1
    names[0] = "A"
fn total_of(xs):
    total = 0
    for x in xs:
        total += x
    return total
fn peek() = total
fn early() = later + 1
try:
    print(early())
except e:
    print(e)
add("b")
bump()
total = total_of([1, 2, 3])
later = 5
print(over(11), names, hits, step, total, peek(), early())
fn main():
    add("c")
    print(names, hits, peek())
"#,
    "fn f():\n    return later\nprint(1)\nf()\nlater = 2\n",
    // `*=`, `/=`, `%=` on names, elements, fields and every numeric / repeatable type.
    r#"model Acc:
    n: Int
x = 6
x *= 7
x /= 4
x %= 6
f = 1.5
f *= 4
f /= 8
f %= 0.5
xs = [1, 2, 3]
xs[1] *= 10
xs[2] %= 2
m = {"a": 9}
m["a"] /= 2
acc = Acc(5)
acc.n *= acc.n
s = "ab"
s *= 3
print(x, f, xs, m, acc.n, s)
fn fact(n):
    r = 1
    for i in 1..=n: r *= i
    r
fact(10)
try:
    x /= 0
except e:
    e
try:
    x %= 0
except e:
    e
"#,
    // `**`, chained comparisons, exponent literals, inclusive ranges, math functions.
    r#"print(2 ** 10, -2 ** 2, 2 ** 3 ** 2, (-2) ** 3, 0 ** 0, 7 ** 1)
print(2.0 ** -1, 9 ** 0.5, 2 ** 0.5, 1.5 ** 2, pow(3, 4))
print(1e3, 2.5E-3, 1_0e1, 6.02e23, 1e-7)
print(round(2.5), round(-2.5), round(2.4), round(7), floor(-2.5), ceil(2.1), ceil(-0.5))
print(round(3.14159, 2), round(2.675, 2), round(1234.5678, 0), round(5, 3), round(-0.125, 2))
print(sqrt(16), sqrt(2), sqrt(0), 3.7.round(), 10.sqrt())
x = 5
xs = [3, 9]
print(1 < x < 10, 1 < x <= 4, 0 <= x < 10 > 3, xs[0] < x < xs[1], 5 >= x >= 5 > 4)
print(1 < 2 == true, not 1 < x < 3)
total = 0
for i in 1..=4: total += i
print(total, [i for i in 0..=2])
fn attempt(a, b):
    try:
        return a ** b
    except e:
        return e
print(attempt(2, -1))
print(attempt(2, 64))
print(attempt(3, 39), attempt(3, 40))
print(attempt(-8.0, 0.5))
print(attempt(0.0, -1))
print(attempt("a", 2))
print(attempt(-1, 9223372036854775807), attempt(1, 9223372036854775807))
fn safe(f):
    try:
        return round(f, 16)
    except e:
        return e
safe(1.5)
try:
    sqrt(-1)
except e:
    e
try:
    floor(1e300)
except e:
    e
try:
    ceil("x")
except e:
    e
"#,
    // Fractional exponents, at ordinary sizes and at the edges of the Float range, and Floats
    // whose exact value lies halfway between two shortest spellings. Each engine computes
    // the power with the same IEEE steps and prints the larger neighbour of a halfway value.
    r#"print(2.0 ** 0.3, 10.0 ** 1.5, 8.0 ** (1.0 / 3.0), 0.7 ** -2.25, 123.456 ** 0.789)
print(1e300 ** 1.05, 1e-300 ** 1.2, 2.0 ** -1075.5, 1.0 ** 123.456, 3.0 ** 1e-300)
print(1.0000000000000002 ** 1e18, (-1.0000000000000002) ** 1e17, 9.5 ** 2.5, 1e22 ** 0.1)
print(2.718281828459045 ** 3.141592653589793, 3.141592653589793 ** 2.718281828459045)
print(1.0000001 ** 12345678.9, 6.02e23 ** -0.75 * 1e18, 5e-324 ** 0.999 > 0.0, 2.0 ** -1074.5 == 5e-324)
print(1852058390409189.25, 1701110372269125.75, 4503599627370496.5, 1125899906842624.25)
print(562949953421312.125, 562949953421312.375, 0.1 + 0.2, 1e21, 1.5e-7)
"#,
    // Float powers with a whole-number exponent or +-0.5: the same bits on every engine.
    r#"print(1.05 ** 10, 0.93 ** -179, 1.1 ** 3, 2.5 ** -7, 7.77 ** 25)
print(0.3 ** 40, 123.456 ** -12, (-1.5) ** 9, (-0.7) ** -11, 3.0 ** 646)
print(0.5 ** 2000, 2.0 ** -1074, 1e200 ** 2, 9.0 ** -0.5, 8.0 ** -0.5)
print(2.0 ** 0.5, 1e-300 ** 0.5, 12.0 ** -0.5, 10.0 ** -3, 2 ** -2.0)
print(3 ** 4.0, 1.0000001 ** 1000000, 0.999 ** -5000, 6.02e23 ** 3, 1.6e-19 ** -4)
print(24.991487 ** -0.5, 37.709521 ** -0.5, 1.3544 ** 39, 26.03 ** 0.5, 18.87 ** -0.5)
print(4.26 ** -0.5, 8.826 ** 0.5, 6.6 ** -0.5, 24.77 ** -44, 38.9 ** -34)
print(38.41 ** 51, 11.71 ** -0.5, 25.1 ** -0.5, 8.0358 ** -22, 14.58 ** 59)
"#,
    // Range slices, `pop(i)`, `insert`, `remove` on lists and maps, `count`.
    r#"xs = [5, 6, 7, 8, 9]
print(xs[1..3], xs[0..=1], xs[2 to 3], "merhaba"[0..3])
print(xs.pop(0), xs.pop(-1), xs)
xs.insert(0, 1)
xs.insert(99, 2)
xs.insert(-1, 3)
print(xs)
xs.remove(7)
print(xs, xs.count(6), [1, 2, 2, "2"].count(2), "abcabca".count("a"), "aaa".count("aa"), "ağ".count(""))
m = {"b": 2, "a": 1, "c": 3}
m.remove("b")
print(m, m.len)
print(xs.remove(42) else "yok")
print(m.remove("z") else "anahtar yok")
print(xs.pop(10) else "sınır dışı")
model Box(items, tags)
b = Box([1, 2, 3], {"x": 1})
b.items.remove(2)
b.items.insert(1, 9)
b.tags.remove("x")
print(b.items, b.tags)
ys = xs
ys.remove(6)
print(xs, ys)
fn drop(q):
    q.pop(0)
    return q
print(drop([1, 2, 3]))
xs.count(1)
"#,
    // `pass` / `geç` as an empty statement; elsewhere the word is a name.
    r#"fn nothing():
    pass
fn sign(n):
    if n > 0:
        pass
    else:
        return -1
    return 1
var c = 0
for i in 0..3:
    pass
while c < 2:
    c += 1
    geç
try:
    print(1 / 0)
except:
    pass
nothing()
print(sign(4), sign(-4), c)
pass = 7
print(pass + 1)
"#,
];

#[test]
fn script_level_names_are_visible_in_functions() {
    assert_eq!(
        out(NATIVE_PROGRAMS[3]),
        [
            "10",
            "Unknown symbol: later",
            "true [\"A\", \"b\"] 1 3 6 6 6"
        ]
    );
    assert!(err(NATIVE_PROGRAMS[4]).contains("later"));
}

#[test]
fn an_update_that_would_only_make_a_local_is_rejected() {
    let e = err("count = 0\nfn bump():\n    count = count + 1\nbump()\n");
    assert!(e.contains("makes a new local variable"), "{e}");
    assert!(e.contains("count += ..."), "{e}");
    // With `var` the assignment updates the script's variable; a parameter or an earlier
    // local of that name is an ordinary local.
    assert_eq!(
        out("print(0)\nvar count = 0\nfn bump():\n    count = count + 1\nbump()\nbump()\nprint(count)\n"),
        ["0", "2"]
    );
    assert_eq!(
        out("n = 5\nfn f(n):\n    n = n + 1\n    return n\nfn g():\n    n = 1\n    n = n + 1\n    return n\nprint(f(1), g(), n)\n"),
        ["2 2 5"]
    );
}

#[test]
fn a_secret_bound_by_the_script_is_still_tracked_inside_functions() {
    let e = err("k = secret(\"abc\")\nfn leak():\n    print(k)\nleak()\n");
    assert!(e.to_lowercase().contains("secret"), "{e}");
}

#[cfg(feature = "jit")]
#[test]
fn function_compilers_leave_script_level_names_to_the_other_engines() {
    let src = "LIMIT = 10\nfn over(x):\n    return x > LIMIT\nprint(over(11))\n";
    assert!(!crate::aot::typed_backend_accepts(src));
    assert!(matches!(
        crate::jit::jit_run(src, "t.ahs"),
        Ok(crate::jit::JitOutcome::Unsupported(_))
    ));
    // A local or parameter of the same name does not count.
    let src = "n = 10\nfn sq(n):\n    return n * n\nfn two():\n    let n = 2\n    return n\nprint(sq(n) + two())\n";
    assert!(crate::aot::typed_backend_accepts(src));
}

#[test]
fn native_programs_run_on_the_interpreter() {
    assert_eq!(
        out(NATIVE_PROGRAMS[0]),
        ["9 -1", "16", "5", "00", "01", "20", "21", "8"]
    );
    assert_eq!(
        out(NATIVE_PROGRAMS[1]),
        [
            "[\"word a\", \"word ccc\"]",
            "[\"aa\", \"aa\"]",
            "still caught"
        ]
    );
    assert_eq!(out(NATIVE_PROGRAMS[2]), ["7", "8"]);
}

#[test]
fn break_and_continue_need_a_loop() {
    for word in ["break", "continue"] {
        let e = err(&format!("x = 1\n{word}\n"));
        assert!(e.contains("only allowed inside"), "{e}");
        let e = err(&format!(
            "fn f():\n    for i in 0..2:\n        print(i)\n    {word}\nf()\n"
        ));
        assert!(e.contains("only allowed inside"), "{e}");
    }
}

#[test]
fn a_loop_left_early_does_not_count_the_skipped_iterations() {
    // 1000000 iterations is the limit; leaving at once never reaches it.
    let src = "var n = 0\nwhile true:\n    n += 1\n    if n == 3:\n        break\nfor i in 0..5000000:\n    if i == 2:\n        break\nprint(n)\n";
    assert_eq!(out(src), ["3"]);
}

#[test]
fn compound_operators_cover_the_five_arithmetic_operators() {
    assert_eq!(
        out("x = 3\nx *= 4\nx\nx /= 5\nx\nx %= 2\nx\n"),
        ["12", "2", "0"]
    );
    // The operator is one token: `x *= 2` never parses as `x * (= 2)`.
    assert_eq!(out("raise = 2\nraise *= 3\nraise\n"), ["6"]);
    assert!(err("y *= 2\n").contains("y"));
}

#[test]
fn power_binds_tighter_than_a_sign_and_groups_right() {
    assert_eq!(out("-2 ** 2\n2 ** -1.0\n2 * 3 ** 2\n"), ["-4", "0.5", "18"]);
    // A program's own `pow` does not change the operator.
    assert_eq!(out("fn pow(a, b) = 0\n2 ** 3\npow(2, 3)\n"), ["8", "0"]);
    assert!(err("2 ** 64\n").contains("Integer overflow"));
    assert!(err("2 ** -1\n").contains("2.0 ** -1"));
}

#[test]
fn chained_comparisons_read_the_middle_value_once_in_the_source() {
    assert_eq!(
        out("a = 1\nb = 2\nc = 3\na < b < c\na < b > c\nc > b > a >= 1\n"),
        ["true", "false", "true"]
    );
    // The first failing link short-circuits the rest.
    assert_eq!(out("xs = [1]\n5 < 3 < xs[9]\n"), ["false"]);
    // A call in the middle would run twice, so it is refused with the way out.
    let e = err("fn f() = 2\n1 < f() < 3\n");
    assert!(e.contains("store it in a variable first"), "{e}");
    // Equality keeps its old meaning: it compares the result of the first comparison.
    assert_eq!(out("1 < 2 == true\n"), ["true"]);
}

#[test]
fn exponent_literals_are_floats_and_leave_names_alone() {
    assert_eq!(
        out("1e3\n1E3 + 1\n12e-1\ntype(1e0)\n"),
        ["1000", "1001", "1.2", "Float"]
    );
    // `e` with no digit after it is not an exponent.
    assert_eq!(out("e = 5\nx = 2\nx * e\n"), ["10"]);
    assert!(err("1e999\n").contains("out of range"));
}

#[test]
fn rounding_is_half_away_from_zero_and_whole_results_are_ints() {
    assert_eq!(
        out("round(0.5)\nround(-0.5)\nround(1.49)\ntype(round(2.0))\ntype(round(2.0, 1))\n"),
        ["1", "-1", "1", "Int", "Float"]
    );
    assert_eq!(out("fn round(x) = 42\nround(1.2)\n"), ["42"]);
    assert!(err("round(1.5, -1)\n").contains("0 to 15"));
    assert!(err("round(1, 2, 3)\n").contains("argument"));
}

#[test]
fn an_uncaught_error_names_the_line_it_came_from() {
    let src =
        "fn f(xs):\n    t = 0\n    for x in xs:\n        t += 10 / x\n    t\nprint(1)\nf([1, 0])\n";
    let run = crate::run_source(src);
    assert_eq!(run.stdout, ["1"]);
    assert_eq!(run.error_line, Some(4));
    // A handled error leaves no line behind; the next uncaught one names its own.
    let run = crate::run_source("try:\n    1 / 0\nexcept e:\n    print(e)\nxs = [1]\nxs[3]\n");
    assert_eq!(run.stdout, ["Division by zero"]);
    assert_eq!(run.error_line, Some(6));
    // An error the checker finds names the statement it rejected.
    assert_eq!(
        crate::run_source("x = 1\ny = nope + 1\n").error_line,
        Some(2)
    );
    // A failing global initializer names its declaration.
    assert_eq!(
        crate::run_source("x = 1\nvar g = 1 / 0\n").error_line,
        Some(2)
    );
    // A run without an error has no line, also after a failed one on the same thread.
    assert_eq!(crate::run_source("print(1)\n").error_line, None);

    // The diagnostic keeps its first line and gains the location and the source text.
    let mut no_files = |_: &std::path::Path| -> std::io::Result<String> {
        Err(std::io::ErrorKind::NotFound.into())
    };
    let bundle = crate::bundle_from(
        std::path::Path::new("main.ahs"),
        src.to_string(),
        &mut no_files,
    )
    .unwrap_or_else(|e| panic!("{}", e.format_diagnostic()));
    let run = crate::run_source(&bundle.source);
    let error = run.error.expect("the program divides by zero");
    let shown = bundle.format_diagnostic_at(&error, run.error_line);
    assert!(
        shown.starts_with("error: Division by zero\n  --> main.ahs:4\n"),
        "{shown}"
    );
    assert!(shown.contains(" 4 |         t += 10 / x"), "{shown}");
    assert_eq!(
        bundle.format_diagnostic_at(&error, None),
        bundle.format_diagnostic(&error)
    );
}

#[test]
fn lists_and_maps_take_values_out_and_put_them_in() {
    let lines = out(NATIVE_PROGRAMS[NATIVE_PROGRAMS.len() - 2]);
    assert_eq!(lines[0], "[6, 7] [5, 6] [7, 8] mer");
    assert_eq!(lines[1], "5 9 [6, 7, 8]");
    assert_eq!(lines[2], "[1, 6, 7, 8, 3, 2]");
    assert_eq!(lines[3], "[1, 6, 8, 3, 2] 1 2 3 1 3");
    assert_eq!(lines[4], "{\"a\": 1, \"c\": 3} 2");
    assert_eq!(lines[5..8], ["yok", "anahtar yok", "sınır dışı"]);
    // A copy is its own list: removing from `ys` leaves `xs` alone.
    assert_eq!(lines[9], "[1, 6, 8, 3, 2] [1, 8, 3, 2]");
    // The checker knows which types have the methods.
    assert!(err("t = \"x\"\nt.remove(\"x\")\n").contains("String has no method `.remove()`"));
    assert!(err("xs = [1]\nxs.insert(1)\n").contains("expects 2 argument(s)"));
    assert!(err("xs = [1]\nxs.pop(\"a\")\n").contains("List index must be an integer"));
    assert!(err("m = {\"a\": 1}\nm.remove(1)\n").contains("Map key must be a String"));
    // A removed value is not printed; a count is.
    assert_eq!(out("xs = [1, 1]\nxs.remove(1)\nxs.count(1)\n"), ["1"]);
}

#[test]
fn pass_is_an_empty_statement() {
    assert_eq!(
        out(NATIVE_PROGRAMS[NATIVE_PROGRAMS.len() - 1]),
        ["1 -1 2", "8"]
    );
    // A function that only passes returns nothing, like any function without `return`.
    assert_eq!(out("fn f():\n    pass\nprint(f())\n"), ["()"]);
}

/// The whole diagnostic the command line prints for a failing program.
fn diagnostic(src: &str) -> String {
    let mut no_files = |_: &std::path::Path| -> std::io::Result<String> {
        Err(std::io::ErrorKind::NotFound.into())
    };
    let bundle = match crate::bundle_from(
        std::path::Path::new("main.ahs"),
        src.to_string(),
        &mut no_files,
    ) {
        Ok(bundle) => bundle,
        Err(e) => return e.format_diagnostic(),
    };
    let run = crate::run_source(&bundle.source);
    let error = run
        .error
        .unwrap_or_else(|| panic!("expected an error\n{src}"));
    bundle.format_diagnostic_at(&error, run.error_line)
}

#[test]
fn habits_from_other_languages_get_the_ahsare_spelling() {
    // Syntax: the hint is part of the message, so the JSON report carries it too.
    for (src, hint) in [
        ("def f(x):\n    return x\n", "a function starts with `fn`"),
        (
            "function f(x):\n    return x\n",
            "a function starts with `fn`",
        ),
        ("class A:\n    x = 1\n", "`model Name(field, field)`"),
        ("import math\n", "need no import"),
        ("from math import sqrt\n", "need no import"),
        ("f = lambda x: x + 1\n", "no anonymous functions"),
        (
            "xs = [1]\nys = xs.map(x => x * 2)\n",
            "no anonymous functions",
        ),
        ("x = 1\nx++\n", "write `x += 1`"),
        ("fn f(x) {\n    return x\n}\n", "there are no braces"),
        ("x = 1\nif x == 1 then\n    x\n", "a block starts with `:`"),
        (
            "try:\n    1 / 0\nexcept Exception as e:\n    e\n",
            "write `except e:`",
        ),
        ("x = 1\nprint(x is 1)\n", "compare with `==`"),
        ("x = 3\nprint(f\"{x}\")\n", "interpolates without a prefix"),
        ("print \"a\"\n", "`print` is a function"),
        ("fn f(a, b=2):\n    return a\n", "no default values"),
        ("x = 5\nprint(\"{x:,}\")\n", "write `.2f` (decimal places)"),
        ("for (i = 0; i < 3; i += 1):\n    i\n", "`for i in 0..n:`"),
        ("global x\n", "already sees the script's names"),
        ("xs = [1]\ndel xs[0]\n", "`xs.pop(i)`"),
        ("assert 1 == 1\n", "there is no `assert`"),
        (
            "fn f(x: int) -> int:\n    return x\n",
            "type names are capitalised",
        ),
        ("x = 1 ? 2 : 3\n", "`a if cond else b`"),
    ] {
        let e = err(src);
        assert!(e.contains(hint), "{src}\n{e}");
    }
    // Names, methods and types: the first line is the engines' own, the hint is a help line.
    for (src, help) in [
        ("x = True\n", "`true` / `false` in lower case"),
        ("x = None\n", "there is no null value"),
        ("for i in range(3): i\n", "`0..n`"),
        ("x = math.pi\n", "`sqrt(x)`"),
        ("console.log(1)\n", "`print(a, b)`"),
        ("xs = [1, 2]\nxs.length\n", "`len(x)`"),
        ("s = \" a \"\nprint(s.strip())\n", "`text.trim`"),
        (
            "fn g(v):\n    return v.strip()\nprint(g(\" a \"))\n",
            "`text.trim`",
        ),
        (
            "m = {\"a\": 1}\nprint(m.get(\"a\"))\n",
            "`m[key] else default`",
        ),
        ("x = \"5\"\nprint(x + 1)\n", "`str(n)`"),
    ] {
        let shown = diagnostic(src);
        let first = shown.lines().next().unwrap_or("");
        assert!(!first.contains("help"), "{shown}");
        assert!(
            shown.contains("   = help: ") && shown.contains(help),
            "{src}\n{shown}"
        );
    }
    // A name the program simply forgot keeps the general note.
    assert!(diagnostic("print(totl)\n").contains("= note: ensure the identifier is declared"));
    // A name set in a block and read after it: the hint names the block's line.
    let shown = diagnostic("x = 5\nif x > 3:\n    only = 1\nprint(only)\n");
    assert!(
        shown.contains("inside an indented block (line 3)"),
        "{shown}"
    );
    // The JSON report gives the same help.
    let report = crate::check_report("x = True\n", "main.ahs");
    assert_eq!(report["ok"], false);
    assert!(report["diagnostics"][0]["help"]
        .as_str()
        .is_some_and(|h| h.contains("lower case")));
}

#[test]
fn a_floor_division_from_python_is_not_read_as_a_comment() {
    for src in [
        "mid = (1 + 8) // 2\n",
        "print(abs(-3), 7 // 2)\n",
        "if 25 // 10:\n    1\n",
    ] {
        let e = err(src);
        assert!(e.contains("`//` starts a comment"), "{src}\n{e}");
        assert!(e.contains("Integer division is `/`"), "{src}\n{e}");
    }
    // Real comments stay comments: words after a number, a date, a comment on its own line.
    assert_eq!(
        out("x = 5 // 3 retries allowed\ny = 5 // 2024-01-01\n// 2 things\nu = \"a//b\" // ok\nprint(x, y, u)\n"),
        ["5 5 a//b"]
    );
    // `total // count` cannot be told from a comment, so it is a warning in the report.
    let report = crate::check_report(
        "total = 10\ncount = 3\navg = total // count\nk = total // TODO\nj = total // a note\nprint(avg, k, j)\n",
        "main.ahs",
    );
    assert_eq!(report["ok"], true);
    let warned: Vec<(u64, &str)> = report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| (d["line"].as_u64().unwrap(), d["kind"].as_str().unwrap()))
        .collect();
    assert_eq!(warned, [(3, "comment_after_value")]);
}

#[test]
fn the_word_not_covers_a_whole_comparison() {
    let src = "n = 17\nxs = [1, 2, 3]\ndone = false\n\
               print(not n > 20, not n == 17, not n in xs, not 2 in xs)\n\
               print(not done and n > 3, not not done, n > 3 and not n > 20)\n\
               print([x for x in xs if not x % 2 == 0])\n\
               print(!done == true, true == not done, not done == false)\n";
    assert_eq!(
        out(src),
        [
            "true false true false",
            "true false true",
            "[1, 3]",
            "true true false"
        ]
    );
    // `!` still binds to the one value after it, so this compares a Bool with an Int.
    assert!(err("n = 17\nprint(!n > 20)\n").contains("Cannot"));
}

#[test]
fn float_powers_with_fractional_exponents_are_correctly_rounded() {
    // The expected values were computed with 120-digit decimal arithmetic and rounded once.
    assert_eq!(
        out(NATIVE_PROGRAMS[NATIVE_PROGRAMS.len() - 4]),
        [
            "1.2311444133449163 31.622776601683793 2 2.231153293732844 44.68925627034346",
            "inf 0 0 1 1",
            "2708611108976671700000000000000000000000000000000000000000000000000000000000000000000000000000000 4398196873.9457445 278.16918188397506 158.4893192461114",
            "23.140692632779263 22.45915771836104",
            "3.4368928742452223 1.4631964256415628 true true",
            "1852058390409189.3 1701110372269125.8 4503599627370496 1125899906842624.3",
            "562949953421312.1 562949953421312.4 0.30000000000000004 1000000000000000000000 0.00000015",
        ]
    );
    // A negative base has no real power with a fractional exponent, at any size.
    assert!(err("print((-2.0) ** 0.3)\n").contains("no real result"));
    assert_eq!(out("print(0.0 ** 0.3, 0 ** 1.5)\n"), ["0 0"]);
}

#[test]
fn float_powers_with_whole_exponents_are_correctly_rounded() {
    // The expected values were computed with exact rational arithmetic and rounded once.
    let lines = out(NATIVE_PROGRAMS[NATIVE_PROGRAMS.len() - 3]);
    assert!(lines[0].starts_with(
        "1.628894626777442 438078.7717801805 1.3310000000000004 0.0016384 18219039189664880000000"
    ));
    assert!(lines[1].contains(" -38.443359375 -50.57333106630626 "));
    assert!(
        lines[2].starts_with("0 0.0000")
            && lines[2].contains(" inf 0.3333333333333333 0.3535533905932738")
    );
    assert!(
        lines[3].starts_with("1.4142135623730951 ")
            && lines[3].ends_with(" 0.28867513459481287 0.001 0.25")
    );
    assert!(lines[4].starts_with("81 1.1051709126143208 148.78490433895382 "));
    assert!(lines[5]
        .starts_with("0.2000340606990088 0.16284502383040772 137445.6055245355 5.101960407529639"));
    // Two Ints stay exact Ints, and a Float base takes a negative whole exponent.
    assert_eq!(
        out("print(3 ** 39, 2.0 ** -1, 0.0 ** 0.5, 4 ** 0.5)\n"),
        ["4052555153018976267 0.5 0 2"]
    );
    assert!(err("print((-8.0) ** 0.5)\n").contains("no real result"));
    assert!(err("print(0.0 ** -2)\n").contains("Division by zero"));
}
