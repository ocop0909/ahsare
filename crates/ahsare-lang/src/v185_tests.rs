//! Tests for docs/DESIGN_V185.md: `bisect`, `divmod`, `partition`, `replace(a, b, n)`,
//! `split(sep, n)`, `rsplit(sep, n)`, `find` and `count` with places answered in Rust.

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
fn searches_splits_and_divisions_answer_as_python_answers() {
    let out = py(r#"import bisect
xs = [1, 3, 3, 5, 9]
print(bisect.bisect_left(xs, 3), bisect.bisect_right(xs, 3), bisect.bisect(xs, 10), bisect.bisect_left([1.5, 2.5], 2), bisect.bisect_right(['a', 'c'], 'b'), bisect.bisect_left([(1, 'a'), (2, 'b')], (2, 'a')))
bisect.insort(xs, 4)
print(xs, divmod(7, -2), divmod(-7.5, 2), divmod(True, 3), divmod(10**20, 7), divmod(-2.5, -(10**19)))
print("k=v=w".partition("="), "k=v=w".rpartition("="), "abc".partition("x"), "abc".rpartition("x"))
print("a-b-c-d".replace("-", "+", 2), "abc".replace("", "|", 2), "aaa".replace("a", "b", 0), "ab".replace("x", "y", -1))
print("a b  c ".split(None, 1), "  a b  c  ".rsplit(None, 1), "a,b,c".rsplit(",", 1), "a,b,c".split(",", 0), "x\u3000y".split(None, 5))
print("abcabc".find("c", 3), "abcabc".find("c", -2), "abcabc".count("b", 1, 4), "éaéa".find("a", 2), "abc".count("", 1), "abc".find("", 5))
for f in [lambda: divmod(1, 0), lambda: divmod(1.5, 0), lambda: divmod("a", 2), lambda: "a".partition(""), lambda: "a".split(3, 1), lambda: "a".replace("a", 1, 1), lambda: bisect.bisect_left([1, 2], "x")]:
    try:
        print(f())
    except Exception as e:
        print(type(e).__name__, e)
"#);
    let want = [
        r#"1 3 5 1 1 1"#,
        r#"[1, 3, 3, 4, 5, 9] (-4, -1) (-4.0, 0.5) (0, 1) (14285714285714285714, 2) (0.0, -2.5)"#,
        r#"('k', '=', 'v=w') ('k=v', '=', 'w') ('abc', '', '') ('', '', 'abc')"#,
        r#"a+b+c-d |a|bc aaa ab"#,
        r#"['a', 'b  c '] ['  a b', 'c'] ['a,b', 'c'] ['a,b,c'] ['x', 'y']"#,
        r#"5 5 1 3 3 -1"#,
        r#"ZeroDivisionError integer division or modulo by zero"#,
        r#"ZeroDivisionError float divmod()"#,
        r#"TypeError unsupported operand type(s) for divmod(): 'str' and 'int'"#,
        r#"ValueError empty separator"#,
        r#"TypeError must be str or None, not int"#,
        r#"TypeError replace() argument 2 must be str, not int"#,
        r#"TypeError '<' not supported between instances of 'int' and 'str'"#,
    ];
    assert_eq!(out, want);
}
