//! Tests for docs/DESIGN_V26.md: handlers that name kinds of error (`except ValueError as e:`
//! next to `except KeyError:`), `try` .. `else`, a bare `raise` in a handler, `raise .. from`,
//! and inner functions of one name in one function.

use super::*;

fn out(src: &str) -> Vec<String> {
    match AhsareInterpreter::from_source_keeping_output(src) {
        Ok(interp) => interp.logs().to_vec(),
        Err((e, logs)) => panic!("program failed: {e}\nafter output {logs:?}\n{src}"),
    }
}

fn fails(src: &str) -> String {
    match AhsareInterpreter::from_source_keeping_output(src) {
        Ok(interp) => panic!("program ran: {:?}\n{src}", interp.logs()),
        Err((e, _)) => e.to_string(),
    }
}

fn python(src: &str) -> String {
    format!("{src}{}\n", crate::lexer::PYTHON_RULES_LINE)
}

/// A whole program and what `python3` prints for it.
const KINDS: &str = r#"class Missing(Exception):
    pass

class Gone(Missing):
    pass

def parse(s):
    if s == "":
        raise ValueError("empty text")
    if s == "x":
        raise Gone("no x")
    return int(s)

for s in ["12", "", "x", "zz", "7"]:
    try:
        v = parse(s)
        print("ok", v)
    except ValueError as e:
        print("value", e)
    except Missing as e:
        print("missing", e)

def div(a, b):
    try:
        return a // b
    except ZeroDivisionError:
        print("zero")
        return 0
    except (TypeError, KeyError) as e:
        print("other", e)
        return -1

print(div(7, 2), div(1, 0))

d = {"a": 1}
try:
    print(d["b"])
except KeyError as e:
    print("key", e)
except Exception:
    print("never")

try:
    xs = [1]
    print(xs[5])
except LookupError as e:
    print("lookup", e)
else:
    print("no error")

try:
    print(1)
except IndexError:
    print("no")
else:
    print("else ran")

def again():
    try:
        raise KeyError("k")
    except KeyError:
        raise

try:
    again()
except KeyError as e:
    print("re-raised", e)

try:
    raise RuntimeError("boom") from None
except RuntimeError as err:
    print("cause dropped", err)
"#;

const KINDS_OUT: &[&str] = &[
    r#"ok 12"#,
    r#"value empty text"#,
    r#"missing no x"#,
    r#"value invalid literal for int() with base 10: 'zz'"#,
    r#"ok 7"#,
    r#"zero"#,
    r#"3 0"#,
    r#"key 'b'"#,
    r#"lookup list index out of range"#,
    r#"1"#,
    r#"else ran"#,
    r#"re-raised 'k'"#,
    r#"cause dropped boom"#,
];

#[test]
fn a_python_file_tells_kinds_of_error_apart() {
    assert_eq!(out(&python(KINDS)), KINDS_OUT);
}

#[test]
fn two_handlers_tell_kinds_apart_in_an_ahsare_file() {
    let src = "try:\n    x = [1][3]\nexcept ValueError:\n    print(\"value\")\nexcept IndexError as e:\n    print(\"index:\", e)\ntry:\n    raise ValueError(\"v\")\nexcept ValueError as e:\n    print(e)\n";
    assert_eq!(out(src), ["index: list index out of range", "v"]);
}

#[test]
fn one_handler_in_an_ahsare_file_still_takes_every_error() {
    let src = "try:\n    raise KeyError(\"k\")\nexcept ValueError as e:\n    print(\"took\", e)\n";
    assert_eq!(out(src), ["took k"]);
}

#[test]
fn an_error_no_handler_takes_goes_on() {
    let src = "try:\n    raise KeyError(\"k\")\nexcept ValueError:\n    print(\"value\")\nexcept IndexError:\n    print(\"index\")\n";
    assert!(fails(src).contains("KeyError: k"), "{}", fails(src));
}

#[test]
fn the_programs_own_kinds_have_parents() {
    let src = "class AppError(Exception):\n    pass\nclass NotFound(AppError):\n    pass\ntry:\n    raise NotFound(\"n\")\nexcept KeyError:\n    print(\"key\")\nexcept AppError as e:\n    print(\"app\", e)\n";
    assert_eq!(out(&python(src)), ["app n"]);
}

#[test]
fn inner_functions_of_one_name_stay_apart() {
    let src = "def make(k, w):\n    if k == 1:\n        def f():\n            return \"one \" + w\n        return f\n    def f():\n        return \"two \" + w\n    return f\nprint(make(1, \"a\")(), make(2, \"b\")())\n";
    assert_eq!(out(src), ["one a two b"]);
}
