//! Tests for docs/DESIGN_V31.md: a program read by Python's rules walks its maps in the
//! order their keys came in; every other program in key order, as before.

use super::*;

fn out(src: &str) -> Vec<String> {
    match AhsareInterpreter::from_source_keeping_output(src) {
        Ok(interp) => interp.logs().to_vec(),
        Err((e, logs)) => panic!("program failed: {e}\nafter output {logs:?}\n{src}"),
    }
}

fn python(src: &str) -> String {
    format!("{src}{}\n", crate::lexer::PYTHON_RULES_LINE)
}

/// A whole program and what `python3` prints for it.
const ORDER: &str = r#"d = {"b": 1, "a": 2}
d["c"] = 3
d[10] = 4
d[2] = 5
print(d, list(d), list(d.keys()))
del d["a"]
d["a"] = 9
print(d)
for k, v in d.items():
    print(k, v)
import json
print(json.dumps({"z": 1, "y": 2}))
counts = {}
for w in "pear apple pear fig".split():
    counts[w] = counts.get(w, 0) + 1
print(counts, max(counts, key=counts.get))
print({"x": 1, "y": 2} == {"y": 2, "x": 1})
"#;

const ORDER_OUT: &[&str] = &[
    r#"{'b': 1, 'a': 2, 'c': 3, 10: 4, 2: 5} ['b', 'a', 'c', 10, 2] ['b', 'a', 'c', 10, 2]"#,
    r#"{'b': 1, 'c': 3, 10: 4, 2: 5, 'a': 9}"#,
    r#"b 1"#,
    r#"c 3"#,
    r#"10 4"#,
    r#"2 5"#,
    r#"a 9"#,
    r#"{"z": 1, "y": 2}"#,
    r#"{'pear': 2, 'apple': 1, 'fig': 1} pear"#,
    r#"True"#,
];

#[test]
fn a_python_file_walks_maps_in_insertion_order() {
    assert_eq!(out(&python(ORDER)), ORDER_OUT);
}

#[test]
fn an_ahsare_file_still_walks_in_key_order() {
    let src = "d = {\"b\": 1, \"a\": 2}\nd[\"c\"] = 3\nprint(d, d.keys)\n";
    assert_eq!(out(src), [r#"{"a": 2, "b": 1, "c": 3} ["a", "b", "c"]"#]);
    // One program after the other on the same thread: the order does not carry over.
    assert_eq!(
        out(&python(src)),
        ["{'b': 1, 'a': 2, 'c': 3} ['b', 'a', 'c']"]
    );
    assert_eq!(out(src), [r#"{"a": 2, "b": 1, "c": 3} ["a", "b", "c"]"#]);
}

#[test]
fn json_text_keeps_its_order() {
    let src = "import json\nd = json.loads('{\"z\": 1, \"a\": [2]}')\nd[\"m\"] = 3\nprint(json.dumps(d))\n";
    assert_eq!(out(&python(src)), [r#"{"z": 1, "a": [2], "m": 3}"#]);
}
