//! Tests for docs/DESIGN_V202.md: two texts or two lists joined or compared in machine code
//! with no hand-over.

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
fn texts_and_lists_joined_in_hot_loops() {
    let out = py(r#"def perms(xs):
    if len(xs) <= 1:
        return [xs]
    out = []
    for i in range(len(xs)):
        for p in perms(xs[:i] + xs[i + 1:]):
            out.append([xs[i]] + p)
    return out
ps = perms(list(range(6)))
print(len(ps), ps[0], ps[-1])
def build(n):
    s = ""
    t = ()
    for i in range(n):
        s = s + str(i % 10)
        if s[-1:] == "9":
            s = s + "|"
        t = t + (i,) if i % 100 == 0 else t
    return s[-15:], len(s), t[-3:], s < "1", "a" + "b" != "ab"
print(build(3000))
def mixed(n):
    out = []
    for i in range(n):
        a = "x" if i % 3 else [i]
        b = "y" if i % 2 else (i,)
        try:
            out.append(a + b)
        except TypeError:
            out.append("TE")
    return out[:6], out.count("TE")
print(mixed(600))
"#);
    let want = [
        r#"720 [0, 1, 2, 3, 4, 5] [5, 4, 3, 2, 1, 0]"#,
        r#"('789|0123456789|', 3300, (2700, 2800, 2900), True, False)"#,
        r#"(['TE', 'xy', 'TE', 'TE', 'TE', 'xy'], 400)"#,
    ];
    assert_eq!(out, want);
}
