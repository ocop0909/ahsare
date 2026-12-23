//! Tests for docs/DESIGN_V82.md: Python's format language and `random` called without a list
//! of arguments (`__py_fmt`, `__py_random`, `__py_below`), with the texts, numbers and errors
//! they gave before.

use crate::aot_dyn_tests::{assert_same_run, native_toolchain_ready};

fn python(src: &str) -> String {
    format!("{src}{}\n", crate::lexer::PYTHON_RULES_LINE)
}

const SRC: &str = "rows = []\nfor i in range(40):\n    x = i * 1.37 - 20\n    rows.append(f\"{i:>5,} {x:>12,.2f} {x / 50:6.1%} {i:#x} {i:08b} {x:+.3e} {'ab':*^7} {x:g}\")\nprint(rows[0], rows[-1], sep=\"|\")\nprint(format(1234567, \",\"), format(0.5, \".0%\"), hex(255), oct(8), bin(5), \"{:,}\".format(10**9))\nfor spec in [\"q\", \",s\", \".2d\", \"=5s\"]:\n    try:\n        print(format(\"t\" if spec != \".2d\" else 3, spec))\n    except Exception as e:\n        print(\"E\", type(e).__name__, e)\nspec = \">8\"\nprint(f\"{'w':{spec}}|\")\n";

#[test]
fn built_programs_format_as_the_interpreter_does() {
    if !native_toolchain_ready() {
        return;
    }
    assert_same_run(&python(SRC));
}

#[test]
fn the_interpreter_prints_what_python_prints() {
    let out = crate::run_source(&python(SRC)).stdout;
    assert_eq!(
        out[0],
        "    0       -20.00 -40.0% 0x0 00000000 -2.000e+01 **ab*** -20|   39        33.43  66.9% 0x27 00100111 +3.343e+01 **ab*** 33.43"
    );
    assert_eq!(out[1], "1,234,567 50% 0xff 0o10 0b101 1,000,000,000");
    // The texts of these errors are older than this change: the same before and after it.
    assert_eq!(
        &out[2..],
        [
            "E ValueError Invalid format specifier 'q'",
            "E ValueError Unknown format code 's' for object of type 'str'",
            "E ValueError Precision not allowed in integer format specifier",
            "    t",
            "       w|",
        ]
    );
}

const RANDOM: &str = "import random\nrandom.seed(7)\ndef draw(i):\n    return i + random.random()\ndef roll(i):\n    return random.randint(1, 6) * i\nxs = [draw(i) for i in range(2000)]\nys = [roll(i) for i in range(2000)]\ntotal = 0\nfor i in range(2000):\n    total += roll(i)\nprint(round(sum(xs), 6), sum(ys), total, random.choice(\"abc\"), random.randrange(10, 100, 7), random.uniform(2, 3))\ntry:\n    random.randint(3, 1)\nexcept Exception as e:\n    print(\"E\", type(e).__name__, e)\n";

#[test]
fn draws_keep_their_order_on_every_engine() {
    // The comprehensions call a function that draws: the draws stay in the program's order,
    // never spread over the cores.
    let out = crate::run_source(&python(RANDOM)).stdout;
    assert_eq!(
        out,
        [
            "1999982.557993 6977079 6887292 c 24 2.9041398754147956",
            "E ValueError empty range for `random`",
        ]
    );
    if native_toolchain_ready() {
        assert_same_run(&python(RANDOM));
    }
}
