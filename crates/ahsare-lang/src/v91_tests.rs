//! Tests for docs/DESIGN_V91.md: Python generators that never end, walked with `for` and
//! `break`, `enumerate`, `zip`, `islice` and `next`, and `itertools.count` and `cycle`.

use crate::aot_dyn_tests::{assert_same_run, native_toolchain_ready};

fn python(src: &str) -> String {
    format!("{src}{}\n", crate::lexer::PYTHON_RULES_LINE)
}

const SRC: &str = "from itertools import count, cycle, islice\ndef fib():\n    a, b = 0, 1\n    while True:\n        yield a\n        a, b = b, a + b\ndef primes():\n    found = []\n    n = 2\n    while True:\n        if all(n % p for p in found):\n            found.append(n)\n            yield n\n        n += 1\ndef evens(start):\n    for x in count(start):\n        if x % 2 == 0:\n            yield x\ntotal = 0\nfor i, p in enumerate(primes()):\n    if i >= 100:\n        break\n    total += p\nprint(total)\nprint(list(islice(fib(), 15)), next(fib()), list(islice(primes(), 3, 8)))\nfor x in fib():\n    if x > 1000:\n        break\n    if x % 2:\n        continue\n    print(x, end=\" \")\nprint()\nfor k, c in zip(range(7), cycle(\"abc\")):\n    print(k, c, end=\"; \")\nprint()\nfor x in count(10, 5):\n    if x > 40:\n        break\n    for y in range(2):\n        if y == 1:\n            break\n        print(x, y, end=\" \")\nprint()\nprint(list(islice(evens(7), 4)), sum(islice(count(), 10)))\ndef take(n, it):\n    out = []\n    for x in it:\n        if len(out) == n:\n            break\n        out.append(x)\n    return out\nprint(take(3, [1, 2, 3, 4]))\n";

#[test]
fn generators_that_never_end_give_what_their_callers_take() {
    let out = crate::run_source(&python(SRC)).stdout;
    assert_eq!(
        out,
        [
            "24133",
            "[0, 1, 1, 2, 3, 5, 8, 13, 21, 34, 55, 89, 144, 233, 377] 0 [7, 11, 13, 17, 19]",
            "0 2 8 34 144 610 ",
            "0 a; 1 b; 2 c; 3 a; 4 b; 5 c; 6 a; ",
            "10 0 15 0 20 0 25 0 30 0 35 0 40 0 ",
            "[8, 10, 12, 14] 45",
            "[1, 2, 3]",
        ]
    );
}

#[test]
fn built_programs_walk_them_as_the_interpreter_does() {
    if !native_toolchain_ready() {
        return;
    }
    assert_same_run(&python(SRC));
}

#[test]
fn taking_all_of_one_is_an_error_not_a_hang() {
    let src = python("from itertools import count\nprint(sum(count()))\n");
    let r = crate::run_source(&src);
    let error = format!("{:?}", r.error);
    assert!(error.contains("never ends"), "{error}");
}

const KEPT: &str = "from itertools import count, islice\ndef fib():\n    a, b = 0, 1\n    while True:\n        yield a\n        a, b = b, a + b\ngen = fib()\nprint(next(gen), next(gen), next(gen))\nfor _ in range(3):\n    print(next(gen), end=\" \")\nprint()\nprint(list(islice(gen, 4)))\nfor x in gen:\n    if x > 1000:\n        break\n    print(x, end=\" \")\nprint()\nprint(next(gen))\nids = count(100)\nprint(next(ids), next(ids))\nc = count(1, 2)\npairs = []\nfor v in c:\n    if v > 9:\n        break\n    pairs.append(v)\nprint(pairs, next(c))\n";

#[test]
fn a_generator_kept_in_a_name_goes_on_where_it_stopped() {
    let out = crate::run_source(&python(KEPT)).stdout;
    assert_eq!(
        out,
        [
            "0 1 1",
            "2 3 5 ",
            "[8, 13, 21, 34]",
            "55 89 144 233 377 610 987 ",
            "2584",
            "100 101",
            "[1, 3, 5, 7, 9] 13",
        ]
    );
}

#[test]
fn a_bare_return_after_a_condition_ends_the_generator_with_what_it_yielded() {
    let src = python(
        "def count(n):\n    i = 0\n    while True:\n        if i >= n: return\n        yield i; i += 1\nprint([v for v in count(3)])\n",
    );
    assert_eq!(crate::run_source(&src).stdout, ["[0, 1, 2]"]);
}
