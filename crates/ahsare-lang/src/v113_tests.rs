//! Tests for docs/DESIGN_V113.md: `itertools.permutations` takes Python's own steps, keys
//! that are rows of whole numbers are sorted as rows, and small values come from an
//! allocator made for them (the allocator is the command's; these tests run the library).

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
n = 0
for p in itertools.permutations(range(6)):
    if p[0] < p[-1]:
        n += 1
print(n, list(itertools.permutations(range(5)))[77])
"#;

const PERMS_OUT: &[&str] = &[
    r#"[(1, 2, 3), (1, 3, 2), (2, 1, 3), (2, 3, 1), (3, 1, 2), (3, 2, 1)]"#,
    r#"[('a', 'b'), ('a', 'c'), ('a', 'd'), ('b', 'a'), ('b', 'c'), ('b', 'd'), ('c', 'a')] 12"#,
    r#"[()] [()] [()]"#,
    r#"[] [(5,)]"#,
    r#"360 (3, 0, 4, 2, 1)"#,
];

const KEYS: &str = r#"pts = [[i % 4, i // 4] for i in range(12)]
pts.sort(key=lambda p: (p[1], -p[0]))
print(pts)
print(sorted([(3, 1), (1, 2, 0), (1, 2), (0, 9)], key=lambda t: t))
print(sorted(['bb', 'a', 'ccc', 'dd'], key=lambda s: (len(s), s)))
print(sorted([(1, 2.5), (1, 2), (0, 7)], key=lambda t: (t[0], t[1])))
print(max([(2, 3), (2, 9), (1, 99)], key=lambda t: (t[0], t[1])), min([[1, 2], [1, 1], [0, 5, 1]], key=lambda t: t))
print(sorted([[2, 1], [1, 5], [2, 0], [1, 5, 0]]))
"#;

const KEYS_OUT: &[&str] = &[
    r#"[[3, 0], [2, 0], [1, 0], [0, 0], [3, 1], [2, 1], [1, 1], [0, 1], [3, 2], [2, 2], [1, 2], [0, 2]]"#,
    r#"[(0, 9), (1, 2), (1, 2, 0), (3, 1)]"#,
    r#"['a', 'bb', 'dd', 'ccc']"#,
    r#"[(0, 7), (1, 2), (1, 2.5)]"#,
    r#"(2, 9) [0, 5, 1]"#,
    r#"[[1, 5], [1, 5, 0], [2, 0], [2, 1]]"#,
];

#[test]
fn permutations_come_in_pythons_order() {
    assert_eq!(py(PERMS), PERMS_OUT);
}

#[test]
fn rows_of_whole_numbers_sort_as_rows() {
    assert_eq!(py(KEYS), KEYS_OUT);
}

#[test]
fn built_programs_permute_and_sort_as_the_interpreter_does() {
    if native_toolchain_ready() {
        assert_same_run(&py_source(PERMS));
        assert_same_run(&py_source(KEYS));
    }
}
