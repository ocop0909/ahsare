//! Tests for docs/DESIGN_V181.md: `title`, `swapcase`, `capitalize`, `istitle`, `zfill`,
//! `center`, `ljust` and `rjust` answered in Rust, as Python answers them.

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
fn texts_change_case_and_width_as_python_changes_them() {
    let out = py(
        r#"print("hello wORLD 3rd-place o'neil".title(), "ǆungla ßtraße ﬁnal".title(), "ΣΑΣ ΟΔΟΣ".title())
print("Hello World".swapcase(), "ΑΣ ǅ ß".swapcase(), "abc".capitalize(), "ßIG ΣΑΣ".capitalize())
print("Hello World".istitle(), "Y Ǆ".istitle(), "ʰaa".istitle(), "".istitle(), "1A".istitle())
print("42".zfill(5), "-42".zfill(5), "+x".zfill(4), "abc".zfill(2), "7".zfill(True))
print(repr("ab".center(7, "*")), repr("ab".center(6)), repr("abc".center(6)), repr("é".ljust(3, "ü")), repr("x".rjust(4)))
print(b"ab cd".title(), b"aB".swapcase(), b"-7".zfill(4), b"a".center(5), bytearray(b"q").ljust(3, b"-"))
try:
    print('a'.center(4, 'ab'))
except Exception as x:
    print(type(x).__name__, x)
try:
    print('a'.zfill(2.0))
except Exception as x:
    print(type(x).__name__, x)
try:
    print('a'.ljust(3, 5))
except Exception as x:
    print(type(x).__name__, x)
try:
    print(b'a'.rjust(3, '-'))
except Exception as x:
    print(type(x).__name__, x)
try:
    print((5).zfill(3))
except Exception as x:
    print(type(x).__name__, x)
try:
    print(None.title())
except Exception as x:
    print(type(x).__name__, x)
"#,
    );
    let want = [
        r#"Hello World 3Rd-Place O'Neil ǅungla Sstraße Final Σας Οδος"#,
        r#"hELLO wORLD ας ǅ SS Abc Ssig σας"#,
        r#"True True False False True"#,
        r#"00042 -0042 +00x abc 7"#,
        r#"'***ab**' '  ab  ' ' abc  ' 'éüü' '   x'"#,
        r#"b'Ab Cd' b'Ab' b'-007' b'  a  ' bytearray(b'q--')"#,
        r#"TypeError The fill character must be exactly one character long"#,
        r#"TypeError 'float' object cannot be interpreted as an integer"#,
        r#"TypeError The fill character must be a unicode character, not int"#,
        r#"TypeError rjust() argument 2 must be a byte string of length 1, not str"#,
        r#"AttributeError 'int' object has no attribute 'zfill'"#,
        r#"AttributeError 'NoneType' object has no attribute 'title'"#,
    ];
    assert_eq!(out, want);
}
