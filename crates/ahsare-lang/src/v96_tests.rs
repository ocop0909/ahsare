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
    assert_eq!(python(src), ["3", "[3]", "[6, 7]", "2", "5", "{3: 1, 6: 1}"]);
    let run = crate::run_source("for _, _, x in [[1, 2, 3]]:\n    print(x)\n");
    assert_eq!(run.stdout, ["3"]);
}
