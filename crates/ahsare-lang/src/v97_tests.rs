//! What stopped an agent that was told nothing about Ahsare but "run your Python with it"
//! (docs/DESIGN_V97.md).

fn python(src: &str) -> Vec<String> {
    let run = crate::run_source(&format!("{src}{}\n", crate::lexer::PYTHON_RULES_LINE));
    assert!(run.error.is_none(), "{src}\n{:?}", run.error);
    run.stdout
}

/// The answers beside the program are CPython's.
#[test]
fn a_defaultdict_keeps_its_default_wherever_it_goes() {
    let wanted: Vec<&str> = include_str!("default_maps.out").lines().collect();
    let got = python(include_str!("default_maps.py")).join("\n");
    let got: Vec<&str> = got.lines().collect();
    for (k, line) in wanted.iter().enumerate() {
        assert_eq!(got.get(k), Some(line), "line {}", k + 1);
    }
    assert_eq!(got.len(), wanted.len());
}

#[test]
fn a_key_is_put_in_only_when_it_is_read() {
    let src = "from collections import defaultdict\ng = defaultdict(list)\nif 'a' in g and g['a']:\n    print('no')\nx = g['b'] if 'b' in g else 0\nprint(len(g), x)\nif g['c'] or g['d']:\n    print('no')\nprint(sorted(g))\n";
    assert_eq!(python(src), ["0 0", "['c', 'd']"]);
}

#[test]
fn an_error_in_a_python_program_speaks_of_python() {
    let shown = |src: &str| {
        let src = format!("{src}{}\n", crate::lexer::PYTHON_RULES_LINE);
        let run = crate::run_source(&src);
        run.error.expect("an error")
    };
    let import = format!("{:?}", shown("import nowhere\nprint(1)\n"));
    assert!(
        import.contains("Ahsare has no module `nowhere`"),
        "{import}"
    );
    let missing = format!("{:?}", shown("import os\nprint(os.setxattr('a'))\n"));
    assert!(
        missing.contains("`os.setxattr` is not in Ahsare's library; `os` has: "),
        "{missing}"
    );
}

#[test]
fn a_method_is_never_the_function_of_its_name() {
    let src = "def add(m, k):\n    m.append(k)\nclass S:\n    def __init__(self):\n        self.n = []\n    def add(self, k, v):\n        self.n.append((k, v))\nmany = {'a': S()}\nmany['a'].add('k', 1)\ns = S()\ns.add(1, 2)\nadd(s.n, 3)\nprint(many['a'].n, s.n)\n";
    assert_eq!(python(src), ["[('k', 1)] [(1, 2), 3]"]);
}

#[test]
fn the_name_of_an_error_is_its_own_only_in_its_handler() {
    let src = "class P:\n    def __init__(self, name):\n        self.name = name\ndef f():\n    try:\n        int('x')\n    except Exception as e:\n        return [type(e).__name__, e.args, [e.name for e in [P('q')]]]\nprint(f())\nfor e in [P('a')]:\n    print(e.name)\nprint([e.name for e in [P('b')]])\ntry:\n    raise ValueError('one', 2)\nexcept ValueError as e:\n    print(e.args, [str(e) for _ in range(1)])\n";
    assert_eq!(
        python(src),
        [
            "['ValueError', (\"invalid literal for int() with base 10: 'x'\",), ['q']]",
            "a",
            "['b']",
            "('one', 2) [\"('one', 2)\"]",
        ]
    );
}

#[test]
fn counters_are_added_and_compared_by_their_counts() {
    let src = "from collections import Counter\na = Counter(\"aab\")\nb = Counter(\"bcc\")\nprint(a + b, a - b, b - a)\nprint(sorted((a | b).items()), sorted((a & b).items()))\na += b\na -= Counter(\"a\")\nprint(a, a[\"none\"])\ndef total(xs):\n    t = Counter()\n    for x in xs:\n        t += Counter(x)\n    return t\nprint(total([\"ab\", \"bc\", \"bb\"]).most_common())\n";
    assert_eq!(
        python(src),
        [
            "Counter({'a': 2, 'b': 2, 'c': 2}) Counter({'a': 2}) Counter({'c': 2})",
            "[('a', 2), ('b', 1), ('c', 2)] [('b', 1)]",
            "Counter({'b': 2, 'c': 2, 'a': 1}) 0",
            "[('b', 4), ('a', 1), ('c', 1)]",
        ]
    );
}

/// docs/DESIGN_V98.md.
#[test]
fn a_program_that_ends_itself_can_be_kept_from_it() {
    let src = r#"import sys
def f(x):
    try:
        if x == 1:
            sys.exit(3)
        if x == 2:
            raise SystemExit("bad")
        if x == 3:
            sys.exit()
        return "ok"
    except SystemExit as e:
        return ("code", e.code)
print(f(0), f(1), f(2), f(3))
try:
    try:
        sys.exit(4)
    except Exception:
        print("no")
    finally:
        print("fin")
except SystemExit:
    print("yes")
"#;
    assert_eq!(
        python(src),
        [
            "ok ('code', 3) ('code', 'bad') ('code', None)",
            "fin",
            "yes"
        ]
    );
    let left = "import sys\ntry:\n    sys.exit(5)\nexcept (ValueError, SystemExit) as e:\n    print(e.code)\nsys.exit(4)\n";
    let run = crate::run_source(&format!("{left}{}\n", crate::lexer::PYTHON_RULES_LINE));
    assert_eq!((run.exit_status, run.error.is_none()), (Some(4), true));
    assert_eq!(run.stdout, ["5"]);
}

#[test]
fn the_least_of_nothing_is_a_value_error() {
    let src = "try:\n    max([])\nexcept ValueError as e:\n    print(e)\ntry:\n    min([])\nexcept ValueError as e:\n    print(e)\n";
    assert_eq!(
        python(src),
        [
            "max() iterable argument is empty",
            "min() iterable argument is empty",
        ]
    );
}

#[test]
fn another_name_for_counter_and_what_sys_and_stat_say() {
    let src = "import collections, stat, sys\nC = collections.Counter\nprint(C('aab'), C(x for x in 'zz')['z'])\nprint(stat.filemode(0o100644), stat.filemode(0o41777), stat.filemode(0o120777), stat.filemode(0o104711))\nprint(sys.version_info >= (3, 8), sys.version_info[0], sys.byteorder)\n";
    assert_eq!(
        python(src),
        [
            "Counter({'a': 2, 'b': 1}) 2",
            "-rw-r--r-- drwxrwxrwt lrwxrwxrwx -rws--x--x",
            "True 3 little",
        ]
    );
}
