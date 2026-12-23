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

#[test]
fn a_class_attribute_is_one_for_the_class() {
    assert_eq!(
        py("class Job:\n    made = 0\n    log = []\n    limit = 3\n    def __init__(self, n):\n        self.n = n\n        Job.made += 1\n        self.log.append(n)\na = Job(5)\nb = Job(6)\nprint(Job.made, a.made, Job.log, b.log is a.log, Job.limit, Job.__name__, issubclass(Job, Job))\n"),
        ["2 2 [5, 6] True 3 Job True"]
    );
    assert_eq!(
        py("class Box:\n    @property\n    def x(self):\n        return self._x\n    @x.setter\n    def x(self, v):\n        self._x = v * 2\nb = Box()\nb.x = 4\nb.x += 1\nprint(b.x, b._x)\n"),
        ["18 18"]
    );
}

#[test]
fn parts_of_a_value_get_their_names() {
    assert_eq!(
        py("a, *b = [1, 2, 3]\n*c, d = 'xyz'\n(e, f), g = (1, 2), 3\nprint(a, b, c, d, e, f, g)\nfor i, (x, y) in enumerate([(1, 2), (3, 4)]):\n    print(i, x + y)\nprint([k + v for i, (k, v) in enumerate([(1, 2), (3, 4)]) if v > 2])\ntry:\n    p, q = 1, 2\n    r, *s = []\nexcept ValueError as err:\n    print(err)\n"),
        [
            "1 [2, 3] ['x', 'y'] z 1 2 3",
            "0 3",
            "1 7",
            "[7]",
            "not enough values to unpack (expected at least 1, got 0)"
        ]
    );
    assert_eq!(
        py("if (n := len('abc')) > 2:\n    print(n)\nrows = [3, 0, 4]\nwhile (r := rows.pop()):\n    print(r)\nif m := 'text':\n    print(m)\nprint([y for v in range(5) if (y := v * 2) > 4])\n"),
        ["3", "4", "text", "[6, 8]"]
    );
}

#[test]
fn a_match_takes_values_apart() {
    assert_eq!(
        py("from dataclasses import dataclass\n@dataclass\nclass P:\n    x: int\n    y: int\ndef say(v):\n    match v:\n        case 0 | 1:\n            return 'low'\n        case int(n) if n > 5:\n            return f'big {n}'\n        case ['go', where]:\n            return where\n        case [first, *rest]:\n            return (first, rest)\n        case {'type': 'a', 'v': w}:\n            return w\n        case P(x=0, y=y):\n            return y\n        case P(a, b):\n            return a + b\n        case None:\n            return 'none'\n        case str():\n            return 'text'\n    return 'other'\nfor v in [1, 9, ['go', 'up'], [1, 2, 3], {'type': 'a', 'v': 7}, P(0, 4), P(2, 3), None, 'z', 3, []]:\n    print(say(v), end=' ')\nprint()\n"),
        ["low big 9 up (1, [2, 3]) 7 4 5 none text other other "]
    );
}

#[test]
fn a_class_answers_python_s_questions() {
    assert_eq!(
        py("class Bag:\n    def __init__(self, *xs):\n        self.xs = list(xs)\n    def __len__(self):\n        return len(self.xs)\n    def __contains__(self, x):\n        return x in self.xs\n    def __call__(self, k):\n        return k * 2\nclass Ok:\n    def __init__(self, v):\n        self.v = v\n    def __bool__(self):\n        return self.v > 0\na, b = Bag(1, 2), Bag()\nprint(2 in a, 3 in a, 3 not in a, 'x' in 'xy', a(4))\nif b:\n    print('wrong')\nif not b and a:\n    print('empty')\nprint(bool(Ok(0)), bool(Ok(1)), 'y' if Ok(0) else 'n', [o.v for o in [Ok(0), Ok(5)] if o], bool([]), bool('a'))\n"),
        ["True False True True 8", "empty", "False True n [5] False True"]
    );
}

#[test]
fn records_have_an_order_and_named_tuples_are_tuples() {
    assert_eq!(
        py("from dataclasses import dataclass, field, replace\n@dataclass(order=True)\nclass P:\n    x: int\n    y: int = 0\n    t: list = field(default_factory=list, compare=False)\np = P(1)\nprint(P(1) < P(2), P(1, 5) >= P(1, 6), replace(p, x=5), p, sorted([P(2), P(1)])[0].x, 'aXa'.replace('X', 'b'))\n"),
        ["True False P(x=5, y=0, t=[]) P(x=1, y=0, t=[]) 1 aba"]
    );
    assert_eq!(
        py("from collections import namedtuple\nfrom typing import NamedTuple\nPt = namedtuple('Pt', 'x y')\nclass T(NamedTuple):\n    a: int\n    b: str = 'z'\np = Pt(1, y=2)\nt = T(1)\nx, y = p\nprint(p, p[0], p[-1], x + y, Pt._fields, p._replace(x=7), p._asdict(), list(t), tuple(t), len(t), t[1], T._fields)\nfor a, b in [Pt(1, 2), Pt(3, 4)]:\n    print(a * b)\n"),
        [
            "Pt(x=1, y=2) 1 2 3 ('x', 'y') Pt(x=7, y=2) {'x': 1, 'y': 2} [1, 'z'] (1, 'z') 2 z ('a', 'b')",
            "2",
            "12"
        ]
    );
}

#[test]
fn ahsare_s_words_are_names_in_python() {
    assert_eq!(
        py("def deco(fn):\n    def w(*a, **k):\n        return '<' + fn(*a, **k) + '>'\n    return w\n@deco\ndef hi(n='q'):\n    return n\nvar = 1\nlet = [2]\nsecret = 'k'\nsync = var + let[0]\nve = {'yaz': 3}\nyaz = ve['yaz']\nclass A:\n    def f(self): ...\nprint(hi(), hi('z'), hi(n='k'), var, let, secret, sync, yaz, f'{var}{secret}', A().f(), 'a.b.c'.find('.', 2), 'abc'.find('a', 1), 'abcabc'.find('c', -4, -1))\n"),
        ["<q> <z> <k> 1 [2] k 3 3 1k None 3 -1 2"]
    );
}

#[test]
fn attributes_are_asked_by_name() {
    assert_eq!(
        py("from abc import ABC, abstractmethod\nclass Sh(ABC):\n    @abstractmethod\n    def area(self): ...\nclass Sq(Sh):\n    def __init__(self):\n        self.n = 3\n    def area(self):\n        return self.n * self.n\ns = Sq()\nkey = 'n'\nprint(s.area(), hasattr(s, 'n'), hasattr(s, 'zz'), hasattr(s, 'area'), getattr(s, 'zz', 5), getattr(s, 'n'), getattr(s, key), s.__class__.__name__, 'abcabc'.find('b', 2))\ntry:\n    getattr(s, 'q' + key)\nexcept AttributeError as e:\n    print(e)\n"),
        [
            "9 True False True 5 3 3 Sq 4",
            "'Sq' object has no attribute 'qn'"
        ]
    );
}
