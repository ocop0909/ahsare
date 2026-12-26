//! Tests for docs/DESIGN_V203.md: a built `for w in text.split():` takes its words one at a
//! time, and `d[k] = d.get(k, dflt) + add` searches the map once, printing what the
//! interpreter prints.

use crate::aot_dyn_tests::{assert_same_run_env, native_toolchain_ready};

fn python(src: &str) -> String {
    format!("{src}{}\n", crate::lexer::PYTHON_RULES_LINE)
}

fn dynamic_c(src: &str) -> String {
    let tokens = crate::lexer::lex(src).unwrap();
    let program = crate::parser::parse(&tokens).unwrap();
    crate::checker::check_program(&program).unwrap();
    crate::aot_dyn::emit_dynamic_c99(&program, "t.ahs").unwrap()
}

const PROGRAMS: &[&str] = &[
    // White space of every kind, `continue`, `break`, a name the loop sets, nested loops.
    "t = \"  alpha beta\\tgamma\\n\\ndelta  \\u00a0eps\\u2003zeta x \"\nout = []\nfor w in t.split():\n    out.append(w)\n    if w == \"gamma\":\n        continue\n    out.append(len(w))\nprint(out)\nn = 0\nfor w in \"\".split():\n    n += 1\nfor w in \"   \".split():\n    n += 1\nprint(n)\ns = \"a b c d e\"\nfor w in s.split():\n    s = \"changed\"\n    if w == \"c\":\n        break\n    print(w, s)\nprint(s)\nfor w in \"x y\".split():\n    for v in \"1 2\".split():\n        print(w + v)\n",
    // Counts: texts, numbers, Floats, texts added, a second name, past 64 bits, a function.
    "d = {}\nfor w in \"a b a c b a\".split():\n    d[w] = d.get(w, 0) + 1\nprint(d)\nd2 = {\"z\": 1.5}\nfor w in \"z y z\".split():\n    d2[w] = d2.get(w, 0) + 1\nprint(d2)\nd3 = {}\nfor w in \"p q p\".split():\n    d3[w] = d3.get(w, \"\") + w\nprint(d3)\ne = {}\nf = e\nfor w in \"k k j\".split():\n    e[w] = e.get(w, 0) + 2\nprint(e, f)\nbig = {}\nfor i in range(3):\n    big[\"n\"] = big.get(\"n\", 9223372036854775806) + 1\nprint(big)\nints = {}\nfor i in [3, 4, 3, 3]:\n    ints[i] = ints.get(i, 0) + 10\nprint(ints)\ndef count(text):\n    c = {}\n    for w in text.split():\n        c[w] = c.get(w, 0) + 1\n    return c\nprint(count(\"one two one\"), count(\"\"))\n",
    // Errors: a value that takes no `+ 1`, a list with no `get`, a number with no `split`.
    "try:\n    bad = {\"a\": [1]}\n    bad[\"a\"] = bad.get(\"a\", 0) + 1\nexcept TypeError:\n    print(\"TypeError\")\ntry:\n    lst = [1, 2]\n    lst[0] = lst.get(0, 0) + 1\nexcept AttributeError:\n    print(\"AttributeError\")\ntry:\n    for w in (5).split():\n        print(w)\nexcept AttributeError:\n    print(\"no split\")\n",
];

#[test]
fn split_loops_take_words_one_at_a_time_and_counts_search_once() {
    let c = dynamic_c(&python(PROGRAMS[0]));
    // The runtime's own definitions aside: what the program's code calls.
    assert_eq!(c.matches("if (!ahs_split_next(").count(), 6, "words one at a time");
    assert_eq!(c.matches("= ahs_m_split0(").count(), 0, "no list of words");
    let c = dynamic_c(&python(PROGRAMS[1]));
    assert_eq!(c.matches("ahs_map_bump(&").count(), 7, "every count in one step");
}

#[test]
fn split_loops_and_counts_print_what_the_interpreter_prints() {
    if !native_toolchain_ready() {
        return;
    }
    for p in PROGRAMS {
        let src = python(p);
        assert_same_run_env(&src, &[("AHSARE_THREADS", "1")]);
        assert_same_run_env(&src, &[("AHSARE_PAR_EAGER", "1"), ("AHSARE_THREADS", "4")]);
    }
}
