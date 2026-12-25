//! Tests for docs/DESIGN_V120.md: a built program's `for x in xs:` loop over a list (not
//! only over a range) works its call out ahead on every core, with one core's output.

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

/// Every parallel site spread over four threads at once, whatever its size.
const EAGER: &[(&str, &str)] = &[("AHSARE_PAR_EAGER", "1"), ("AHSARE_THREADS", "4")];

const WORK: &str = "def work(n):\n    s = 0\n    for k in range(50):\n        s = (s * 31 + n + k) % 1000003\n    return s\n";

const PROGRAMS: &[&str] = &[
    // A list read from a script name, a list made on the loop line, a list of texts.
    "xs = [i * 3 for i in range(300)]\nt = 0\nfor x in xs:\n    t += work(x)\nbest = 0\nfor x in sorted(xs, reverse=True):\n    r = work(x)\n    if r > best:\n        best = r\nn = 0\nfor w in [str(i) for i in range(200)]:\n    n += work(len(w) * 7)\nprint(t, best, n)\n",
    // A call under an `if`, and a list of lists whose element the call reads.
    "rows = [[i, i + 1, i * 2] for i in range(250)]\nu = 0\nfor r in rows:\n    if r[0] % 3 == 1:\n        u += work(r[2])\nprint(u)\n",
    // Errors in order: an element of the wrong kind stops the loop where one core stops it.
    "def half(x):\n    return 100 // (x % 7)\nvals = [i + 1 for i in range(200)]\nv = 0\ntry:\n    for x in vals:\n        v += half(x)\nexcept ZeroDivisionError:\n    print(\"stopped at\", v)\nmixed = [1, 2, 3, \"a\", 5]\ntry:\n    for x in mixed:\n        v += work(x)\nexcept Exception as e:\n    print(\"caught\", v)\n",
    // The body changes, in place, an element the loop reaches later: lists as elements are
    // never worked out ahead.
    "def first(r):\n    return work(r[0])\nrows = [[i] for i in range(300)]\nout = []\ni = 0\nfor x in list(rows):\n    out.append(first(x))\n    i += 1\n    if i < 300:\n        rows[i][0] = 7\nprint(sum(out))\n",
    // An empty list and a list of one.
    "for x in []:\n    print(work(x))\nfor x in [5]:\n    print(work(x))\n",
];

#[test]
fn list_loops_on_every_core_print_what_one_core_prints() {
    if !native_toolchain_ready() {
        return;
    }
    for p in PROGRAMS {
        let src = python(&format!("{WORK}{p}"));
        assert_same_run_env(&src, EAGER);
        assert_same_run_env(&src, &[("AHSARE_THREADS", "1")]);
    }
}

#[test]
fn list_loops_are_taken() {
    let c = dynamic_c(&python(&format!("{WORK}{}", PROGRAMS[0])));
    assert_eq!(c.matches("ahs_par_window(it").count(), 3, "three list loops");
    let c = dynamic_c(&python(&format!("{WORK}{}", PROGRAMS[1])));
    assert!(c.contains("f_____par__lcond__"), "the `if` worked out ahead");
}

#[test]
fn a_list_loop_works_ahead_only_over_plain_elements() {
    let c = dynamic_c(&python(&format!("{WORK}{}", PROGRAMS[0])));
    // Records of plain values too where the body changes nothing in place
    // (docs/DESIGN_V157.md).
    assert!(
        c.contains("ahs_par_ready_items(it") || c.contains("ahs_par_ready_items_deep(it"),
        "elements checked before threads read them"
    );
}

#[test]
fn a_loop_that_changes_an_element_in_place_never_works_it_out_ahead() {
    // The body appends to a list that is an element of the list the loop walks, so the
    // call could see an element the body changed: lists as elements are never worked out
    // ahead (since docs/DESIGN_V125.md the loop is compiled with that check at run time).
    let src = python(&format!(
        "{WORK}xs = [[1], [2], [3]]\nfor x in xs:\n    xs[0].append(work(len(x)))\nprint(xs)\n"
    ));
    let c = dynamic_c(&src);
    assert!(!c.contains("ahs_par_window(it") || c.contains("ahs_par_ready_items(it"));
    if native_toolchain_ready() {
        assert_same_run_env(&src, EAGER);
    }
}
