//! Tests for docs/DESIGN_V165.md: a generator that never ends, handed to a function of the
//! program that walks it with `for` loops it leaves and `next`.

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
fn endless_generators_handed_to_functions_answer_as_python_does() {
    let out = py(r#"from itertools import count
def primes():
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
def first_over(lim, g):
    for x in g:
        if x > lim:
            return x
def pair(g):
    a = next(g)
    return a, next(g, -1)
print(take(primes(), 8), take([5, 6, 7], 2), take("abc", 9), take(range(10), 3))
print(first_over(30, primes()), first_over(5, count(1, 2)), first_over(2, [1, 9]))
h = primes()
print(take(h, 3), take(h, 2), next(h))
print(pair(primes()), pair(iter([4])))
print([take(count(i), 2) for i in range(3)])
"#);
    let want = [
        "[2, 3, 5, 7, 11, 13, 17, 19] [5, 6] ['a', 'b', 'c'] [0, 1, 2]",
        "31 7 9",
        "[2, 3, 5] [7, 11] 13",
        "(2, 3) (4, -1)",
        "[[0, 1], [1, 2], [2, 3]]",
    ];
    assert_eq!(out, want);
}
