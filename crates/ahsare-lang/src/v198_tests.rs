//! Tests for docs/DESIGN_V198.md: counts kept under a tuple of whole numbers or a whole
//! number in one step, and a tuple key written once for a store.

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
fn counts_under_tuple_keys_with_get() {
    let out = py(r#"counts = {}
for i in range(3000):
    a = (i * 7) % 5
    b = (i * 13) % 4
    counts[(a, b)] = counts.get((a, b), 0) + 1
m = {(1, 1): 10, (True, 2): "x", (3, 3): 1.5}
for i in range(6):
    a = i % 4
    b = (i + 1) % 3
    try:
        m[(a, b)] = m.get((a, b), 0) + 2
    except TypeError as e:
        print("TypeError", a, b)
seen = m
for i in range(4):
    a = 1
    b = 2.0
    m[(a, b)] = m.get((a, b), "") + "y"
print(len(counts), max(counts.values()), counts[(0, 0)], counts[(4, 3)])
print(sorted((repr(k), repr(v)) for k, v in m.items()))
print(seen is m)
"#);
    let want = [
        r#"TypeError 1 2"#,
        r#"20 150 150 150"#,
        r#"[('(0, 1)', '2'), ('(0, 2)', '2'), ('(1, 0)', '2'), ('(1, 1)', '10'), ('(2, 0)', '2'), ('(3, 1)', '2'), ('(3, 3)', '1.5'), ('(True, 2)', "'xyyyy'")]"#,
        r#"True"#,
    ];
    assert_eq!(out, want);
}

#[test]
fn a_map_filled_under_new_pairs_and_number_counters() {
    let out = py(r#"where = {}
for i in range(5000):
    where[(i % 70, i // 70)] = i
hits = {}
for i in range(4000):
    k = (i * 7) % 300
    hits[k] = hits.get(k, 0) + 1
    hits[-k] = hits.get(-k, 5) - 1
words = {}
for i in range(900):
    w = "w" + str(i % 9)
    words[w] = words.get(w, 0) + 1
print(len(where), where[(5, 60)], where[(29, 71)], sum(where.values()))
print(len(hits), hits[7], hits[-7], hits[0])
print(sorted(words.items()))
"#);
    let want = [
        r#"5000 4205 4999 12497500"#,
        r#"599 14 -9 0"#,
        r#"[('w0', 100), ('w1', 100), ('w2', 100), ('w3', 100), ('w4', 100), ('w5', 100), ('w6', 100), ('w7', 100), ('w8', 100)]"#,
    ];
    assert_eq!(out, want);
}

#[test]
fn tuple_counters_in_a_function_and_past_64_bits() {
    let out = py(r#"def tally(rows):
    out = {}
    for r, c in rows:
        out[(r, c)] = out.get((r, c), 0) + 1
        out[(c, r, 0)] = out.get((c, r, 0), 10) * 2
    return out
rows = [(i % 3, i % 2) for i in range(40)]
t = tally(rows)
print(sorted(t.items())[:5], len(t))
big = {}
for i in range(50):
    x = 2 ** 63 + i % 3
    big[(x, 1)] = big.get((x, 1), 0) + 1
print(sorted(big.items()))
"#);
    let want = [
        r#"[((0, 0), 7), ((0, 0, 0), 1280), ((0, 1), 7), ((0, 1, 0), 640), ((0, 2, 0), 1280)] 12"#,
        r#"[((9223372036854775808, 1), 17), ((9223372036854775809, 1), 17), ((9223372036854775810, 1), 16)]"#,
    ];
    assert_eq!(out, want);
}

#[test]
fn adding_to_a_count_in_place() {
    let out = py(r#"from collections import defaultdict, Counter
c = {}
for i in range(900):
    w = "w" + str(i % 7)
    if w in c:
        c[w] += 1
    else:
        c[w] = 1
d = defaultdict(int)
for i in range(1000):
    d[i % 13] -= 2
e = Counter()
for i in range(600):
    e[(i % 3, i % 4)] += 1
    e[(i % 3, i % 4)] *= 1
m = {"a": 1.5, 2: 2**62}
m["a"] += 1
m[2] *= 4
try:
    m["zz"] += 1
except KeyError as err:
    print("KeyError", err)
print(sorted(c.items()), d[5], len(d), e[(1, 1)], len(e))
print(m)
"#);
    let want = [
        r#"KeyError 'zz'"#,
        r#"[('w0', 129), ('w1', 129), ('w2', 129), ('w3', 129), ('w4', 128), ('w5', 128), ('w6', 128)] -154 13 50 12"#,
        r#"{'a': 2.5, 2: 18446744073709551616}"#,
    ];
    assert_eq!(out, want);
}

#[test]
fn counting_by_an_amount_a_name_holds() {
    let out = py(r#"totals = {}
names = ["a", "b", "c"]
for i in range(900):
    k = names[i % 3]
    v = i % 13
    totals[k] = totals.get(k, 0) + v
    w = 0.5 if i == 7 else 2
    totals[k] += w
grid = {}
for i in range(300):
    x = i % 4
    y = i % 3
    s = "s" if i == 299 else i
    try:
        grid[(x, y)] = grid.get((x, y), 0) + s
    except TypeError:
        print("TypeError", i)
print(sorted(totals.items()), sorted(grid.items())[:3], len(grid))
"#);
    let want = [
        r#"TypeError 299"#,
        r#"[('a', 2394), ('b', 2393.5), ('c', 2396)] [((0, 0), 3600), ((0, 1), 3700), ((0, 2), 3800)] 12"#,
    ];
    assert_eq!(out, want);
}
