//! Tests for docs/DESIGN_V84.md: by Python's rules a line that is only a value shows
//! nothing, on both engines; an Ahsare program keeps showing it.

use crate::aot_dyn_tests::{assert_same_run, native_toolchain_ready};

fn python(src: &str) -> String {
    format!("{src}{}\n", crate::lexer::PYTHON_RULES_LINE)
}

const SRC: &str = "xs = [1, 2, 3]\nxs.pop()\nd = {\"a\": 1}\nd.get(\"a\")\n5 + 5\nlen(xs)\nNone\n\"a string as a comment\"\ndef f():\n    \"\"\"A docstring.\"\"\"\n    \"another\"\n    return 4\nf()\nm = 1\nprint(\"a\") if m else print(\"b\")\nprint(\"c\") if 0 else None\nxs\nprint(\"end\", xs, f())\n";

#[test]
fn a_line_that_is_only_a_value_shows_nothing() {
    let out = crate::run_source(&python(SRC)).stdout;
    assert_eq!(out, ["a", "end [1, 2] 4"]);
    if native_toolchain_ready() {
        assert_same_run(&python(SRC));
    }
}

#[test]
fn an_ahsare_program_still_shows_its_value_lines() {
    let out = crate::run_source("xs = [1, 2]\nlen(xs)\n5 + 5\n").stdout;
    assert_eq!(out, ["2", "10"]);
}
