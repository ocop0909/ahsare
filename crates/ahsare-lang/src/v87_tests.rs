//! Tests for docs/DESIGN_V87.md: `pow(base, exponent, modulus)`, exact for every Int, with a
//! negative exponent's inverse and Python's errors, in the interpreter and in built programs.

use crate::aot_dyn_tests::{assert_same_run, native_toolchain_ready};

fn python(src: &str) -> String {
    format!("{src}{}\n", crate::lexer::PYTHON_RULES_LINE)
}

const SRC: &str = "print(pow(3, 200, 10**9 + 7), pow(2, -1, 7), pow(-3, 5, 7), pow(3, 5, -7), pow(0, 0, 5), pow(5, 0, 1))\nprint(pow(10**18, 10**18, 10**18 + 9), pow(2, 9223372036854775807, 9223372036854775807), pow(True, 5, 3))\nM = 2**61 - 1\nh = 1707953047178206835\ninv = pow(h, M - 2, M)\nprint(inv, pow(h, -1, M) == inv)\nfor k in range(3):\n    try:\n        if k == 0:\n            print(pow(2, 10, 0))\n        elif k == 1:\n            print(pow(4, -1, 6))\n        else:\n            print(pow(2.0, 3, 5))\n    except Exception as e:\n        print(type(e).__name__, e)\n";

#[test]
fn the_interpreter_works_out_pow_as_python_does() {
    let out = crate::run_source(&python(SRC)).stdout;
    assert_eq!(
        out,
        [
            "136318165 4 2 -2 1 0",
            "732851057343020396 128 1",
            "1452699107953594723 True",
            "ValueError pow() 3rd argument cannot be 0",
            "ValueError base is not invertible for the given modulus",
            "TypeError pow() 3rd argument not allowed unless all arguments are integers",
        ]
    );
}

#[test]
fn built_programs_work_out_pow_as_the_interpreter_does() {
    if !native_toolchain_ready() {
        return;
    }
    assert_same_run(&python(SRC));
}

#[test]
fn an_ahsare_program_has_it_too() {
    let out = crate::run_source("print(pow(3, 200, 1000000007), pow(2, -1, 7))\n").stdout;
    assert_eq!(out, ["136318165 4"]);
}
