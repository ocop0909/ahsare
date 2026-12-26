//! Tests for docs/DESIGN_V178.md: `strip`, `lstrip` and `rstrip` answered in Rust, with
//! Python's whitespace and Python's errors.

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
fn texts_and_bytes_are_stripped_as_python_strips_them() {
    let out = py(
        r#"rows = ["  apple, 3.\n", "\tpear;\x0b", "\u3000plum\x1c", "", "...", "x"]
print([r.strip() for r in rows])
rows2 = [r for r in rows if "plum" not in r]
print([r.strip(" .,;\n") for r in rows2], [r.lstrip(" \t") for r in rows2], [r.rstrip(".,\n") for r in rows2])
print(list(map(str.strip, ["  a ", "b\x1f"])), "é😀aé".strip("é😀"), "ab".strip(""), "ab".strip(None))
print(b" x\n".strip(), b"xax".strip(b"x"), b"x\n".rstrip(), b"xay".lstrip(b"x"))
for bad in [lambda: (5).strip(), lambda: "ab".strip(5), lambda: b"ab".strip("a")]:
    try:
        bad()
    except (AttributeError, TypeError) as e:
        print(type(e).__name__, e)
"#,
    );
    let want = [
        r#"['apple, 3.', 'pear;', 'plum', '', '...', 'x']"#,
        r#"['apple, 3', '\tpear;\x0b', '', '', 'x'] ['apple, 3.\n', 'pear;\x0b', '', '...', 'x'] ['  apple, 3', '\tpear;\x0b', '', '', 'x']"#,
        r#"['a', 'b'] a ab ab"#,
        r#"b'x' b'a' b'x' b'ay'"#,
        r#"AttributeError 'int' object has no attribute 'strip'"#,
        r#"TypeError strip arg must be None or str"#,
        r#"TypeError a bytes-like object is required, not 'str'"#,
    ];
    assert_eq!(out, want);
}
