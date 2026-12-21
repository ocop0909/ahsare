//! Tests for docs/DESIGN_V59.md: a set used only by `add`, `in`, `len`, `discard` and `for`
//! is kept as a map in a `.py` file; a comprehension may have several `for` clauses; `var`,
//! `let` and `sync` are names where they do not open a declaration.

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

#[test]
fn a_set_used_for_membership_is_kept_as_a_map() {
    let src = "seen = set()\nwalls = {(1, 1), (2, 2)}\nlater = {x * 2 for x in range(4)}\ndups = 0\nfor v in [3, 1, 3, 2, 1, 3]:\n    if v in seen:\n        dups += 1\n    else:\n        seen.add(v)\nseen.discard(2)\nn = 0\nfor x in seen:\n    n += x\nprint(len(seen), dups, n, (1, 1) in walls, (1, 2) not in walls, 6 in later)\n";
    assert_eq!(out(&python(src)), ["2 3 4 True True True"]);
}

#[test]
fn a_set_used_another_way_stays_a_list() {
    // Printed and combined: the set is the list it was before.
    let src = "s = set()\ns.add(3)\ns.add(1)\nprint(sorted(s), len(s | {5}))\n";
    assert_eq!(out(&python(src)), ["[1, 3] 3"]);
}

#[test]
fn a_comprehension_with_several_for_clauses() {
    let src = "g = [[1, 2], [], [3]]\nprint([v * 10 for row in g for v in row if v != 2])\nprint(len([[a, b] for a in 0..4 for b in 0..a]))\nprint([x for x in 0..9 if x > 2 if x < 5])\n";
    assert_eq!(out(src), ["[10, 30]", "6", "[3, 4]"]);
    let py = "print(sum(x * y for x in range(3) for y in range(3)))\nprint(len({(x, y) for x in range(3) for y in range(x)}))\nprint({x: y for x in range(2) for y in range(3)})\n";
    assert_eq!(out(&python(py)), ["9", "3", "{0: 2, 1: 2}"]);
}

#[test]
fn var_let_and_sync_are_names_where_they_declare_nothing() {
    let src = "var g = 3\nlet = 7\nfn f(n):\n    let x = n + 1\n    return x\nprint(f(1), g, let)\nfor var in [1, 2]:\n    print(var)\n";
    assert_eq!(out(src), ["2 3 7", "1", "2"]);
    assert_eq!(out(&python("var = 4\nprint(var * 2)\n")), ["8"]);
}
