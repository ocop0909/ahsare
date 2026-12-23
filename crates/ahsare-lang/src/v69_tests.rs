//! One object under all its names in a `.py` file (docs/DESIGN_V69.md). The expected lines
//! are what CPython 3.12 prints.

use crate::{source_for_path, AhsareInterpreter};
use std::path::Path;

/// Runs on a thread with a generous stack, as `jit_tests.rs` does: comparing two lists that
/// hold themselves goes a thousand levels deep, and unoptimised test builds use far larger
/// frames than release builds.
fn py(src: &str) -> Vec<String> {
    let src = source_for_path(Path::new("t.py"), src.to_string());
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(512 << 20)
            .spawn_scoped(scope, || {
                crate::stack::declare_stack(512 << 20);
                match AhsareInterpreter::from_source(&src) {
                    Ok(i) => i.logs,
                    Err(e) => panic!("{e}\n{src}"),
                }
            })
            .expect("spawn interpreter thread")
            .join()
            .expect("interpreter thread")
    })
}

const NODE: &str = "class N:\n    def __init__(self, v):\n        self.v = v\n        self.up = None\n        self.kids = []\n    def add(self, k):\n        k.up = self\n        self.kids.append(k)\n        return k\n";

#[test]
fn a_tree_is_built_by_walking_it() {
    // Printed a depth of 1 before: every node was hung on a copy.
    assert_eq!(
        py("class T:\n    def __init__(self, k):\n        self.k = k\n        self.l = None\n        self.r = None\ndef put(root, k):\n    n = root\n    while True:\n        if k < n.k:\n            if n.l is None:\n                n.l = T(k)\n                return\n            n = n.l\n        else:\n            if n.r is None:\n                n.r = T(k)\n                return\n            n = n.r\ndef depth(n):\n    return 0 if n is None else 1 + max(depth(n.l), depth(n.r))\nroot = T(5)\nfor k in [3, 8, 1, 4, 7, 9, 0]:\n    put(root, k)\nprint(depth(root), root.l.l.l.k)\n"),
        ["4 0"]
    );
}

#[test]
fn children_know_their_parent() {
    assert_eq!(
        py(&format!("{NODE}r = N(1)\na = r.add(N(2))\nb = a.add(N(3))\nr.v = 10\nprint(b.up.up.v, b.up is a, a == b, a in r.kids, N(1) == N(1))\n")),
        ["10 True False True False"]
    );
    assert_eq!(
        py(&format!("import copy\n{NODE}t = N(1)\nt.add(N(2))\nc = copy.deepcopy(t)\nc.kids[0].v = 9\nc.v = 7\nprint(c.kids[0].up.v, t.kids[0].v, t.v)\ns = copy.copy(t)\ns.kids.append(5)\nprint(len(t.kids), s is t)\n")),
        ["7 2 1", "2 False"]
    );
}

#[test]
fn what_changes_a_list_and_what_makes_one() {
    assert_eq!(
        py("a = [3, 1]\nb = a\na += [2]\na.extend([0])\na.sort(key=lambda v: -v)\na[0:1] = [9, 9]\nprint(b, a is b)\na = a + [5]\nprint(len(b), a is b)\n"),
        ["[9, 9, 2, 1, 0] True", "5 False"]
    );
    assert_eq!(
        py("def add(xs):\n    xs += [1]\ndef new(xs):\n    xs = xs + [1]\nq = [0]\nadd(q)\nnew(q)\nprint(q)\nm = {'x': q}\nm['x'] += [7]\nprint(q)\nd = e = {}\nd |= {'k': 1}\nprint(e)\n"),
        ["[0, 1]", "[0, 1, 7]", "{'k': 1}"]
    );
}

#[test]
fn an_item_may_leave_its_list_while_a_function_has_it() {
    assert_eq!(
        py("def drop(rows, row):\n    rows.pop(0)\n    row.append(len(rows))\n    return row\nrows = [[1], [2]]\nprint(drop(rows, rows[0]), rows)\n"),
        ["[1, 1] [[2]]"]
    );
}

#[test]
fn a_default_list_is_made_once() {
    assert_eq!(
        py("def note(x, seen=[]):\n    seen.append(x)\n    return seen\nnote(1)\nnote(2, [])\nprint(note(3))\n"),
        ["[1, 3]"]
    );
}

