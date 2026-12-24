//! Tests for docs/DESIGN_V112.md: `m.setdefault(k, []).append(v)` grows the map's list in
//! place in one step, and `key in map` reads the map where it is; what every other case
//! prints is what the call prints.

use crate::aot_dyn_tests::{assert_same_run, native_toolchain_ready};

fn python(src: &str) -> String {
    format!("{src}{}\n", crate::lexer::PYTHON_RULES_LINE)
}

const GROUPS: &str = "def group(rows):
    out = {}
    for name, city in rows:
        out.setdefault(city, []).append(name)
    return out
by = {}
base = [0]
for i in range(9):
    by.setdefault('c' + str(i % 3), []).append(i)
    by.setdefault(i % 2, []).append(i)
    by.setdefault('k', base).append(i * 10)
print(by)
print(base, by['k'] is base)
alias = by
alias.setdefault('new', []).append('x')
print(len(by), 'new' in by, 'old' in by)
print(group([('a', 'x'), ('b', 'y'), ('c', 'x')]))
bad = {'a': 5}
try:
    bad.setdefault('a', []).append(1)
except AttributeError as e:
    print('AttributeError')
";

const GROUPS_OUT: &[&str] = &[
    "{'c0': [0, 3, 6], 0: [0, 2, 4, 6, 8], 'k': [0, 0, 10, 20, 30, 40, 50, 60, 70, 80], 'c1': [1, 4, 7], 1: [1, 3, 5, 7], 'c2': [2, 5, 8]}",
    "[0, 0, 10, 20, 30, 40, 50, 60, 70, 80] True",
    "7 True False",
    "{'x': ['a', 'c'], 'y': ['b']}",
    "AttributeError",
];

#[test]
fn groups_as_python_does() {
    let run = crate::run_source(&python(GROUPS));
    assert!(run.error.is_none(), "{:?}", run.error);
    assert_eq!(run.stdout, GROUPS_OUT);
}

#[cfg(all(feature = "jit", not(target_arch = "wasm32")))]
#[test]
fn machine_code_groups_as_the_interpreter_does() {
    let run = crate::stack::run_with_profile_stack(|| {
        crate::vmjit::eager(Some(1));
        let run = crate::run_source(&python(GROUPS));
        crate::vmjit::eager(None);
        run
    });
    assert!(run.error.is_none(), "{:?}", run.error);
    assert_eq!(run.stdout, GROUPS_OUT);
}

#[test]
fn built_programs_group_as_the_interpreter_does() {
    if native_toolchain_ready() {
        assert_same_run(&python(GROUPS));
    }
}
