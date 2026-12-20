//! Tests for docs/DESIGN_V27.md: texts kept inside the value up to 30 bytes and counting
//! their characters once, maps with a hash index walked in key order, and `m[key].push(v)`
//! as one instruction. Nothing a program prints changes; these pin the cases where the new
//! layouts could tell (the line between inline and heap texts, characters of more than one
//! byte, keys added out of order and taken out, a map shared before a change).

use super::*;

fn out(src: &str) -> Vec<String> {
    match AhsareInterpreter::from_source_keeping_output(src) {
        Ok(interp) => interp.logs().to_vec(),
        Err((e, logs)) => panic!("program failed: {e}\nafter output {logs:?}\n{src}"),
    }
}

#[test]
fn texts_read_the_same_on_both_sides_of_the_inline_limit() {
    let src = r#"s = ""
for i in 0..12:
    s += "ab{i}"
print(s, s.len, s[29], s[-1], s[28..33])
t = "şiş kebap ve ğüçlü bir çorba, sonra çay ve baklava"
print(t.len, t[0], t[-1], t[4..9], t[45..99], t.find("çay"))
t += " 😀"
print(t.len, t[-1], t[-3..t.len])
u = "{t}{t}"
print(u.len, u[51..56])
w = "x"
w = "{w}{w}{w}"
w = w + w
print(w, w.len)
"#;
    assert_eq!(
        out(src),
        [
            r#"ab0ab1ab2ab3ab4ab5ab6ab7ab8ab9ab10ab11 38 9 1 b9ab1"#,
            r#"50 ş a kebap klava 36"#,
            r#"52 😀 a 😀"#,
            r#"104 😀şiş "#,
            r#"xxxxxx 6"#,
        ]
    );
}

#[test]
fn maps_keep_key_order_values_and_sharing() {
    let src = r#"m = {}
for i in 0..40:
    m["k{(i * 17) % 40}"] = i
print(m.len, m.keys[0..5], m["k3"], m.contains("k39"), m.contains("k40"))
for i in 0..40:
    if i % 3 == 0:
        m.remove("k{i}")
print(m.len, m.keys[0..4], m.values[0..4])
a = m
m["k1"] = 1000
print(a["k1"], m["k1"])
groups = {}
for i in 0..10:
    key = "g{i % 3}"
    if not groups.contains(key):
        groups[key] = []
    groups[key].push(i)
copy = groups
groups["g0"].push(99)
print(groups, copy["g0"])
try:
    groups["none"].push(1)
except e:
    print("error:", e)
groups["n"] = 5
try:
    groups["n"].push(1)
except e:
    print("error:", e)
for k, v in {"b": 2, "a": 1, "c": 3}:
    print(k, v)
"#;
    assert_eq!(
        out(src),
        [
            r#"40 ["k0", "k1", "k10", "k11", "k12"] 19 true false"#,
            r#"26 ["k1", "k10", "k11", "k13"] [33, 10, 3, 29]"#,
            r#"33 1000"#,
            r#"{"g0": [0, 3, 6, 9, 99], "g1": [1, 4, 7], "g2": [2, 5, 8]} [0, 3, 6, 9]"#,
            r#"error: Key `none` not found in map"#,
            r#"error: Method `.push()` needs a List, found Int"#,
            r#"a 1"#,
            r#"b 2"#,
            r#"c 3"#,
        ]
    );
}

#[test]
fn a_long_text_is_cut_in_slices_without_a_walk_from_the_start() {
    // 300,000 slices and indexes of a 600,000-character text: a walk from the start (or a
    // copy of the text) per slice would take minutes.
    let src = r#"parts = []
for i in 0..100000:
    parts.push("ab{i % 10}")
text = "-".join(parts)
n = 0
i = 0
while i + 3 <= text.len:
    if text[i] == "a" and text[i..i + 3] == "ab7":
        n += 1
    i += 1
print(text.len, n)
"#;
    let start = std::time::Instant::now();
    assert_eq!(out(src), ["399999 10000"]);
    assert!(
        start.elapsed().as_secs() < 60,
        "slicing a long text is slow"
    );
}