#[test]
fn a_list_that_holds_itself_is_written_once() {
    assert_eq!(
        py("import json\nx = [1]\nx.append(x)\nd = {}\nd['me'] = d\nprint(x, d, len(x[1][1]))\ntry:\n    json.dumps(x)\nexcept ValueError as e:\n    print(e)\n"),
        ["[1, [...]] {'me': {...}} 2", "Circular reference detected"]
    );
}

#[test]
fn a_function_that_reaches_the_scripts_list_runs_on_one_core() {
    // The local name `row` is the script's list: two cores must not change it at once.
    assert_eq!(
        py("DATA = [[] for _ in range(3)]\ndef grow(i):\n    row = DATA[i % 3]\n    t = 0\n    for k in range(2000):\n        t += k % 7\n    row.append(t)\n    return len(row)\nr = [grow(i) for i in range(300)]\nprint(r[-1], sum(len(d) for d in DATA))\n"),
        ["100 300"]
    );
}

#[test]
fn an_ahsare_file_keeps_values() {
    let i = AhsareInterpreter::from_source("a = [1]\nb = a\nb.push(2)\nprint(a, b)\n").unwrap();
    assert_eq!(i.logs, ["[1] [1, 2]"]);
}

#[test]
fn collections_compare_by_pythons_rules() {
    assert_eq!(
        py("print([1] == [1.0], [True] == [1], {'a': 1, 'b': 2} == {'b': 2.0, 'a': 1}, [1, None] == [1, 'a'])\nprint([1, 2] < [1, 3], (3, 8) <= (3, 9), [[1, 2], 3] > [[1], 9], [1, 2] < [1], True == 1, False < 2)\ntry:\n    print([1] < ['a'])\nexcept TypeError:\n    print('no')\n"),
        [
            "True True True False",
            "True True True False True True",
            "no"
        ]
    );
    // What holds itself equals itself, and two such are too deep to compare, not a crash.
    assert_eq!(
        py("x = [1]\nx.append(x)\ny = [1]\ny.append(y)\nprint(x == x)\ntry:\n    print(x == y)\nexcept RecursionError:\n    print('deep')\n"),
        ["True", "deep"]
    );
}

#[test]
fn an_object_is_a_dict_key_and_a_member_of_a_set() {
    assert_eq!(
        py(&format!("{NODE}a, b, c = N('a'), N('b'), N('c')\na.kids = [b, c]\nb.kids = [c]\nc.kids = [a]\ndist = {{a: 0}}\ntodo = [a]\nwhile todo:\n    n = todo.pop(0)\n    for k in n.kids:\n        if k not in dist:\n            dist[k] = dist[n] + 1\n            todo.append(k)\nprint(sorted(k.v for k in dist), dist[c], N('a') in dist)\nfor k in dist:\n    k.v += '!'\nprint(a.v)\n")),
        ["['a', 'b', 'c'] 1 False", "a!"]
    );
    // By value where the class says so: a dataclass, an `__eq__` over fields.
    assert_eq!(
        py("from dataclasses import dataclass\n@dataclass(frozen=True)\nclass P:\n    x: int\n    y: int\nprint(len({P(1, 2), P(1, 2), P(2, 1)}), {P(0, 0): 'at'}[P(0, 0)])\nclass K:\n    def __init__(self, k, note):\n        self.k = k\n        self.note = note\n    def __hash__(self):\n        return hash(self.k)\n    def __eq__(self, other):\n        if not isinstance(other, K):\n            return NotImplemented\n        return self.k == other.k\nprint(K(1, 'a') in [K(1, 'b')], {K(1, 'a'): 5}[K(1, 'c')], K(1, 'a') == K(2, 'a'))\n"),
        ["2 at", "True 5 False"]
    );
}

#[test]
fn an_equality_that_cannot_be_asked_inside_a_list_says_so() {
    let src = source_for_path(
        Path::new("t.py"),
        "class M:\n    def __init__(self, k):\n        self.k = k\n    def __eq__(self, o):\n        return self.k % 10 == o.k % 10\nprint(M(1) == M(11))\nprint(M(1) in [M(11)])\n".to_string(),
    );
    let e = AhsareInterpreter::from_source(&src)
        .err()
        .expect("an error")
        .to_string();
    assert!(e.contains("does more than compare fields"), "{e}");
}
