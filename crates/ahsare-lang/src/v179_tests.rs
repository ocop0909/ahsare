//! Tests for docs/DESIGN_V179.md: a built program's counted `while` whose loop would be
//! taken as a `for` runs as that loop on every core, with one core's output, and keeps the
//! `while` for counts that are not whole numbers.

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

const WORK: &str = "def work(n):\n    s = 0\n    for k in range(50):\n        s = (s * 31 + n + k) % 1000003\n    return s\ndef half(n):\n    return 100 // (n % 7)\n";

const PROGRAMS: &[&str] = &[
    // To a list's length, to a name with `<=`, inside a function.
    "xs = list(range(400))\nout = []\ni = 0\nwhile i < len(xs):\n    out.append(work(xs[i]))\n    i += 1\nn = 300\nt = 0\nj = 5\nwhile j <= n:\n    t += work(j)\n    j = j + 1\ndef f(ys):\n    r = []\n    k = 0\n    while k < len(ys):\n        r.append(work(ys[k]))\n        k += 1\n    return sum(r), k\nprint(sum(out), i, t, j, f(xs))\n",
    // No pass, a count of 0.5, an error part way.
    "xs = list(range(50))\nout = []\ni = 60\nwhile i < len(xs):\n    out.append(work(xs[i]))\n    i += 1\nk = 0.5\nwhile k < 40:\n    out.append(work(int(k)))\n    k += 1\ngot = []\nm = 1\ntry:\n    while m < 300:\n        got.append(half(m))\n        m += 1\nexcept ZeroDivisionError:\n    print(\"stopped at\", m, len(got))\nprint(i, k, len(out), sum(out))\n",
];

#[test]
fn counted_whiles_are_built_as_loops_worked_out_ahead() {
    let c = dynamic_c(&python(&format!("{WORK}{}", PROGRAMS[0])));
    // Each in two forms: from 0 over the places of its list, from another count over the
    // range (docs/DESIGN_V197.md).
    let forms = c.matches("ahs_par_window((size_t)").count() + c.matches("ahs_par_upto((size_t)").count();
    assert_eq!(forms, 6, "three loops");
}

#[test]
fn counted_whiles_on_every_core_print_what_one_core_prints() {
    if !native_toolchain_ready() {
        return;
    }
    for p in PROGRAMS {
        let src = python(&format!("{WORK}{p}"));
        assert_same_run_env(&src, EAGER);
        assert_same_run_env(&src, &[("AHSARE_THREADS", "1")]);
    }
}
