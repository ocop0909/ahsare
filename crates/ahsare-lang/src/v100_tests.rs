//! Tests for docs/DESIGN_V100.md: Python's list and dict methods with Python's rules and
//! errors, in the interpreter and in built programs.

use crate::aot_dyn_tests::{assert_same_run, native_toolchain_ready};

fn python(src: &str) -> String {
    format!("{src}{}\n", crate::lexer::PYTHON_RULES_LINE)
}

const SRC: &str = "L = [3, 1, 2, 1]\nprint(L.index(1, 2), L.index(1, -3, 4))\ntry:\n    L.index(1, 0, 1)\nexcept ValueError as e:\n    print(\"ValueError\", e)\nB = [True, False, 1, 0]\nprint(sorted(B), sorted(B, reverse=True), min(B), max(B))\nD = {(1, 2): 3}\nD = {1: \"x\", 2: \"y\"}\nprint(D.pop(1), D)\nfor k in [None, (1, 2)]:\n    try:\n        D[k]\n    except KeyError as e:\n        print(\"KeyError\", e)\nE = [1, 2, 3]\nfor i in [5, -9]:\n    for what in [\"set\", \"del\", \"pop\"]:\n        try:\n            if what == \"set\":\n                E[i] = 0\n            elif what == \"del\":\n                del E[i]\n            else:\n                E.pop(i)\n        except IndexError as e:\n            print(\"IndexError\", e)\ntry:\n    [].pop()\nexcept IndexError as e:\n    print(\"IndexError\", e)\ntry:\n    min([])\nexcept ValueError as e:\n    print(\"ValueError\", e)\ntry:\n    E.remove(9)\nexcept ValueError as e:\n    print(\"ValueError\", e)\ntry:\n    {}.popitem()\nexcept KeyError as e:\n    print(\"KeyError\", e)\nS = list(range(8))\nS[2:5] = \"ab\"\nprint(S)\nS[::3] = [7, 8, 9]\nprint(S)\ntry:\n    S[::2] = [1]\nexcept ValueError as e:\n    print(\"ValueError\", e)\n";

#[test]
fn lists_and_maps_answer_and_refuse_as_python() {
    let out = crate::run_source(&python(SRC)).stdout;
    assert_eq!(
        out,
        [
            "3 1",
            "ValueError 1 is not in list",
            "[False, 0, True, 1] [True, 1, False, 0] False True",
            "x {2: 'y'}",
            "KeyError None",
            "KeyError (1, 2)",
            "IndexError list assignment index out of range",
            "IndexError list assignment index out of range",
            "IndexError pop index out of range",
            "IndexError list assignment index out of range",
            "IndexError list assignment index out of range",
            "IndexError pop index out of range",
            "IndexError pop from empty list",
            "ValueError min() iterable argument is empty",
            "ValueError list.remove(x): x not in list",
            "KeyError 'popitem(): dictionary is empty'",
            "[0, 1, 'a', 'b', 5, 6, 7]",
            "[7, 1, 'a', 8, 5, 6, 9]",
            "ValueError attempt to assign sequence of size 1 to extended slice of size 4",
        ]
    );
}

#[test]
fn built_programs_answer_as_the_interpreter_does() {
    if native_toolchain_ready() {
        assert_same_run(&python(SRC));
    }
}
