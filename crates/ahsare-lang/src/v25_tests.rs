//! Tests for docs/DESIGN_V25.md: a program read by Python's rules (a file named `.py`, or
//! one with the line `# ahsare: python`) gets Python's result where the two languages
//! differ in silence: strings, `/`, `%`, `and` / `or`, and how values are shown.

use super::*;

fn out(src: &str) -> Vec<String> {
    match AhsareInterpreter::from_source_keeping_output(src) {
        Ok(interp) => interp.logs().to_vec(),
        Err((e, logs)) => panic!("program failed: {e}\nafter output {logs:?}\n{src}"),
    }
}

/// `src` read by Python's rules.
fn python(src: &str) -> String {
    format!("{src}{}\n", crate::lexer::PYTHON_RULES_LINE)
}

/// Whole programs and what `python3` prints for them.
const PROGRAMS: &[(&str, &[&str])] = &[
    (
        r#"names = ['a\tb', "c\\d", 'it\'s', "x{y}", r'\d+', 'tab\x41\u00e9\0end'.replace('\0', '|')]
for n in names:
    print(n, len(n))
print('a\n'.split('\n'))
y = 5
print(f'{y} and {{y}}', f"{y + 1}")
print(7 / 2, 6 / 2 == 3, 1 / 4, -7 / 2, 10 / 2.5)
x = 9
x /= 2
print(x)
print(-7 % 3, 7 % -3, -7 % -3, 7 % 3, -7.5 % 2)
m = 5
k = -12
k %= m
print(k, (-1) % m)
d = {}
name = d.get("n") or "anon"
first = [] or [1]
print(name, first, 0 or "", 3 and 4, 0 and 4, None or 0)
def f():
    print("f called")
    return ""
print(f() or "default")
items = []
if items or name:
    print("cond ok")
total = sum([3, 4])
print(total / len([3, 4]))
print("%d%%" % 50, "%s" % "s")
"#,
        &[
            r#"a	b 3"#,
            r#"c\d 3"#,
            r#"it's 4"#,
            r#"x{y} 4"#,
            r#"\d+ 3"#,
            r#"tabAé|end 9"#,
            r#"['a', '']"#,
            r#"5 and {y} 6"#,
            r#"3.5 True 0.25 -3.5 4.0"#,
            r#"4.5"#,
            r#"2 -2 -1 1 0.5"#,
            r#"3 4"#,
            r#"anon [1]  4 0 0"#,
            r#"f called"#,
            r#"default"#,
            r#"cond ok"#,
            r#"3.5"#,
            r#"50% s"#,
        ],
    ),
    (
        r#"import json
items = [("pen", 3, 1.5), ("book", 2, 12.0)]
total = 0
for name, n, price in items:
    cost = n * price
    total += cost
    print(f"{name}: {cost}")
print("total", total, "average", total / len(items))
print({"missing": None, "ok": True}, [1.0, "x"])
print(str(0.1 + 0.2), repr("it's"), 10 / 4, 9 // 2, -9 % 4)
label = '' or 'none'
counts = {}
print(label, counts.get('a') or 0, json.dumps({'a': [1, 2]}))
print("{} has {:>3} items".format("cart", 2))
"#,
        &[
            r#"pen: 4.5"#,
            r#"book: 24.0"#,
            r#"total 28.5 average 14.25"#,
            r#"{'missing': None, 'ok': True} [1.0, 'x']"#,
            r#"0.30000000000000004 "it's" 2.5 4 3"#,
            r#"none 0 {"a": [1, 2]}"#,
            r#"cart has   2 items"#,
        ],
    ),
];

#[test]
fn a_python_file_prints_what_python_prints() {
    for (src, want) in PROGRAMS {
        assert_eq!(out(&python(src)), *want, "{src}");
    }
}

#[test]
fn without_the_line_nothing_changes() {
    let src = "print(7 / 2, -7 % 3, 3.0, 0 or 5, 'a\\n')\nprint([true, ()])\n";
    assert_eq!(out(src), ["3 -1 3 true a\\n", "[true, ()]"]);
    assert_eq!(out(&python(src)), ["3.5 2 3.0 5 a\n", "[True, None]"]);
}

#[test]
fn a_file_named_py_gets_the_line_and_no_line_moves() {
    let path = std::path::Path::new("x.py");
    assert_eq!(
        crate::lexer::source_for_path(path, "print(1)".into()),
        "print(1)\n# ahsare: python\n"
    );
    let kept = crate::lexer::source_for_path(path, "print(1)\n# ahsare: python\n".into());
    assert_eq!(kept, "print(1)\n# ahsare: python\n");
    let plain = crate::lexer::source_for_path(std::path::Path::new("x.ahs"), "print(1)\n".into());
    assert_eq!(plain, "print(1)\n");
}

#[test]
fn strings_read_as_python_reads_them() {
    let src = r#"print('\x41\u00e9', "{a}", r'\d', 'it\'s', len('a\tb'), '\q')
"#;
    assert_eq!(out(&python(src)), [r#"Aé {a} \d it's 3 \q"#]);
}

#[test]
fn division_remainder_and_choice_are_pythons() {
    let src = "x = 9\nx /= 2\nk = -12\nk %= 5\ndef first(xs):\n    return xs or [0]\n\
print(x, k, 1 / 8, 10 / 2.5, -7.5 % 2, first([]), first([4]), 3 and 4, 0 and 4)\n";
    assert_eq!(out(&python(src)), ["4.5 3 0.125 4.0 0.5 [0] [4] 4 0"]);
}
