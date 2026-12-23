//! Tuples and sets as kinds of their own in a `.py` file (docs/DESIGN_V71.md). The expected
//! lines are what CPython 3.12 prints.

use crate::{source_for_path, AhsareInterpreter};
use std::path::Path;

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

#[test]
fn a_tuple_is_shown_compared_and_joined_as_one() {
    assert_eq!(
        py("t = (1, 2)\nprint(t, (1,), (), [(1, 'a')], {'k': (1, 2)}, f'{t}', repr(t), None)\nprint(t == [1, 2], t == (1.0, 2), t + (3,), t * 2, t[:1], t[::-1], tuple([1, 2]), list(t))\nprint(list(zip([1, 2], 'ab')), list(enumerate('ab')), list({'x': 1}.items()), divmod(7, 2))\ndef two():\n    return 1, 'x'\nprint(two())\nk = t\nt += (3,)\nprint(k, t)\n"),
        [
            "(1, 2) (1,) () [(1, 'a')] {'k': (1, 2)} (1, 2) (1, 2) None",
            "False True (1, 2, 3) (1, 2, 1, 2) (1,) (2, 1) (1, 2) [1, 2]",
            "[(1, 'a'), (2, 'b')] [(0, 'a'), (1, 'b')] [('x', 1)] (3, 1)",
            "(1, 'x')",
            "(1, 2) (1, 2, 3)"
        ]
    );
    assert_eq!(
        py("try:\n    print((1, 2) + [3])\nexcept TypeError as e:\n    print(e)\n"),
        ["can only concatenate tuple (not \"list\") to tuple"]
    );
}

#[test]
fn a_set_is_its_members_whatever_order_they_came_in() {
    assert_eq!(
        py("def same(x, y):\n    return set(x) == set(y)\nprint({3, 1, 2} == {2, 3, 1}, same('abc', 'cba'), same([1], [2]), {1} < {1, 2}, {1, 2} <= {3, 2, 1})\ns = {3, 1, 2}\nprint(s, set(), list(s), s | {9}, s & {1, 7}, s - {1}, s ^ {1, 4}, sum(s), max(s))\ns.add(5)\ns.discard(1)\ns.update([7, 7])\nprint(s, 5 in s, len(s))\nprint({frozenset([1, 2]): 'a'}[frozenset([2, 1])], frozenset('a'))\n"),
        [
            "True True False True True",
            "{1, 2, 3} set() [1, 2, 3] {1, 2, 3, 9} {1} {2, 3} {2, 3, 4} 6 3",
            "{2, 3, 5, 7} True 4",
            "a frozenset({'a'})"
        ]
    );
    // The order of CPython's hash table, which is not that of the numbers.
    assert_eq!(
        py("print({33, 1, 64, 8, 0}, {1000, 17, 100})\n"),
        ["{64, 33, 0, 1, 8} {1000, 17, 100}"]
    );
}

#[test]
fn the_kinds_are_told_apart() {
    assert_eq!(
        py("t, s = (1,), {1}\nprint(isinstance(t, tuple), isinstance(t, list), isinstance([1], (list, tuple)), isinstance(s, set), isinstance({}, set), isinstance(True, int))\nprint(type(t).__name__, type(s).__name__, type(t) is tuple, type([]) == list, type(t) == list, type({}))\nfrom collections import Counter\nc = Counter('abca')\nprint(c, isinstance(c, dict), c.most_common(1))\n"),
        [
            "True False True True False True",
            "tuple set True True False <class 'dict'>",
            "Counter({'a': 2, 'b': 1, 'c': 1}) True [('a', 2)]"
        ]
    );
}

#[test]
fn what_an_import_and_a_lambda_are_followed_by() {
    // The rest of the line after `import json;` was dropped without a word, and a call whose
    // first argument is a `lambda` without parameters was read as a record.
    assert_eq!(
        py("import json; print(json.dumps({'t': (1, 2)}))\ndef run(f):\n    print(f())\nrun(lambda: 3)\n"),
        ["{\"t\": [1, 2]}", "3"]
    );
}

#[test]
fn a_bool_is_a_number() {
    assert_eq!(
        py("xs = [3, 5, 8, 2]\nn = 0\nfor x in xs:\n    n += x > 4\nprint(n, True + True, '-' * (n > 1), (n > 1) - 1, True / 2, -True, True + 1.5, ['no', 'yes'][n == 2])\n"),
        ["2 2 - 0 0.5 -1 2.5 yes"]
    );
}

#[test]
fn a_tuple_key_needs_no_brackets() {
    assert_eq!(
        py("g = {}\ng[1, 2] = 'x'\ng[3, 'a'] = 'y'\ng[1, 2] += '!'\nprint(g[1, 2], g, (1, 2) in g)\ndel g[1, 2]\nprint(g)\n"),
        ["x! {(1, 2): 'x!', (3, 'a'): 'y'} True", "{(3, 'a'): 'y'}"]
    );
}
