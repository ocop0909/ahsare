//! Tests for docs/DESIGN_V105.md: Python's format language and text methods with Python's
//! rules and errors, in the interpreter and in built programs.

use crate::aot_dyn_tests::{assert_same_run, native_toolchain_ready};

fn python(src: &str) -> String {
    format!("{src}{}\n", crate::lexer::PYTHON_RULES_LINE)
}

const SRC: &str = "cases = [(True, \"5\"), (True, \"\"), (True, \".2f\"), (-42, \"<08\"), (\"ab\", \"08\"), (0.0, \".1\"), (-0.0001, \"z.2f\"), (65, \"5c\"), (1, \",x\"), (1, \"+c\"), (\"a\", \"+\"), (\"a\", \" \"), (\"a\", \"=\"), (None, \"5\"), ([1], \">8\"), (1, \",_\"), (1, \"z\"), (1.5, \"#z\"), (1, \".2zd\")]\nfor v, s in cases:\n    try:\n        print(repr(format(v, s)))\n    except Exception as e:\n        print(type(e).__name__, e)\nfor f in [\"%g\", \"%.1f\"]:\n    print(f % 2.5)\n";

#[test]
fn formats_answer_and_refuse_as_python() {
    let out = crate::run_source(&python(SRC)).stdout;
    assert_eq!(
        out,
        [
            "'    1'",
            "'True'",
            "'1.00'",
            "'-4200000'",
            "'ab000000'",
            "'0e+00'",
            "'0.00'",
            "'    A'",
            "ValueError Cannot specify ',' with 'x'.",
            "ValueError Sign not allowed with integer format specifier 'c'",
            "ValueError Sign not allowed in string format specifier",
            "ValueError Space not allowed in string format specifier",
            "ValueError '=' alignment not allowed in string format specifier",
            "TypeError unsupported format string passed to NoneType.__format__",
            "TypeError unsupported format string passed to list.__format__",
            "ValueError Cannot specify both ',' and '_'.",
            "ValueError Negative zero coercion (z) not allowed in integer format specifier",
            "ValueError Unknown format code 'z' for object of type 'float'",
            "ValueError Invalid format specifier '.2zd' for object of type 'int'",
            "2.5",
            "2.5",
        ]
    );
}

#[test]
fn built_programs_format_as_the_interpreter_does() {
    if native_toolchain_ready() {
        assert_same_run(&python(SRC));
    }
}

const TEXTS: &str = "try:\n    print(repr(\"abc\".split(\"\")))\nexcept Exception as e:\n    print(type(e).__name__, e)\ntry:\n    print(repr(\"a b\".rsplit(\"\", 1)))\nexcept Exception as e:\n    print(type(e).__name__, e)\ntry:\n    print(repr(\"abc\".partition(\"\")))\nexcept Exception as e:\n    print(type(e).__name__, e)\ntry:\n    print(repr(\"abc\".rpartition(\"\")))\nexcept Exception as e:\n    print(type(e).__name__, e)\ntry:\n    print(repr(\"abc\".replace(\"\", \"-\")))\nexcept Exception as e:\n    print(type(e).__name__, e)\ntry:\n    print(repr(\"abc\".replace(\"\", \"-\", 2)))\nexcept Exception as e:\n    print(type(e).__name__, e)\ntry:\n    print(repr(\"ΣΑΣ\".title()))\nexcept Exception as e:\n    print(type(e).__name__, e)\ntry:\n    print(repr(\"ΣΑΣ ΣΑ\".swapcase()))\nexcept Exception as e:\n    print(type(e).__name__, e)\ntry:\n    print(repr(\"abcabc\".count(\"b\", 2)))\nexcept Exception as e:\n    print(type(e).__name__, e)\ntry:\n    print(repr(\"abcabc\".count(\"\", 1, -1)))\nexcept Exception as e:\n    print(type(e).__name__, e)\ntry:\n    print(repr(\"abc\".count(\"a\", 5)))\nexcept Exception as e:\n    print(type(e).__name__, e)\ntry:\n    print(repr(\"x\\ty\".expandtabs(0)))\nexcept Exception as e:\n    print(type(e).__name__, e)\ntry:\n    print(repr(\"name.py\".startswith((\"a\", \"n\"))))\nexcept Exception as e:\n    print(type(e).__name__, e)\ntry:\n    print(repr(\"name.py\".endswith((\".rs\", \".py\"))))\nexcept Exception as e:\n    print(type(e).__name__, e)\n";

#[test]
fn text_methods_answer_and_refuse_as_python() {
    let out = crate::run_source(&python(TEXTS)).stdout;
    assert_eq!(
        out,
        [
            "ValueError empty separator",
            "ValueError empty separator",
            "ValueError empty separator",
            "ValueError empty separator",
            "'-a-b-c-'",
            "'-a-bc'",
            "'Σας'",
            "'σας σα'",
            "1",
            "5",
            "0",
            "'xy'",
            "True",
            "True",
        ]
    );
    if native_toolchain_ready() {
        assert_same_run(&python(TEXTS));
    }
}
