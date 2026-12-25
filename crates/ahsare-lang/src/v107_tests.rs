//! Tests for docs/DESIGN_V107.md: maps made from comprehensions, pairs and `zip` in one step,
//! in the interpreter, in machine code and in built programs.

use crate::aot_dyn_tests::{assert_same_run, native_toolchain_ready};

fn python(src: &str) -> String {
    format!("{src}{}\n", crate::lexer::PYTHON_RULES_LINE)
}

const SRC: &str = "words = ['b', 'a', 'c', 'b', 'dd']\nd = {w: i for i, w in enumerate(words)}\nprint(d)\nprint({k: v * 2 for k, v in d.items() if v != 1})\nprint({v: k for k, v in d.items()})\nprint([k + str(v) for k, v in d.items()])\nprint({x % 3: x for x in range(10)})\nprint({(x, x % 2): str(x) for x in [3, 1, 3]})\nprint(dict(zip(words, range(3))), dict(zip(range(3), 'xyzw')))\nprint(dict([('p', 1), ('q', 2), ('p', 3)]), dict([[1, 'a'], [2, 'b']]), dict(d) == d)\nprint({k: v for k, v in [(1, 2), [3, 4]]}, {k: v for k, v in {}.items()})\ndef inv(m):\n    return {v: k for k, v in m.items()}\nprint(inv({'a': 1, 'b': 2}), inv({}))\nm = {}\nfor i in range(2000):\n    m[i] = i\nfor i in range(0, 2000, 3):\n    del m[i]\nfor i in range(2000, 2600):\n    m[str(i)] = i\nprint(len(m), all(i in m for i in range(1, 2000, 3)), 0 in m, '2599' in m, m['2300'])\nbig = {str(i): i for i in range(5000)}\nprint(len(big), big['4999'], sum({k: v for k, v in big.items() if v % 2}.values()))\nprint(len(dict(zip(range(4000), range(4000)))))\n";

const OUT: &[&str] = &[
    "{'b': 3, 'a': 1, 'c': 2, 'dd': 4}",
    "{'b': 6, 'c': 4, 'dd': 8}",
    "{3: 'b', 1: 'a', 2: 'c', 4: 'dd'}",
    "['b3', 'a1', 'c2', 'dd4']",
    "{0: 9, 1: 7, 2: 8}",
    "{(3, 1): '3', (1, 1): '1'}",
    "{'b': 0, 'a': 1, 'c': 2} {0: 'x', 1: 'y', 2: 'z'}",
    "{'p': 3, 'q': 2} {1: 'a', 2: 'b'} True",
    "{1: 2, 3: 4} {}",
    "{1: 'a', 2: 'b'} {}",
    "1933 True False True 2300",
    "5000 4999 6250000",
    "4000",
];

#[test]
fn maps_are_made_as_python_makes_them() {
    let run = crate::run_source(&python(SRC));
    assert!(run.error.is_none(), "{:?}", run.error);
    assert_eq!(run.stdout, OUT);
}

/// Every loop and call asks for machine code at its first pass, comprehensions included, on
/// a thread with the command-line tool's stack.
#[cfg(all(feature = "jit", not(target_arch = "wasm32")))]
#[test]
fn machine_code_makes_them_as_the_interpreter_does() {
    let (run, made) = crate::stack::run_with_profile_stack(|| {
        crate::vmjit::eager(Some(1));
        let before = crate::vmjit::made();
        let run = crate::run_source(&python(SRC));
        crate::vmjit::eager(None);
        (run, crate::vmjit::made() - before)
    });
    assert!(made > 0, "no list got machine code");
    assert!(run.error.is_none(), "{:?}", run.error);
    assert_eq!(run.stdout, OUT);
}

#[test]
fn pairs_that_cannot_be_split_are_refused_as_before() {
    for (src, want) in [
        (
            "r = {k: v for k, v in [(1, 2), (3, 4, 5)]}\n",
            "Cannot unpack a list of 3 element(s) into 2 names",
        ),
        // A text of two characters is split as Python splits it (docs/DESIGN_V144.md); one
        // of three is not.
        (
            "r = [k for k, v in ['ab', 'cde']]\n",
            "too many values to unpack (expected 2)",
        ),
        (
            "r = {k: v for k, v in 5}\n",
            "Cannot iterate over a Int value",
        ),
    ] {
        let run = crate::run_source(&python(src));
        let error = run.error.map(|e| e.to_string()).unwrap_or_default();
        assert!(error.contains(want), "{src}: {error}");
    }
}

#[test]
fn built_programs_make_them_as_the_interpreter_does() {
    if native_toolchain_ready() {
        assert_same_run(&python(SRC));
    }
}
