//! Tests for docs/DESIGN_V150.md: a `for i, x in enumerate(xs):` loop whose call works on `x`
//! works the call out ahead on every core, in the interpreter and in built programs, in
//! Python programs and in Ahsare's own; a call that reads `i` is not taken.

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
    // Over a named list, with a start, under an `if` on the value; texts.
    "xs = list(range(400))\nout = []\nfor i, x in enumerate(xs):\n    out.append(work(x))\nt = 0\nfor n, x in enumerate(xs, 1):\n    if x % 3 != 0:\n        t += work(x) + n\nws = [\"w\" * (i % 9) for i in range(300)]\nls = []\nfor i, w in enumerate(ws):\n    ls.append(work(len(w)))\nprint(len(out), sum(out), t, sum(ls))\n",
    // The body changes places ahead of the loop; the call reads `i` (taken since
    // docs/DESIGN_V166.md).
    "xs = list(range(400))\nr = []\nfor i, x in enumerate(xs):\n    r.append(work(x))\n    if i + 2 < len(xs):\n        xs[i + 2] = 7\nq = []\nfor i, x in enumerate(xs):\n    q.append(work(x + i))\nprint(sum(r), sum(q))\n",
    // An error stops the loop in order.
    "got = []\ntry:\n    for i, x in enumerate(range(300)):\n        got.append(half(x + 1))\nexcept ZeroDivisionError:\n    print(\"stopped after\", len(got))\n",
];

#[test]
fn enumerate_loops_in_the_interpreter_print_what_one_core_prints() {
    same_both_ways(&python(&format!("{WORK}{}", PROGRAMS[0])), (0, 3));
    same_both_ways(&python(&format!("{WORK}{}", PROGRAMS[1])), (0, 2));
    let src = python(&format!("{WORK}{}", PROGRAMS[2]));
    assert_eq!(run(&src).0, single(&src));
    // Ahsare's own `enumerate`.
    same_both_ways(
        "fn work(n):\n    #PURE\n    let s = 0\n    for k in 0..30:\n        s = (s * 31 + n + k) % 1000003\n    return s\nlet xs = []\nfor i in 0..400:\n    xs.push(i)\nlet out = []\nfor i, x in enumerate(xs):\n    out.push(work(x))\nprint(len(out), sum(out))\n",
        (0, 1),
    );
}

#[test]
fn enumerate_loops_on_every_core_print_what_one_core_prints() {
    if !native_toolchain_ready() {
        return;
    }
    for p in PROGRAMS {
        let src = python(&format!("{WORK}{p}"));
        assert_same_run_env(&src, EAGER);
        assert_same_run_env(&src, &[("AHSARE_THREADS", "1")]);
    }
}
