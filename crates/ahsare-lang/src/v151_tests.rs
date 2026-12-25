//! Tests for docs/DESIGN_V151.md: a `for a, b in zip(xs, ys):` loop whose call works on `a`
//! and `b` works the call out ahead on every core, in the interpreter and in built programs,
//! reading the two lists the front end made for the loop.

use super::*;
use crate::aot_dyn_tests::{assert_same_run_env, native_toolchain_ready};
use std::sync::atomic::Ordering;

fn python(src: &str) -> String {
    format!("{src}{}\n", crate::lexer::PYTHON_RULES_LINE)
}

fn run(src: &str) -> (Result<Vec<String>, String>, (usize, usize)) {
    crate::interpreter::PAR_FORCE.store(true, Ordering::Relaxed);
    let r = match AhsareInterpreter::from_source_keeping_output(src) {
        Ok(interp) => Ok(interp.logs().to_vec()),
        Err((e, logs)) => Err(format!("{logs:?}\n{e}")),
    };
    (r, crate::par::TAKEN.with(std::cell::Cell::get))
}

/// The same program with its functions refused by the analysis (`#PURE` becomes a `print`
/// in a branch never taken), so nothing is worked out ahead.
fn single(src: &str) -> Result<Vec<String>, String> {
    let marked = src.replace("#PURE", "if len([]) > 1:\n        print(\"never\")");
    match AhsareInterpreter::from_source_keeping_output(&marked) {
        Ok(interp) => Ok(interp.logs().to_vec()),
        Err((e, logs)) => Err(format!("{logs:?}\n{e}")),
    }
}

fn same_both_ways(src: &str, taken: (usize, usize)) {
    let (got, t) = run(src);
    assert_eq!(t, taken, "taken (comprehensions, loops)\n{src}");
    assert_eq!(got, single(src), "{src}");
}

/// Every parallel site spread over four threads at once, whatever its size.
const EAGER: &[(&str, &str)] = &[("AHSARE_PAR_EAGER", "1"), ("AHSARE_THREADS", "4")];

const WORK: &str = "def work(n):\n    #PURE\n    s = 0\n    for k in range(30):\n        s = (s * 31 + n + k) % 1000003\n    return s\ndef half(n):\n    #PURE\n    return 100 // (n % 7)\n";

const PROGRAMS: &[&str] = &[
    // Both names, one of them, texts, lists of different lengths, under an `if`.
    "xs = list(range(400))\nys = list(range(5, 300))\nt = 0\nfor a, b in zip(xs, ys):\n    t += work(a + b)\nout = []\nfor a, b in zip(xs, ys):\n    out.append(work(a))\nws = [\"w\" * (i % 9) for i in range(300)]\nls = []\nfor w, n in zip(ws, xs):\n    if n % 3 != 1:\n        ls.append(work(len(w) + n))\nprint(t, len(out), sum(out), sum(ls))\n",
    // The body changes the lists it zips: the loop reads what `zip` read at the start.
    "xs = list(range(300))\nys = list(range(300))\nr = []\nfor a, b in zip(xs, ys):\n    r.append(work(a * b))\n    xs[0] = 9\n    ys.append(1)\nprint(sum(r), len(ys))\n",
    // An error stops the loop in order.
    "got = []\ntry:\n    for a, b in zip(range(300), range(1, 301)):\n        got.append(half(a + b))\nexcept ZeroDivisionError:\n    print(\"stopped after\", len(got))\n",
];

#[test]
fn zip_loops_in_the_interpreter_print_what_one_core_prints() {
    same_both_ways(&python(&format!("{WORK}{}", PROGRAMS[0])), (0, 3));
    same_both_ways(&python(&format!("{WORK}{}", PROGRAMS[1])), (0, 1));
    let src = python(&format!("{WORK}{}", PROGRAMS[2]));
    assert_eq!(run(&src).0, single(&src));
}

#[test]
fn zip_loops_on_every_core_print_what_one_core_prints() {
    if !native_toolchain_ready() {
        return;
    }
    for p in PROGRAMS {
        let src = python(&format!("{WORK}{p}"));
        assert_same_run_env(&src, EAGER);
        assert_same_run_env(&src, &[("AHSARE_THREADS", "1")]);
    }
}
