//! Tests for docs/DESIGN_V196.md: `all(..)` and `any(..)` of a generator stop at the first
//! element that settles the answer, as Python's do.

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
fn all_and_any_of_a_generator_stop_early() {
    let out = py(r#"xs = [1, 2, 0, 3]
print(all(x for x in xs), all([x for x in xs]), any(x > 2 for x in xs), any(x > 5 for x in xs))
print(all(x for x in []), any(x for x in []), all(k for k in {"a": 1}), any(v for k, v in {"a": 0, "b": 2}.items()))
def boom(x):
    if x == 2:
        raise ValueError("no")
    return x < 2
print(all(boom(x) for x in [1, 3, 2]))
try:
    print(all([boom(x) for x in [1, 3, 2]]))
except ValueError as e:
    print("raised", e)
print(any(n % 7 == 0 for n in range(1, 10**6)))
print(all(s for s in ["a", "", "b"]), any([] for _ in range(3)), all(i < 5 for i in range(10) if i % 2))
"#);
    let want = [
        r#"False False True False"#,
        r#"True False True True"#,
        r#"False"#,
        r#"raised no"#,
        r#"True"#,
        r#"False False False"#,
    ];
    assert_eq!(out, want);
}

#[test]
fn a_generator_of_primes_tested_by_all() {
    let out = py(r#"def primes():
    found = []
    n = 2
    while True:
        if all(n % p for p in found if p * p <= n):
            found.append(n)
            yield n
        n += 1
def take(g, k):
    out = []
    for x in g:
        out.append(x)
        if len(out) == k:
            break
    return out
ps = take(primes(), 300)
print(ps[-1], sum(ps))
def all_mine(xs):
    return "mine"
print(any(x > 2 for x in [1, 5]), all(x for x in {"a": 1, "b": 0}.values()))
"#);
    let want = [
        r#"1987 271061"#,
        r#"True False"#,
    ];
    assert_eq!(out, want);
}

#[test]
fn a_program_s_own_all_is_left_alone() {
    let out = py(r#"def all(xs):
    return "mine"
print(all(x for x in [0, 1]), any(x for x in [0, 1]))
"#);
    let want = [
        r#"mine True"#,
    ];
    assert_eq!(out, want);
}
