//! Tests for docs/DESIGN_V85.md: Python's `%` formatting written out in Rust and in the
//! runtime of built programs, with every flag, width, place, `*`, `%(name)s` and Python's
//! errors, also when the format is held in a name.

use crate::aot_dyn_tests::{assert_same_run, native_toolchain_ready};

fn python(src: &str) -> String {
    format!("{src}{}\n", crate::lexer::PYTHON_RULES_LINE)
}

const SRC: &str = "import math\nROW = \"%-8s|%5d|%8.2f|%x\"\nrec = (\"ab\", -42, 3.14159, 255)\nprint(ROW % rec)\nprint(\"%s has %d items (%.1f%%)\" % (\"cart\", 3, 37.5))\nprint(\"%05d %+d % d %-6d| %.3d %#o %#X %c%c\" % (42, 7, 7, 7, 5, 8, 255, 65, \"z\"))\nprint(\"%e %G %#.0f %10.3e %-10.1f|\" % (12345.678, 1e-7, 2.0, -0.000123, 9.95))\nprint(\"%r %a %s %.2s %5s %-5s|\" % (\"it's\", \"é\", [1, (2,)], \"hello\", \"x\", None))\nprint(\"%(name)s is %(age)d\" % {\"name\": \"Ada\", \"age\": 36}, \"%*d|%-*d|%.*f\" % (5, 1, 4, 2, 3, math.pi))\nprint(\"%d %i %u\" % (3.99, -2.5, True), \"%s\" % [1, 2], \"%s\" % {\"k\": 1}, \"%s\" % ((1, 2),))\nfor f, a in [(\"%d\", \"x\"), (\"%s %s\", (1,)), (\"%s\", (1, 2)), (\"%q\", (1,)), (\"%(a)s\", {}), (\"%(a)s\", (1,)), (\"%c\", 1114112), (\"%x\", 2.5), (\"%f\", \"t\"), (\"%d\", math.inf), (\"%\", ())]:\n    try:\n        print(f % a)\n    except Exception as e:\n        print(type(e).__name__, e)\n";

#[test]
fn the_interpreter_prints_what_python_prints() {
    let out = crate::run_source(&python(SRC)).stdout;
    assert_eq!(
        out,
        [
            "ab      |  -42|    3.14|ff",
            "cart has 3 items (37.5%)",
            "00042 +7  7 7     | 005 0o10 0XFF Az",
            "1.234568e+04 1E-07 2. -1.230e-04 9.9       |",
            "\"it's\" '\\xe9' [1, (2,)] he     x None |",
            "Ada is 36     1|2   |3.142",
            "3 -2 1 [1, 2] {'k': 1} (1, 2)",
            "TypeError %d format: a real number is required, not str",
            "TypeError not enough arguments for format string",
            "TypeError not all arguments converted during string formatting",
            "ValueError unsupported format character 'q' (0x71) at index 1",
            "KeyError 'a'",
            "TypeError format requires a mapping",
            "OverflowError %c arg not in range(0x110000)",
            "TypeError %x format: an integer is required, not float",
            "TypeError must be real number, not str",
            "OverflowError cannot convert float infinity to integer",
            "ValueError incomplete format",
        ]
    );
}

#[test]
fn built_programs_print_as_the_interpreter_does() {
    if !native_toolchain_ready() {
        return;
    }
    assert_same_run(&python(SRC));
}

#[test]
fn a_number_with_a_name_on_the_left_is_still_a_remainder() {
    let out = crate::run_source(&python("a = -7\nb = 3\nprint(a % b, 7.5 % -2, -7 % 3)\n")).stdout;
    assert_eq!(out, ["2 -0.5 2"]);
}
