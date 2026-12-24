//! Tests for docs/DESIGN_V115.md: `itertools.permutations` and `itertools.combinations`
//! made by the library itself (`perm`, `comb`), in the interpreter and in built programs,
//! with Python's order and Python's errors.

use std::path::Path;

use crate::aot_dyn_tests::{assert_same_run, native_toolchain_ready};
use crate::{source_for_path, AhsareInterpreter};

fn py_source(src: &str) -> String {
    source_for_path(Path::new("t.py"), src.to_string())
}

fn py(src: &str) -> Vec<String> {
    let src = py_source(src);
    match AhsareInterpreter::from_source(&src) {
        Ok(i) => i.logs,
        Err(e) => panic!("{e}\n{src}"),
    }
}

const PERMS: &str = r#"import itertools
print(list(itertools.permutations([1, 2, 3])))
print(list(itertools.permutations('abcd', 2))[:7], len(list(itertools.permutations('abcd', 2))))
print(list(itertools.permutations(range(3), 0)), list(itertools.permutations([], 0)), list(itertools.permutations([])))
print(list(itertools.permutations(range(2), 3)), list(itertools.permutations([5], 1)))
print(list(itertools.permutations({'b': 1, 'a': 2})), list(itertools.permutations((1, [2]), 2)))
n = 0
for p in itertools.permutations(range(6)):
    if p[0] < p[-1]:
        n += 1
print(n, list(itertools.permutations(range(5)))[77], list(itertools.permutations(range(5), True))[:3])
for bad in [-1, 1.5, "2"]:
    try:
        print(list(itertools.permutations([1, 2], bad)))
    except (ValueError, TypeError) as e:
        print(type(e).__name__)
"#;

const PERMS_OUT: &[&str] = &[
    r#"[(1, 2, 3), (1, 3, 2), (2, 1, 3), (2, 3, 1), (3, 1, 2), (3, 2, 1)]"#,
    r#"[('a', 'b'), ('a', 'c'), ('a', 'd'), ('b', 'a'), ('b', 'c'), ('b', 'd'), ('c', 'a')] 12"#,
    r#"[()] [()] [()]"#,
    r#"[] [(5,)]"#,
    r#"[('b', 'a'), ('a', 'b')] [(1, [2]), ([2], 1)]"#,
    r#"360 (3, 0, 4, 2, 1) [(0,), (1,), (2,)]"#,
    r#"ValueError"#,
    r#"TypeError"#,
    r#"TypeError"#,
];

const COMBS: &str = r#"import itertools
print(list(itertools.combinations([1, 2, 3, 4], 2)))
print(list(itertools.combinations('abcde', 3))[:6], len(list(itertools.combinations('abcde', 3))))
print(list(itertools.combinations(range(3), 0)), list(itertools.combinations([], 0)), list(itertools.combinations([], 1)))
print(list(itertools.combinations(range(2), 3)), list(itertools.combinations([5], 1)), list(itertools.combinations(range(4), 4)))
print(list(itertools.combinations({'b': 1, 'a': 2}, 1)), list(itertools.combinations((1, [2], 'x'), True)))
n = 0
for c in itertools.combinations(range(20), 4):
    if sum(c) % 7 == 0:
        n += 1
print(n)
for bad in [-1, 1.5, "2", None]:
    try:
        print(list(itertools.combinations([1, 2], bad)))
    except (ValueError, TypeError) as e:
        print(type(e).__name__)
"#;

const COMBS_OUT: &[&str] = &[
    r#"[(1, 2), (1, 3), (1, 4), (2, 3), (2, 4), (3, 4)]"#,
    r#"[('a', 'b', 'c'), ('a', 'b', 'd'), ('a', 'b', 'e'), ('a', 'c', 'd'), ('a', 'c', 'e'), ('a', 'd', 'e')] 10"#,
    r#"[()] [()] []"#,
    r#"[] [(5,)] [(0, 1, 2, 3)]"#,
    r#"[('b',), ('a',)] [(1,), ([2],), ('x',)]"#,
    r#"692"#,
    r#"ValueError"#,
    r#"TypeError"#,
    r#"TypeError"#,
    r#"TypeError"#,
];

#[test]
fn permutations_and_their_errors_are_pythons() {
    assert_eq!(py(PERMS), PERMS_OUT);
}

#[test]
fn combinations_and_their_errors_are_pythons() {
    assert_eq!(py(COMBS), COMBS_OUT);
}

#[test]
fn built_programs_permute_and_choose_as_the_interpreter_does() {
    if native_toolchain_ready() {
        assert_same_run(&py_source(PERMS));
        assert_same_run(&py_source(COMBS));
    }
}
