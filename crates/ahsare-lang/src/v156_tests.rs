//! Tests for docs/DESIGN_V156.md: a `for i in range(len(xs)):` loop (Ahsare's
//! `for i in 0..xs.len:`) whose call reads `xs[i]` works the call out ahead on every core,
//! in the interpreter and in built programs, from the elements of `xs`, and takes a value
//! only while the call reads the element it was worked out from.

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

const WORK: &str = "def work(n):\n    #PURE\n    s = 0\n    for k in range(30):\n        s = (s * 31 + n + k) % 1000003\n    return s\ndef wlen(w):\n    #PURE\n    return work(len(w))\ndef half(n):\n    #PURE\n    return 100 // (n % 7)\n";

const PROGRAMS: &[&str] = &[
    // Numbers, texts, under an `if`, `i` read elsewhere in the body.
    "xs = list(range(400))\nout = []\nfor i in range(len(xs)):\n    out.append(work(xs[i]))\nws = [\"w\" * (i % 9) for i in range(300)]\nls = []\nfor i in range(len(ws)):\n    if xs[i] % 3 != 1:\n        ls.append(wlen(ws[i]))\nt = 0\nfor i in range(0, len(xs)):\n    t += work(xs[i]) + i\nprint(len(out), sum(out), sum(ls), t)\n",
    // The body changes the list it walks, by another name too: what the call reads.
    "xs = list(range(300))\nys = xs\nr = []\nfor i in range(len(xs)):\n    r.append(work(xs[i]))\n    ys[(i * 7 + 3) % 300] = -i\n    if i % 40 == 9:\n        ys[i + 1] = [1, 2]\n        ys[i + 1] = 5\nprint(sum(r))\n",
    // It shrinks under the loop: the read past its end stops the loop, as on one core.
    "xs = [\"v\" + str(i) * 9 for i in range(300)]\nys = xs\nr = []\ntry:\n    for i in range(len(xs)):\n        r.append(wlen(xs[i]))\n        if i == 9:\n            for _ in range(120):\n                ys.pop()\nexcept IndexError:\n    print(\"stopped after\", len(r))\nprint(sum(r))\n",
    // An error stops the loop in order.
    "xs = list(range(1, 300))\ngot = []\ntry:\n    for i in range(len(xs)):\n        got.append(half(xs[i]))\nexcept ZeroDivisionError:\n    print(\"stopped after\", len(got))\n",
];

#[test]
fn place_loops_in_the_interpreter_print_what_one_core_prints() {
    same_both_ways(&python(&format!("{WORK}{}", PROGRAMS[0])), (0, 3));
    same_both_ways(&python(&format!("{WORK}{}", PROGRAMS[1])), (0, 1));
    same_both_ways(&python(&format!("{WORK}{}", PROGRAMS[2])), (0, 1));
    let src = python(&format!("{WORK}{}", PROGRAMS[3]));
    assert_eq!(run(&src).0, single(&src));
}

#[test]
fn place_loops_in_ahsare_print_what_one_core_prints() {
    let src = "fn work(n):\n    #PURE\n    s = 0\n    for k in 0..30:\n        s = (s * 31 + n + k) % 1000003\n    return s\nxs = [i * 3 for i in 0..400]\nout = []\nfor i in 0..xs.len:\n    out.append(work(xs[i]))\nprint(out.sum)\n";
    same_both_ways(src, (0, 1));
}

#[test]
fn place_loops_on_every_core_print_what_one_core_prints() {
    if !native_toolchain_ready() {
        return;
    }
    for p in PROGRAMS {
        let src = python(&format!("{WORK}{p}"));
        assert_same_run_env(&src, EAGER);
        assert_same_run_env(&src, &[("AHSARE_THREADS", "1")]);
    }
}
