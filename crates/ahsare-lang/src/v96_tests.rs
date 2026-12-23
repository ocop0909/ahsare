//! What stopped an agent in the second run of the six jobs (bench/agent/README.md): a call in
//! the middle of a chained comparison, and a loop that names what it skips `_` twice.

fn python(src: &str) -> Vec<String> {
    let run = crate::run_source(&format!("{src}{}\n", crate::lexer::PYTHON_RULES_LINE));
    assert!(run.error.is_none(), "{src}\n{:?}", run.error);
    run.stdout
}

#[test]
fn the_middle_of_a_chain_is_worked_out_once_and_in_order() {
    let f = "def f(x):\n    print('f', x)\n    return x\n";
    assert_eq!(
        python(&format!("{f}print(1 <= f(3) <= f(12))\n")),
        ["f 3", "f 12", "True"]
    );
    // The last value is not asked for when the first comparison fails.
    assert_eq!(
        python(&format!("{f}print(f(5) <= f(3) <= f(12))\n")),
        ["f 5", "f 3", "False"]
    );
    assert_eq!(
        python(&format!("{f}print('a' < f('b') < 'c', 1.5 < f(2) != 3)\n")),
        ["f b", "f 2", "True True"]
    );
}

#[test]
fn a_chain_waits_for_what_stands_before_it() {
    let src = "import re\ndef month(s):\n    m = re.match(r'(\\d+)-(\\d+)', s)\n    if m and 1 <= int(m.group(2)) <= 12 and 1 <= int(m.group(1)) <= 31:\n        return int(m.group(2))\n    return 0\nprint(month('3-4'), month('3-40'), month('none'))\nprint([x for x in ['1', '20', '7'] if 1 < int(x) < 12])\nok = lambda s: 1 <= len(s) <= 2\nprint(ok('ab'), ok('abc'))\nk = 0\nwhile 0 <= abs(k) < 3:\n    k += 1\nprint(k)\n";
    assert_eq!(python(src), ["4 0 0", "['7']", "True False", "3"]);
}

#[test]
fn a_loop_may_skip_two_values_under_one_name() {
    let src = "rows = [(1, 2, [3]), (4, 5, [6, 7])]\nprint(sum(len(f) for _, _, f in rows))\nfor _, _, f in rows:\n    print(f)\nfor a, a, _ in rows:\n    print(a)\nprint({f[0]: 1 for _, _, f in rows})\n";
    assert_eq!(
        python(src),
        ["3", "[3]", "[6, 7]", "2", "5", "{3: 1, 6: 1}"]
    );
    let run = crate::run_source("for _, _, x in [[1, 2, 3]]:\n    print(x)\n");
    assert_eq!(run.stdout, ["3"]);
}

#[test]
fn decimal_gives_what_python_gives() {
    // `decimal_shop.out` is what CPython 3 prints for the program.
    let want: Vec<&str> = include_str!("decimal_shop.out").lines().collect();
    let got = python(include_str!("decimal_shop.py")).join("\n");
    assert_eq!(got.lines().collect::<Vec<_>>(), want);
}

#[test]
fn a_class_gives_its_own_numbers() {
    let src = r#"class M:
    def __init__(self, n):
        self.n = n
    def __int__(self):
        return self.n // 100
    def __float__(self):
        return self.n / 100
    def __abs__(self):
        return M(abs(self.n))
    def __round__(self, k=0):
        return M(self.n + k)
    def __pow__(self, k):
        return M(self.n ** k)
    def __str__(self):
        return f'{self.n / 100:.2f}'
m = M(-250)
print(int(M(799)), float(m), abs(m), round(m), round(m, 5), M(3) ** 2)
print('%s|%.1f|%d|%5s|' % (m, m, M(799), 'x'), '%s' % m, '%s' % 5)
print(int('5'), float('2.5'), abs(-2), round(2.675, 2), 2 ** 5, list(map(float, [M(100), 2])))
x = 3
print(+x, -(+x), 5 + +x)
"#;
    assert_eq!(
        python(src),
        [
            "7 -2.5 2.50 -2.50 -2.45 0.09",
            "-2.50|-2.5|7|    x| -2.50 5",
            "5 2.5 2 2.67 32 [1.0, 2.0]",
            "3 -3 8",
        ]
    );
}

