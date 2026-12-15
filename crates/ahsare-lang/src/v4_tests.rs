//! Tests for the v4 additions (docs/DESIGN_V4.md): loop control, script-level names inside
//! functions, the wider operator set and the larger standard library.
//!
//! [`NATIVE_PROGRAMS`] is also compiled by the native differential test in
//! `aot_dyn_tests.rs`, so every program in it must print the same lines in every engine.

use super::*;

/// Output lines of a program run from source.
fn out(src: &str) -> Vec<String> {
    match AhsareInterpreter::from_source_keeping_output(src) {
        Ok(interp) => interp.logs().to_vec(),
        Err((e, logs)) => panic!("program failed: {e}\nafter output {logs:?}\n{src}"),
    }
}

/// The error a program stops with.
fn err(src: &str) -> String {
    match AhsareInterpreter::from_source(src) {
        Ok(interp) => panic!("expected an error, got output {:?}\n{src}", interp.logs()),
        Err(e) => e.to_string(),
    }
}

/// Programs every engine must agree on (interpreter, dynamic C runtime under sanitizers).
pub(crate) const NATIVE_PROGRAMS: &[&str] = &[
    // break / continue in `for` over a list, a range, `while`, `repeat`, nested loops.
    r#"fn first_big(xs, limit):
    var found = -1
    for x in xs:
        if x <= limit:
            continue
        found = x
        break
    return found
print(first_big([1, 5, 9, 12], 6), first_big([1, 2], 6))
var total = 0
for i in 0..10:
    if i % 2 == 0:
        continue
    if i > 7:
        break
    total += i
print(total)
var n = 0
while true:
    n += 1
    if n >= 5:
        break
print(n)
for i in 0..3:
    for j in 0..3:
        if j == 2:
            break
        if i == 1:
            continue
        print("{i}{j}")
repeat 5:
    n += 1
    if n > 7:
        break
print(n)
"#,
    // Leaving a loop from inside `try` and from inside a handler releases what the body
    // owned (strings, lists) and restores the handler chain.
    r#"words = ["a", "bb", "ccc", "dddd"]
seen = []
for w in words:
    label = "word {w}"
    try:
        parts = [label, w]
        if w.len == 2:
            continue
        if w.len == 4:
            break
        seen.push(parts[0])
    except e:
        print(e)
print(seen)
for w in words:
    copy = "{w}{w}"
    try:
        raise copy
    except e:
        other = [e, copy]
        if e == "bbbb":
            continue
        if e == "cccccc":
            break
        print(other)
try:
    raise "still caught"
except e:
    print(e)
"#,
    // Turkish forms, and the words as ordinary names outside a loop.
    r#"devam = 3
kır = 4
print(devam + kır)
toplam = 0
için i içinde 0..10:
    eğer i == 2:
        devam
    eğer i == 5:
        kır
    toplam += i
print(toplam)
"#,
];

#[test]
fn native_programs_run_on_the_interpreter() {
    assert_eq!(
        out(NATIVE_PROGRAMS[0]),
        ["9 -1", "16", "5", "00", "01", "20", "21", "8"]
    );
    assert_eq!(
        out(NATIVE_PROGRAMS[1]),
        [
            "[\"word a\", \"word ccc\"]",
            "[\"aa\", \"aa\"]",
            "still caught"
        ]
    );
    assert_eq!(out(NATIVE_PROGRAMS[2]), ["7", "8"]);
}

#[test]
fn break_and_continue_need_a_loop() {
    for word in ["break", "continue"] {
        let e = err(&format!("x = 1\n{word}\n"));
        assert!(e.contains("only allowed inside"), "{e}");
        let e = err(&format!(
            "fn f():\n    for i in 0..2:\n        print(i)\n    {word}\nf()\n"
        ));
        assert!(e.contains("only allowed inside"), "{e}");
    }
}

#[test]
fn a_loop_left_early_does_not_count_the_skipped_iterations() {
    // 100000 iterations is the limit; leaving at once never reaches it.
    let src = "var n = 0\nwhile true:\n    n += 1\n    if n == 3:\n        break\nfor i in 0..5000000:\n    if i == 2:\n        break\nprint(n)\n";
    assert_eq!(out(src), ["3"]);
}
