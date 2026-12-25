//! Tests for docs/DESIGN_V131.md: an `except` line that names a kind takes the error it
//! took before, worked out in one step when the error's text starts with a kind's name.

use std::path::Path;

use crate::{source_for_path, AhsareInterpreter};

fn py(src: &str) -> Vec<String> {
    let src = source_for_path(Path::new("t.py"), src.to_string());
    match AhsareInterpreter::from_source(&src) {
        Ok(i) => i.logs,
        Err(e) => panic!("{e}\n{src}"),
    }
}

#[test]
fn handlers_take_the_kinds_python_takes() {
    let out = py(r#"class Mine(ValueError):
    pass
class Deeper(Mine):
    pass
s = 0
seen = []
for i in range(40):
    try:
        if i % 5 == 0:
            raise Deeper("deep %d" % i)
        if i % 7 == 0:
            x = [1, 2][i]
        if i % 11 == 0:
            x = {"a": 1}["k%d" % i]
        if i % 13 == 0:
            x = 1 // (i - i)
        s += i
    except Mine as e:
        seen.append(type(e).__name__ + " " + str(e))
    except LookupError as e:
        seen.append(type(e).__name__)
    except ArithmeticError:
        seen.append("arith")
print(s, len(seen))
print(seen[:9])
try:
    try:
        raise KeyError("q")
    except (ValueError, TypeError):
        print("wrong")
except Exception as e:
    print("outer", type(e).__name__, repr(e))
"#);
    assert_eq!(
        out,
        [
            "426 18",
            "['Deeper deep 0', 'Deeper deep 5', 'IndexError', 'Deeper deep 10', 'KeyError', 'arith', 'IndexError', 'Deeper deep 15', 'Deeper deep 20']",
            "outer KeyError KeyError('q')",
        ]
    );
}

#[test]
fn the_one_step_answer_agrees_with_the_written_one() {
    use crate::pyrt::catches;
    assert_eq!(catches("ValueError: x", "ValueError", ""), 1);
    assert_eq!(catches("KeyError: 'q'", "LookupError", ""), 1);
    assert_eq!(catches("KeyError: 'q'", "ValueError,TypeError", ""), 0);
    assert_eq!(
        catches("Deeper: d", "ValueError", "Mine>ValueError,Deeper>Mine"),
        1
    );
    assert_eq!(
        catches("Deeper: d", "TypeError", "Mine>ValueError,Deeper>Mine"),
        0
    );
    assert_eq!(catches("ZeroDivisionError: x", "ArithmeticError", ""), 1);
    assert_eq!(catches("SystemExit", "Exception", ""), 0);
    // Texts that do not start with a kind's name are left to the written lines.
    assert_eq!(catches("Division by zero", "ZeroDivisionError", ""), 2);
    assert_eq!(catches("List index 5 out of bounds", "IndexError", ""), 2);
    assert_eq!(catches("Ärger: x", "Exception", ""), 2);
}
