//! Tests for docs/DESIGN_V186.md: a division by zero says what Python says, and `a // b`
//! of a divisor held in a name is answered in Rust.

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
fn divisions_by_zero_say_what_python_says() {
    let out = py(r#"s = "a"
n = 2
for f in [lambda: 1 / 0, lambda: 1 // 0, lambda: 1 % 0, lambda: 1.0 / 0, lambda: 1.0 // 0, lambda: 1.0 % 0, lambda: 5 // 0.0, lambda: 7 % 0.0, lambda: (10**20) // 0, lambda: (10**20) / 0, lambda: True // False, lambda: s // n, lambda: None // 1, lambda: ([1] % None)]:
    try:
        print(f())
    except (ZeroDivisionError, TypeError) as e:
        print(type(e).__name__, e)
d = 7
print(sum(i // d + (i - 5) // (d + i % 3) for i in range(100)), (-7) // 2, 7 // -2, 7.5 // 2, -(10**20) // 7, 10 // 2.5)
"#);
    let want = [
        r#"ZeroDivisionError division by zero"#,
        r#"ZeroDivisionError integer division or modulo by zero"#,
        r#"ZeroDivisionError integer modulo by zero"#,
        r#"ZeroDivisionError float division by zero"#,
        r#"ZeroDivisionError float floor division by zero"#,
        r#"ZeroDivisionError float modulo by zero"#,
        r#"ZeroDivisionError float floor division by zero"#,
        r#"ZeroDivisionError float modulo by zero"#,
        r#"ZeroDivisionError integer division or modulo by zero"#,
        r#"ZeroDivisionError division by zero"#,
        r#"ZeroDivisionError integer division or modulo by zero"#,
        r#"TypeError unsupported operand type(s) for //: 'str' and 'int'"#,
        r#"TypeError unsupported operand type(s) for //: 'NoneType' and 'int'"#,
        r#"TypeError unsupported operand type(s) for %: 'list' and 'NoneType'"#,
        r#"1188 -4 -4 3.0 -14285714285714285715 4.0"#,
    ];
    assert_eq!(out, want);
}

#[test]
fn an_ahsare_floor_division_keeps_its_words() {
    let src = "x = 0\nprint(7 // x)\n";
    let err = AhsareInterpreter::from_source(src)
        .err()
        .map(|e| e.to_string())
        .unwrap_or_default();
    assert!(err.contains("Division by zero"), "{err}");
}
