//! Tests for docs/DESIGN_V166.md: over the places of a sequence (`enumerate`, or
//! `range(len(xs))` read as `xs[i]`), a call that also reads the place (`f(i, x)`) is worked
//! out ahead on every core, in the interpreter and in built programs: the functions made
//! for it take the place with the element.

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

/// Every parallel site spread over four threads at once, whatever its size.
const EAGER: &[(&str, &str)] = &[("AHSARE_PAR_EAGER", "1"), ("AHSARE_THREADS", "4")];

const WORK: &str = "def work(i, x):\n    #PURE\n    s = 0\n    for k in range(20):\n        s = (s * 31 + x + i * 7 + k) % 1000003\n    return s\ndef wlen(i, w):\n    #PURE\n    return work(i, len(w))\ndef half(i, n):\n    #PURE\n    return 100 // ((n + i) % 7)\n";

const PROGRAMS: &[&str] = &[
    // enumerate, from 0 and from a start held in a name, texts, under an `if`; places.
    "xs = list(range(400))\nout = []\nfor i, x in enumerate(xs):\n    out.append(work(i, x))\nfirst = 3\nt = 0\nfor i, x in enumerate(xs, first):\n    t += work(i, x)\nws = [\"w\" * (i % 9) for i in range(300)]\nls = []\nfor i, w in enumerate(ws):\n    if i % 3 != 1:\n        ls.append(wlen(i, w))\nps = []\nfor i in range(len(xs)):\n    ps.append(work(i, xs[i]) + i)\nprint(sum(out), t, sum(ls), sum(ps))\n",
    // The body changes the list it walks, by another name too: what the call reads.
    "xs = list(range(300))\nys = xs\nr = []\nfor i in range(len(xs)):\n    r.append(work(i, xs[i]))\n    ys[(i * 7 + 3) % 300] = -i\nq = []\nfor i, x in enumerate(xs):\n    q.append(work(i, x))\n    ys[(i + 1) % 300] += 1\nprint(sum(r), sum(q))\n",
    // An error stops the loop in order.
    "xs = list(range(1, 300))\ngot = []\ntry:\n    for i, x in enumerate(xs):\n        got.append(half(i, x))\nexcept ZeroDivisionError:\n    print(\"stopped after\", len(got))\n",
];

#[test]
fn calls_that_read_the_place_in_the_interpreter_print_what_one_core_prints() {
    let (got, t) = run(&python(&format!("{WORK}{}", PROGRAMS[0])));
    assert_eq!(t.1, 4, "four loops taken");
    assert_eq!(got, single(&python(&format!("{WORK}{}", PROGRAMS[0]))));
    for p in &PROGRAMS[1..] {
        let src = python(&format!("{WORK}{p}"));
        assert_eq!(run(&src).0, single(&src), "{src}");
    }
}

#[test]
fn calls_that_read_the_place_on_every_core_print_what_one_core_prints() {
    if !native_toolchain_ready() {
        return;
    }
    for p in PROGRAMS {
        let src = python(&format!("{WORK}{p}"));
        assert_same_run_env(&src, EAGER);
        assert_same_run_env(&src, &[("AHSARE_THREADS", "1")]);
    }
}
