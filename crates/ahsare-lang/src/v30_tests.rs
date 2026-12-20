//! Tests for docs/DESIGN_V30.md: map keys that are whole numbers, `Float`s, `()` or lists
//! (tuples), and `defaultdict` / `Counter` read as plain maps.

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
const KEYS: &str = r#"from collections import defaultdict, Counter
d = {1: "a", 10: "b", -3: "c"}
d[2] = "x"
d[(1, 2)] = "pair"
print(d[1], d[(1, 2)], 2 in d, 5 in d, len(d))
seen = {}
for x, y in [(0, 0), (1, 2), (0, 0)]:
    seen[(x, y)] = seen.get((x, y), 0) + 1
print(seen[(0, 0)], seen[(1, 2)])
sq = {i: i * i for i in range(4)}
del sq[0]
print(sq)
try:
    print(sq[99])
except KeyError as e:
    print("missing", e)
words = defaultdict(int)
for w in "a b a c a".split():
    words[w] += 1
print(dict(words))
groups = defaultdict(list)
for i, w in enumerate(["x", "y", "x"]):
    groups[w].append(i)
print(groups["x"], len(groups))
c = Counter("hello world")
print(c["l"], c["q"], c.most_common(1)[0][0])
c.update(["l", "q"])
print(c["l"], c["q"], c.total())
pairs = defaultdict(lambda: [0, 0])
pairs["k"][1] += 5
print(pairs["k"])
"#;

const KEYS_OUT: &[&str] = &[
    r#"a pair True False 5"#,
    r#"2 1"#,
    r#"{1: 1, 2: 4, 3: 9}"#,
    r#"missing 99"#,
    r#"{'a': 3, 'b': 1, 'c': 1}"#,
    r#"[0, 2] 2"#,
    r#"3 0 l"#,
    r#"4 1 13"#,
    r#"[0, 5]"#,
];

#[test]
fn number_and_tuple_keys_defaultdict_and_counter() {
    assert_eq!(out(&python(KEYS)), KEYS_OUT);
}

#[test]
fn number_keys_in_an_ahsare_file() {
    let src = "m = {}\nfor n in [10, 2, 10]:\n    m[n] = (m[n] else 0) + 1\nprint(m, m.keys, 2 in m)\nfor k, v in m:\n    print(k + 1, v)\n";
    assert_eq!(out(src), ["{2: 1, 10: 2} [2, 10] true", "3 1", "11 2"]);
}

#[test]
fn keys_come_back_as_their_values() {
    use crate::map_keys::{key_of, value_of};
    for v in [
        Value::Int(-5),
        Value::Int(i64::MAX),
        Value::Int(i64::MIN),
        Value::Float(2.5),
        Value::Float(-0.25),
        Value::Unit,
        Value::list(vec![Value::Int(1), Value::Str("a\u{1}b".into())]),
        Value::list(vec![Value::list(vec![Value::Int(2)]), Value::Unit]),
        Value::Str("\u{0}odd".into()),
    ] {
        let k = key_of(&v).unwrap().into_owned();
        assert_eq!(value_of(&k), v, "{k:?}");
    }
    assert_eq!(
        key_of(&Value::Float(3.0)).unwrap(),
        key_of(&Value::Int(3)).unwrap()
    );
    // Whole numbers sort as numbers.
    let mut ks: Vec<String> = [5i64, -7, 100, 0, -1]
        .iter()
        .map(|n| key_of(&Value::Int(*n)).unwrap().into_owned())
        .collect();
    ks.sort();
    let back: Vec<Value> = ks.iter().map(|k| value_of(k)).collect();
    assert_eq!(back, [-7, -1, 0, 5, 100].map(Value::Int).to_vec());
}

#[test]
fn a_record_is_no_key() {
    match AhsareInterpreter::from_source_keeping_output("model P(x)\nm = {}\nm[P(1)] = 2\n") {
        Ok(_) => panic!("ran"),
        Err((e, _)) => assert!(
            e.to_string().contains("Map key must be a string, a number"),
            "{e}"
        ),
    }
}

#[test]
fn a_programs_own_counter_class_stays() {
    let src = "class Counter:\n    def __init__(self):\n        self.n = 0\n    def bump(self):\n        self.n += 1\nc = Counter()\nc.bump()\nprint(c.n)\n";
    assert_eq!(out(&python(src)), ["1"]);
}