#[test]
fn a_name_given_after_and_waits_its_turn() {
    let src = r#"def f(x):
    print('f', x)
    return x
m = None
if m and (t := int(m.group(2))):
    print(t)
if f(0) and (t := f(5)):
    print(t)
if f(1) or (t := f(6)):
    print('b')
x = f(0) and (y := f(9))
print(x)
xs = []
if xs and (n := xs[0]) > 3:
    print(n)
elif (k := len(xs)) == 0:
    print('empty', k)
d = {'b': 4}
print([(v := d[w]) + v if w in d else 0 for w in 'ab'])
r = (v := d['a']) if 'a' in d else (v := -1)
print(r, v)
def g(m):
    return m is not None and (q := m['k']) > 1 and q < 9
print(g(None), g({'k': 5}), g({'k': 0}))
rows = ['a=1', 'b', 'c=3']
while rows and (row := rows.pop(0)):
    if '=' in row and (value := row.split('=')[1]) and (n := int(value)) > 1:
        print(row, value, n)
print([y for x in [None, 2, 3] if x and (y := x * 2) > 4])
print([y for x in [None, 2, 3] if x and (x > 2 or (z := x) == 2) and (y := x * 2)])
"#;
    assert_eq!(
        python(src),
        [
            "f 0",
            "f 1",
            "b",
            "f 0",
            "0",
            "empty 0",
            "[0, 8]",
            "-1 -1",
            "False True False",
            "c=3 3 3",
            "[6]",
            "[4, 6]",
        ]
    );
}

#[test]
fn a_default_is_worked_out_where_the_function_stands() {
    let src = r#"import os
LIMIT = 5
def f(x, n=LIMIT, m=2 * 3):
    return x + n + m
LIMIT = 9
print(f(1), f(1, 1), f(1, m=0))
def here(x, d=os.getcwd()):
    return d == os.getcwd()
print(here(1))
def calls():
    print('once')
    return 7
def g(a=calls()):
    return a
print(g(), g(), g(1))
def outer(b):
    def inner(x, n=b + 1):
        return x + n
    return inner(1) + inner(1, 1)
print(outer(4), outer(10))
class C:
    def h(self, n=LIMIT * 2):
        return n
print(C().h(), C().h(3))
"#;
    assert_eq!(
        python(src),
        ["12 8 6", "True", "once", "7 7 1", "8 14", "18 3"]
    );
}

#[test]
fn a_line_that_never_runs_stops_nothing() {
    let src = "conn = None\nif conn:\n    conn.close()\n    print(conn.name, conn[0:2])\nxs = []\nif xs:\n    print(xs.split(','))\ntry:\n    conn.close()\nexcept AttributeError as e:\n    print(e)\nfor x in [None, 5]:\n    for f in [lambda v: v.group(1), lambda v: v.name, lambda v: v.append(1), lambda v: v.strip()]:\n        try:\n            f(x)\n        except AttributeError as e:\n            print(e)\nprint('end')\n";
    assert_eq!(
        python(src),
        [
            "'NoneType' object has no attribute 'close'",
            "'NoneType' object has no attribute 'group'",
            "'NoneType' object has no attribute 'name'",
            "'NoneType' object has no attribute 'append'",
            "'NoneType' object has no attribute 'strip'",
            "'int' object has no attribute 'group'",
            "'int' object has no attribute 'name'",
            "'int' object has no attribute 'append'",
            "'int' object has no attribute 'strip'",
            "end",
        ]
    );
}

#[test]
fn an_object_is_compared_with_a_number_by_its_own_method() {
    let src = "class M:\n    def __init__(self, n):\n        self.n = n\n    def __eq__(self, o):\n        return self.n == (o.n if isinstance(o, M) else o)\nprint(M(1) == 1, M(1) == 2, M(1) != 1, 1 == 1, M(2) == M(2))\nfrom decimal import Decimal\nd = Decimal('1.50')\nprint(d == 1.5, 1.5 == d, d != 2, 2 > d, d < 1, d in [1.5], [d] == [1.5], sorted([3, d, 1.75, Decimal(-2)]), max(d, 2), min(1, d))\nprint(sorted([(d, 'b'), (Decimal(1), 'a')])[0][1], sorted([d, Decimal(1)], reverse=True), all([d, Decimal(0)]))\n";
    assert_eq!(
        python(src),
        [
            "True False False True True",
            "True True True True False True True [Decimal('-2'), Decimal('1.50'), 1.75, 3] 2 1",
            "a [Decimal('1.50'), Decimal('1')] False",
        ]
    );
}
