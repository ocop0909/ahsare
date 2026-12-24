//! Tests for docs/DESIGN_V110.md: counting words. `m[k] = m.get(k, d) op n` is done in
//! place for a key the map has and for a new one, `split()` of ASCII text scans bytes, and
//! a `for` loop over a list only it holds takes each item instead of copying it.

use crate::aot_dyn_tests::{assert_same_run, native_toolchain_ready};

fn python(src: &str) -> String {
    format!("{src}{}\n", crate::lexer::PYTHON_RULES_LINE)
}

/// `get` gives its own default for a key the map has not, a `Counter` and a `defaultdict`
/// too, and keys that are not text go the long way with the same answer.
const COUNTS: &str = "from collections import Counter, defaultdict
def count(text):
    d = {}
    c = Counter()
    e = defaultdict(list)
    for w in text.split():
        d[w] = d.get(w, 0) + 1
        c[w] = c.get(w, 10) - 2
        e[w] = e.get(w, 3) * 2
    n = Counter()
    for k in [5, 6, 5, '\\x01k', '\\x01k']:
        n[k] = n.get(k, 7) + 1
    return d, dict(c), dict(e), dict(n)
d, c, e, n = count('b a\\tb\\n\\x0bc  a\\x0c b\\r\\n')
print(d)
print(c)
print(e)
print(n)
";

const COUNTS_OUT: &[&str] = &[
    "{'b': 3, 'a': 2, 'c': 1}",
    "{'b': 4, 'a': 6, 'c': 8}",
    "{'b': 24, 'a': 12, 'c': 6}",
    "{5: 9, 6: 8, '\\x01k': 9}",
];

#[test]
fn counts_as_python_does() {
    let run = crate::run_source(&python(COUNTS));
    assert!(run.error.is_none(), "{:?}", run.error);
    assert_eq!(run.stdout, COUNTS_OUT);
}

#[cfg(all(feature = "jit", not(target_arch = "wasm32")))]
#[test]
fn machine_code_counts_as_the_interpreter_does() {
    let run = crate::stack::run_with_profile_stack(|| {
        crate::vmjit::eager(Some(1));
        let run = crate::run_source(&python(COUNTS));
        crate::vmjit::eager(None);
        run
    });
    assert!(run.error.is_none(), "{:?}", run.error);
    assert_eq!(run.stdout, COUNTS_OUT);
}

#[test]
fn built_programs_count_as_the_interpreter_does() {
    if native_toolchain_ready() {
        assert_same_run(&python(COUNTS));
    }
}

/// Whitespace outside ASCII, and the ASCII control characters Python counts as whitespace
/// but `split` here does not, split as before.
#[test]
fn split_finds_the_same_pieces() {
    for text in [
        "",
        " ",
        "a",
        " a  b\t",
        "x\x1cy",
        "é b\u{a0}c\u{2003}d",
        "\t\n\x0b\x0c\r",
        "ab\r\ncd",
    ] {
        let want: Vec<crate::Value> = text
            .split_whitespace()
            .map(|p| crate::Value::Str(crate::Text::from(p)))
            .collect();
        assert_eq!(crate::interpreter::split_text(text, ""), want, "{text:?}");
    }
}

/// A list a loop holds alone gives its items up; one a name holds too keeps them.
#[test]
fn a_loop_takes_only_from_a_list_it_holds_alone() {
    let src = "def f(words):
    out = []
    for w in words:
        out.append(w + '!')
    for w in 'p q'.split():
        out.append(w)
    return out, words
print(f(['a', 'b']))
xs = ['c', 'd']
for w in xs:
    xs.append(w) if len(xs) < 4 else None
print(xs)
";
    let run = crate::run_source(&python(src));
    assert!(run.error.is_none(), "{:?}", run.error);
    assert_eq!(
        run.stdout,
        [
            "(['a!', 'b!', 'p', 'q'], ['a', 'b'])",
            "['c', 'd', 'c', 'd']"
        ]
    );
}
