//! Tests for docs/DESIGN_V86.md: Python's `round`, a half to the even neighbour, a Float
//! rounded by its exact value, places below 0, in the interpreter and in built programs.

use crate::aot_dyn_tests::{assert_same_run, native_toolchain_ready};

fn python(src: &str) -> String {
    format!("{src}{}\n", crate::lexer::PYTHON_RULES_LINE)
}

const SRC: &str = "import math\nprint(round(2.5), round(3.5), round(-2.5), round(0.5), round(-0.5), round(1.5), round(7), round(True))\nprint(round(2.675, 2), round(1.005, 2), round(0.125, 2), round(0.375, 2), round(2.5, 0), round(-0.4, 0), round(9.95, 1))\nprint(round(1234.5, -1), round(1250.0, -2), round(-1250.0, -2), round(5.0, -1), round(15, -1), round(25, -1), round(-15, -1), round(150, -2))\nprint(round(0.1 + 0.2, 10), round(math.pi, 20), round(1e300, 2), round(2.5, None), round(123.456, True))\nfor k in range(4):\n    try:\n        if k == 0:\n            print(round(math.nan))\n        elif k == 1:\n            print(round(math.inf))\n        elif k == 2:\n            print(round(\"x\"))\n        else:\n            print(round(2.5, 1.5))\n    except Exception as e:\n        print(type(e).__name__, e)\n";

#[test]
fn the_interpreter_rounds_as_python_does() {
    let out = crate::run_source(&python(SRC)).stdout;
    assert_eq!(
        out,
        [
            "2 4 -2 0 0 2 7 1",
            "2.67 1.0 0.12 0.38 2.0 -0.0 9.9",
            "1230.0 1200.0 -1200.0 0.0 20 20 -20 200",
            "0.3 3.141592653589793 1e+300 2 123.5",
            "ValueError cannot convert float NaN to integer",
            "OverflowError cannot convert float infinity to integer",
            "TypeError type str doesn't define __round__ method",
            "TypeError 'float' object cannot be interpreted as an integer",
        ]
    );
}

#[test]
fn built_programs_round_as_the_interpreter_does() {
    if !native_toolchain_ready() {
        return;
    }
    assert_same_run(&python(SRC));
}

#[test]
fn ahsare_keeps_its_own_round() {
    let out = crate::run_source("print(round(2.5), round(-2.5), round(2.675, 2))\n").stdout;
    assert_eq!(out, ["3 -3 2.68"]);
}
