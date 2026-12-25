//! Tests for docs/DESIGN_V152.md: Python's `%`, `//` and `divmod` of a `Float` without the
//! rounding of the old steps, `sum` of floats as Python 3.12 adds them, and a few built-ins
//! that stopped a program where Python answers.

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
fn float_remainders_and_quotients_are_pythons() {
    let out = py(r#"print(1e-7 % 3, -1e-7 % 3, 1e-7 % -3, 0.1 + 0.2 % 3, (1 / 3) % 7)
print(1e16 // 3, -1e16 // 3, 1e16 // -3, -0.5 // -3, 0.5 // -3, 1 // 0.1, 1 % 0.1)
print(divmod(1e16, 3), divmod(7.5, -2), divmod(-0.0, 3), divmod(-7, 2))
x = -1e-7
m = 3
k = -3
print(x % m, x % k, x % 2.5, -3.0 % 3, -3.0 % -3, 7 % m, -7 % m, 7 % k)
for v in [10, -10, 10.5, -10.5, 2**60]:
    print(v // 3, v % 3, v // -3, v % -3, v // 7)
"#);
    let want = [
        "1e-07 2.9999999 -2.9999999 0.30000000000000004 0.3333333333333333",
        "3333333333333333.0 -3333333333333335.0 -3333333333333335.0 0.0 -1.0 9.0 0.09999999999999995",
        "(3333333333333333.0, 1.0) (-4.0, -0.5) (-0.0, 0.0) (-4, 1)",
        "2.9999999 -1e-07 2.4999999 0.0 -0.0 1 2 -2",
        "3 1 -4 -2 1",
        "-4 2 3 -1 -2",
        "3.0 1.5 -4.0 -1.5 1.0",
        "-4.0 1.5 3.0 -1.5 -2.0",
        "384307168202282325 1 -384307168202282326 -2 164703072086692425",
    ];
    assert_eq!(out, want);
}

#[test]
fn whole_number_quotients_and_remainders_stay_whole() {
    let out = py(r#"def f(n, d):
    s = 0
    t = 0
    for i in range(-n, n):
        s += i // 7 + i % 7 + (i * 31 + 5) % d
        t += (i + d) // 3
    return s, t
print(f(1000, 97))
print(-9223372036854775807 // 3, (-9223372036854775807 - 1) % 7, 9223372036854775807 % -5)
"#);
    let want = ["(100885, 63667)", "-3074457345618258603 6 -3"];
    assert_eq!(out, want);
}

#[test]
fn sum_abs_min_and_rsplit_answer_as_python_does() {
    let out = py(r#"print(sum([0.1] * 10), sum([1, 2, 0.5]), sum([1e100, 1.0, -1e100]), sum([True, 2.5]))
print(abs(True), abs(False), min("hello"), max("hello"))
s = "  a b  c d  "
print(s.rsplit(None, 1), s.rsplit(None, 2), s.rsplit(), s.rsplit(maxsplit=1), "".rsplit(None, 1))
try:
    print("hello".index(1))
except TypeError:
    print("TypeError")
"#);
    let want = [
        "1.0 3.5 1.0 3.5",
        "1 0 e o",
        "['  a b  c', 'd'] ['  a b', 'c', 'd'] ['a', 'b', 'c', 'd'] ['  a b  c', 'd'] []",
        "TypeError",
    ];
    assert_eq!(out, want);
}
