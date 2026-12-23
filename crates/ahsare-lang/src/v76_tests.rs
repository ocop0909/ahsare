//! Tests for docs/DESIGN_V76.md: Python's format language (`format(x, spec)`, `f"{x:spec}"`,
//! `"%+.1f" % x`), base64, URL quoting and byte lengths in built programs, as the
//! interpreter has them.

use crate::aot_dyn_tests::{assert_same_run, native_toolchain_ready};

fn python(src: &str) -> String {
    format!("{src}{}\n", crate::lexer::PYTHON_RULES_LINE)
}

fn out(src: &str) -> Vec<String> {
    crate::run_source(src).stdout
}

const BUILT: &[&str] = &[
    // Groups, percent, signs, bases, fills and widths.
    "print(f\"{1234567:,} {0.256:.1%} {5:03d} {'x':^5}| {-5:+} {255:#x} {255:08b} {1234.5678:.3e}\")\nprint(f\"{1e10:,.0f} {0.5:%} {12345678.9:,} {3.0} {1e-7} {'hi':>5}{'hi':<5}|\")\nprint(format(2.675, '.2f'), format(0.125, '.2f'), format(2.5, '.0f'), format(-0.0, '+.1f'), format(1e300 * 1e300, '>6'))\n",
    // Ties go to the even neighbour of the exact value; `_` groups, `=` fills, `g` kinds.
    "for x in [0.5, 1.5, 2.5, 0.125, 0.375, 1.005, 99.995, 1e15 + 0.5, 4503599627370495.5]:\n    print(f\"{x:.0f} {x:.2f} {x:_.1f} {x:*=+14,.3f} {x:g} {x:.3} {x:G}\")\nprint(f\"{0.0001234:.2g} {123456789:.4g} {1e-5:g} {100000.0:g} {1000000.0:g}\")\n",
    // `%` formats with a sign, `e`, `o`, `#x`, `r`, and the errors Python's rules give.
    "print(\"%05d %-5s| %+.1f %x %e %o %#X %r\" % (42, \"ab\", 2.25, 255, 1234.5, 8, 255, \"q\"))\ntry:\n    print(\"%+d %d\" % (1,))\nexcept Exception as e:\n    print(\"E\", e)\ntry:\n    print(format(3, '.2d'))\nexcept Exception as e:\n    print(\"E\", e)\ntry:\n    print(format(\"t\", ',s'))\nexcept Exception as e:\n    print(\"E\", e)\n",
    // base64, URL quoting and bytes of a text.
    // A plain `f"{x:.2f}"` (no group, no sign): the exact value, ties to the even neighbour.
    "for x in [2.55, 2.675, 1.005, 0.125, -2.5, -0.001, 1e300, 123456789.125]:\n    print(f\"{x:.1f} {x:.2f} {x:.0f} {x:10.3f}|{x:<9.2f}|{x:08.1f}\", \"%.1f\" % x, \"{:.2f}\".format(x))\n",
    // Python's power of two Ints with a negative exponent is a Float.
    "for i in range(-3, 4):\n    for j in range(-3, 4):\n        try:\n            print(i, j, i ** j)\n        except Exception as e:\n            print(i, j, type(e).__name__, e)\n",
    "import base64, urllib.parse\nfor w in [\"\", \"a\", \"ab\", \"abc\", \"çğ ü/?&=\", \"~._-\"]:\n    print(base64.b64encode(w.encode()).decode(), base64.urlsafe_b64encode(w.encode()).decode(), urllib.parse.quote(w), urllib.parse.quote(w, safe=\"\"), len(w.encode()))\nprint(urllib.parse.unquote(\"%41%zz%4\"), urllib.parse.unquote(\"%c3%28x\"), urllib.parse.unquote(\"%E2%82\"))\n",
];

#[test]
fn built_programs_format_as_the_interpreter_does() {
    if !native_toolchain_ready() {
        return;
    }
    for src in BUILT {
        assert_same_run(&python(src));
    }
}

#[test]
fn the_interpreter_prints_what_python_prints() {
    assert_eq!(
        out(&python(BUILT[0])),
        [
            "1,234,567 25.6% 005   x  | -5 0xff 11111111 1.235e+03",
            "10,000,000,000 50.000000% 12,345,678.9 3.0 1e-07    hihi   |",
            "2.67 0.12 2 -0.0    inf",
        ]
    );
    assert_eq!(
        out(&python(BUILT[2])),
        [
            "00042 ab   | +2.2 ff 1.234500e+03 10 0XFF 'q'",
            "E not enough arguments for format string",
            "E Precision not allowed in integer format specifier",
            "E Unknown format code 's' for object of type 'str'",
        ]
    );
}

#[test]
fn f_strings_round_the_exact_value_as_python_does() {
    let lines = out(&python(BUILT[3]));
    assert_eq!(
        lines[0],
        "2.5 2.55 3      2.550|2.55     |000002.5 2.5 2.55"
    );
    assert_eq!(
        lines[1],
        "2.7 2.67 3      2.675|2.67     |000002.7 2.7 2.67"
    );
    assert_eq!(
        lines[2],
        "1.0 1.00 1      1.005|1.00     |000001.0 1.0 1.00"
    );
    // An Ahsare program keeps its own rule: places as `round` gives them.
    assert_eq!(out("x = 2.675\nprint(\"{x:.2f}\")\n"), ["2.68"]);
}

#[test]
fn a_negative_power_of_an_int_is_a_float_as_in_python() {
    let lines = out(&python(BUILT[4]));
    assert_eq!(lines[0], "-3 -3 -0.037037037037037035");
    assert_eq!(
        lines[21],
        "0 -3 ZeroDivisionError 0.0 cannot be raised to a negative power"
    );
    assert_eq!(lines[26], "0 2 0");
    assert_eq!(lines[44], "3 -1 0.3333333333333333");
    // An Ahsare program keeps its own rule.
    assert!(crate::run_source("print(2 ** -1)\n").stdout.is_empty());
}
