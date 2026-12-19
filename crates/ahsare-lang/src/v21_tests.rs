//! Tests for docs/DESIGN_V21.md: spellings of other languages that mean what Ahsare already
//! has (`habits.rs`, `habit_calls.rs` and the parser's part), and what stays as it was.
//!
//! [`NATIVE_PROGRAMS`] is also compiled by the native differential test in
//! `aot_dyn_tests.rs`: everything here is rewritten before any engine sees it, so a built
//! program prints the same lines.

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

/// Programs with their output, run by the interpreter here and built by the native test.
pub(crate) const NATIVE_PROGRAMS: &[(&str, &[&str])] = &[
    // What the sessions of the trial still met: a text after `//`, `.rfind`, `.clear()`.
    (
        r#"def two(n):
    if n < 10:
        return "0" + str(n)
    return str(n)
def clock(m):
    return two(m // 60) + ":" + two(m % 60)
d = {"x": 1, "y": 2}
xs = [3, 4, 5]
print(xs.pop(0), xs)
xs.clear()
d.clear()
print(xs, d, "a.b.c".rfind("."), "abc".rfind("z"))
print(clock(605))
"#,
        &["3 [4, 5]", "[] {} 3 -1", "10:05"],
    ),
    // `def`, defaults, named arguments, type hints of another language, a description.
    (
        r#"def area(w: int, h: int = 2, unit: str = "m") -> str:
    """The area as text.

    Two lines of description with {braces}.
    """
    return f"{w * h} {unit}2"
print(area(3))
print(area(3, 4))
print(area(3, unit="cm"))
print(area(h=5, w=2))
"#,
        &["6 m2", "12 m2", "6 cm2", "10 m2"],
    ),
    // `True`, `False`, `None`, `is`, `is not`, `__name__`, `global`.
    (
        r#"count = 0
def bump(by=1):
    global count
    count = count + by
def main():
    bump()
    bump(by=4)
    x = None
    if x is None and count is not None:
        print(count, True, not False)
if __name__ == "__main__":
    main()
"#,
        &["5 true true"],
    ),
    // Floor division, also of negative numbers and of floats; `//=` and `**=`.
    (
        r#"n = 17
print(n // 5, -n // 5, n // -5, -n // -5, 7.5 // 2, 6 // 3, -6 // 3)
n //= 5
n **= 2
print(n)  # nine
half = n // 2 - 1
print(half)
"#,
        &["3 -4 -4 3 3 2 -2", "9", "3"],
    ),
    // `lambda` where a built-in takes a function; `key`, `reverse`; ties keep their order.
    (
        r#"rows = [["a", 2], ["b", 5], ["c", 2], ["d", 5]]
print(sorted(rows, key=lambda r: r[1]))
print(sorted(rows, key=lambda r: r[1], reverse=True))
print(sorted([3, 1, 2], reverse=True), sorted(["b", "A"], key=str.lower))
print(max(rows, key=lambda r: r[1]), min(rows, key=lambda r: r[1]))
print(list(map(lambda r: r[0], rows)), list(filter(lambda r: r[1] > 2, rows)))
print(list(map(str, [1, 2])), list(map(len, ["ab", "c"])))
rows.sort(key=lambda r: -r[1])
print(rows[0], rows[3])
score = {"a": 3, "b": 7}
print(max(score, key=score.get), sorted(score.items(), key=lambda kv: -kv[1]))
"#,
        &[
            r#"[["a", 2], ["c", 2], ["b", 5], ["d", 5]]"#,
            r#"[["b", 5], ["d", 5], ["a", 2], ["c", 2]]"#,
            r#"[3, 2, 1] ["A", "b"]"#,
            r#"["b", 5] ["a", 2]"#,
            r#"["a", "b", "c", "d"] [["b", 5], ["d", 5]]"#,
            r#"["1", "2"] [2, 1]"#,
            r#"["b", 5] ["c", 2]"#,
            r#"b [["b", 7], ["a", 3]]"#,
        ],
    ),
    // `range`, `enumerate` with a start, `isinstance`, `list`, `set`, `dict`, `bool`.
    (
        r#"print(list(range(3)), list(range(2, 5)), list(range(10, 0, -4)), list(range(0, 7, 3)))
for i, w in enumerate(["a", "b"], 1):
    print(i, w)
print(isinstance(3, int), isinstance("a", (int, str)), isinstance(2.5, int), isinstance([1], list))
print(list("ab"), list({"k": 1}), set([3, 1, 3]), {2, 2, 5}, dict(a=1), bool([]), bool("x"))
print({str(k): k * k for k in range(3)}, {w[0] for w in ["ab", "ac", "b"]})
"#,
        &[
            "[0, 1, 2] [2, 3, 4] [10, 6, 2] [0, 3, 6]",
            "1 a",
            "2 b",
            "true true false true",
            r#"["a", "b"] ["k"] [3, 1] [2, 5] {"a": 1} false true"#,
            r#"{"0": 0, "1": 1, "2": 4} ["a", "b"]"#,
        ],
    ),
    // Tuples are lists; `return a, b`; `a = b = 0`; `assert`; `del`; slices with a step.
    (
        r#"def span(xs):
    return min(xs), max(xs)
lo, hi = span([4, 9, 1])
a = b = lo + hi
pair = (lo, hi)
assert a == 10, "sum is off"
m = {"x": 1, "y": 2}
del m["x"]
xs = [5, 6, 7, 8, 9]
del xs[0]
xs.extend([10, 11])
print(pair, a, b, m, xs, xs[::2], xs[::-1], xs[1:4:2], "abcdef"[::2], "abc"[::-1])
"#,
        &[
            r#"[1, 9] 10 10 {"y": 2} [6, 7, 8, 9, 10, 11] [6, 8, 10] [11, 10, 9, 8, 7, 6] [7, 9] ace cba"#,
        ],
    ),
    // `match` with values, alternatives, a name that takes the value, a condition.
    (
        r#"def kind(v):
    match v:
        case 0:
            return "zero"
        case 1 | 2 | 3:
            return "small"
        case "x" | "y":
            return "letter"
        case None:
            return "nothing"
        case _ if isinstance(v, int) and v < 0:
            return "negative"
        case other:
            return f"other {other}"
print(kind(0), kind(2), kind("y"), kind(None), kind(-4), kind(99))
"#,
        &["zero small letter nothing negative other 99"],
    ),
    // Errors of other languages: kinds are dropped, the message is what is raised.
    (
        r#"import math
import json
from typing import Optional
def root(x: float) -> Optional[float]:
    if x < 0:
        raise ValueError(f"negative: {x}")
    return math.sqrt(x)
try:
    root(-1)
except ValueError as e:
    print("caught", e)
try:
    root(-2)
except (ValueError, TypeError):
    print("caught again")
try:
    raise KeyError
except Exception as e:
    print(e)
print(root(16), math.floor(2.7), math.pi > 3.14, json.loads("[1, 2]")[1], json.dumps({"a": 1}))
print("a", 1, sep="-")
m = {"k": 1}
print(m.get("k"), m.get("z"), m.get("z", 0), " pad ".strip(), m.copy() == m)
"#,
        &[
            "caught negative: -1",
            "caught again",
            "KeyError",
            r#"4 2 true 2 {"a":1}"#,
            "a-1",
            "1 () 0 pad true",
        ],
    ),
];

#[test]
fn spellings_of_other_languages_run() {
    for (src, expected) in NATIVE_PROGRAMS {
        assert_eq!(out(src), *expected, "{src}");
    }
}

#[test]
fn a_program_that_binds_one_of_the_words_keeps_its_own() {
    // A name the program assigns, declares or takes as a parameter is that name.
    assert_eq!(
        out("True = 5\nNone = 6\nrange = [1, 2]\nprint(True + None, range)\n"),
        ["11 [1, 2]"]
    );
    assert_eq!(
        out("fn range(a):\n    return a * 2\nfn list(x):\n    return [x, x]\nprint(range(4), list(1))\n"),
        ["8 [1, 1]"]
    );
    assert_eq!(
        out("fn f(is, lambda):\n    return is + lambda\ndef = 3\nmatch = 4\nprint(f(1, 2), def, match)\n"),
        ["3 3 4"]
    );
    // A model's own method of one of the names is called as it is.
    assert_eq!(
        out("model Box(items):\n    fn get(k) = items[k] * 10\n    fn extend(v):\n        items.push(v)\nb = Box([1, 2])\nb.extend(3)\nprint(b.get(2), b.items)\n"),
        ["30 [1, 2, 3]"]
    );
}

#[test]
fn a_comment_after_a_value_stays_a_comment() {
    // Words, a date, a word the program does not bind: comments, as before.
    assert_eq!(
        out("x = 5 // 3 retries allowed\ny = 5 // 2024-01-01\nz = 5 // TODO\nw = 5 // see (above\n// 2 things\nu = \"a//b\" // ok\nprint(x, y, z, w, u)\n"),
        ["5 5 5 5 a//b"]
    );
    // A tail made of the program's names is a division.
    assert_eq!(
        out("total = 10\ncount = 3\nprint(total // count, (total + 1) // len([1, 2]))\n"),
        ["3 5"]
    );
}

#[test]
fn what_is_not_taken_says_so() {
    for (src, part) in [
        (
            "def f(a, b):\n    return a\nprint(f(1, c=2))\n",
            "Function `f` has no parameter `c`: `f(a, b)`",
        ),
        (
            "def f(a, b=1):\n    return a\nprint(f(b=2))\n",
            "The call of `f` gives no `a`: `f(a, b = ..)`",
        ),
        (
            "def f(a, b=1):\n    return a\nprint(f(1, a=2))\n",
            "The call of `f` gives `a` twice",
        ),
        (
            "def f(a=1, b):\n    return a\n",
            "Parameter `b` has no default but follows one that has",
        ),
        (
            "def f(a, b=g()):\n    return a\n",
            "The default of `b` must be a plain value",
        ),
        (
            "print(len([1], key=2))\n",
            "`len` takes no argument named `key`",
        ),
        (
            "f = lambda x: x + 1\n",
            "A `lambda` stands where a built-in takes a function",
        ),
        (
            "x = 3\nmatch x:\n    case 1:\n        print(1)\n",
            "No `case` of the `match` on line 2 takes 3; add the case, or `case _:`",
        ),
        (
            "x = 3\nmatch x:\n    case _:\n        print(1)\n    case 2:\n        print(2)\n",
            "This `case` can never run",
        ),
        ("print(\"a\", end=\"\")\n", "`print` always ends its line"),
        ("assert 1 == 2\n", "Assertion failed (line 1)"),
        ("assert 1 == 2, \"numbers differ\"\n", "numbers differ"),
        ("print(isinstance(1, Thing))\n", "`isinstance` knows `int`"),
        (
            "print(list(range(0, 5, 0)))\n",
            "range() needs a step other than 0",
        ),
    ] {
        let e = err(src);
        assert!(e.contains(part), "{src}\n{e}");
    }
}

#[test]
fn triple_quoted_text_is_a_text_and_lines_keep_their_numbers() {
    assert_eq!(
        out("text = \"\"\"one\ntwo {not a name}\"\"\"\nprint(text.lines.len, text)\n"),
        ["2 one\ntwo {not a name}"]
    );
    // The error is reported on its own line, after a description of three lines.
    let e = err("def f(x):\n    \"\"\"A.\n\n    B.\"\"\"\n    return x / 0\nf(1)\n");
    assert!(
        e.contains("Division by zero") || e.contains("division"),
        "{e}"
    );
    let run =
        crate::run_source("def f(x):\n    \"\"\"A.\n\n    B.\"\"\"\n    return x / 0\nf(1)\n");
    assert_eq!(run.error_line, Some(5));
}

/// What stood in a program before this round keeps its meaning: a text alone on the first
/// line of an `fn` body is printed, and Ahsare's own parameter types stay.
#[test]
fn what_ran_before_reads_as_before() {
    let run = crate::run_source(
        "fn f(x):\n    \"called with {x}\"\n    return x + 1\ndef g(x):\n    \"a description\"\n    return x * 2\nprint(f(1), g(2))\n",
    );
    assert!(run.error.is_none(), "{:?}", run.error);
    assert_eq!(run.stdout, vec!["called with 1", "2 4"]);
    let tokens = crate::lexer::lex("fn f(xs: List[Int], n: Int) -> Int:\n    return n\n").unwrap();
    let kept = crate::habits::normalize(&tokens, false);
    assert_eq!(kept, tokens);
    let tokens = crate::lexer::lex("def f(xs: List[int], n: int) -> int:\n    return n\n").unwrap();
    let plain = crate::lexer::lex("fn f(xs, n):\n    return n\n").unwrap();
    assert_eq!(crate::habits::normalize(&tokens, false), plain);
}

/// A `main` written with `def` is started by the program, as in Python, and not a second
/// time after the script; one written with `fn` is started after the script as before.
#[test]
fn a_def_main_is_started_by_the_program() {
    let run = crate::run_source("def main(text):\n    print(\"got\", text)\nmain(\"hi\")\n");
    assert!(run.error.is_none(), "{:?}", run.error);
    assert_eq!(run.stdout, vec!["got hi"]);
    let run = crate::run_source("def main():\n    print(\"never\")\nprint(\"end\")\n");
    assert!(run.error.is_none(), "{:?}", run.error);
    assert_eq!(run.stdout, vec!["end"]);
    let run = crate::run_source("fn main():\n    print(\"started\")\nprint(\"end\")\n");
    assert!(run.error.is_none(), "{:?}", run.error);
    assert_eq!(run.stdout, vec!["end", "started"]);
}
