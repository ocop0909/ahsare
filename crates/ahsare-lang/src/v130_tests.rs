//! Tests for docs/DESIGN_V130.md: a whole-number key hashes as its number, so a map is
//! searched with a whole number and gives the number back from its hash, with no digits
//! written or read. Nothing a program sees changes.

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
fn maps_and_sets_of_whole_numbers_give_what_python_gives() {
    let out = py(r#"d = {}
for i in range(-300, 300):
    d[i * 37 % 101] = d.get(i * 37 % 101, 0) + 1
d[True] = "t"; d[2.0] = "two"; d[2 ** 62] = "big"; d[-2 ** 63] = "min"
print(len(d), d[1], d[2], d[2 ** 62], -2 ** 63 in d, 3 in d, 1000 in d)
print(list(d.items())[:5])
m = {i: str(i) for i in range(0, 5000, 7)}
print(len(m), m[4998 - 4998 % 7], sum(1 for k in range(5000) if k in m))
del m[7]; m.pop(14)
print(len(m), 7 in m, 14 in m, m.get(21))
s = set(range(-20, 20, 3)) | {2 ** 62, -1}
print(sorted(s), max(s), min(s), -2 in s)
memo = {}
def fib(n):
    if n < 2: return n
    if n in memo: return memo[n]
    memo[n] = fib(n - 1) + fib(n - 2)
    return memo[n]
print(fib(50), len(memo))
memo.clear(); print(fib(30), len(memo))
"#);
    assert_eq!(
        out,
        [
            "103 t two big True True False",
            "[(10, 6), (47, 6), (84, 6), (20, 6), (57, 6)]",
            "715 4998 715",
            "713 False False 21",
            "[-20, -17, -14, -11, -8, -5, -2, -1, 1, 4, 7, 10, 13, 16, 19, 4611686018427387904] 4611686018427387904 -20 True",
            "12586269025 49",
            "832040 29",
        ]
    );
}
