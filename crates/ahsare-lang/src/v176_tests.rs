//! Tests for docs/DESIGN_V176.md: a counted `while` (`i = 0; while i < len(xs): ..; i += 1`)
//! whose loop would be taken as a `for` runs as that loop on every core, with the original
//! kept for counts that are not whole numbers, and leaves its count where the `while` does.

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

const EAGER: &[(&str, &str)] = &[("AHSARE_PAR_EAGER", "1"), ("AHSARE_THREADS", "4")];

const WORK: &str = "def work(x):\n    #PURE\n    s = 0\n    for k in range(20):\n        s = (s * 31 + x + k) % 1000003\n    return s\ndef half(n):\n    #PURE\n    return 100 // (n % 7)\n";

const PROGRAMS: &[&str] = &[
    // To the length of a list, to a name, `<=`, `i = i + 1`, inside a function.
    "xs = list(range(400))\nout = []\ni = 0\nwhile i < len(xs):\n    out.append(work(xs[i]))\n    i += 1\nn = 300\nt = 0\nj = 5\nwhile j <= n:\n    t += work(j)\n    j = j + 1\ndef f(ys):\n    r = []\n    k = 0\n    while k < len(ys):\n        r.append(work(ys[k]))\n        k += 1\n    return sum(r), k\nprint(sum(out), i, t, j, f(xs))\n",
    // No pass, a count already past the end, a count that is no whole number.
    "xs = list(range(50))\nout = []\ni = 60\nwhile i < len(xs):\n    out.append(work(xs[i]))\n    i += 1\nk = 0.5\nwhile k < 40:\n    out.append(work(int(k)))\n    k += 1\nprint(i, k, len(out), sum(out))\n",
    // An error stops the loop in order and leaves the count at the failing pass.
    "got = []\ni = 1\ntry:\n    while i < 300:\n        got.append(half(i))\n        i += 1\nexcept ZeroDivisionError:\n    print(\"stopped at\", i, len(got))\n",
    // A loop whose first line sets a name from its own and whose call reads both.
    "xs = list(range(300))\nout = []\nfor k in range(len(xs)):\n    i = k\n    out.append(work(xs[k]) + i)\nprint(sum(out), i)\n",
];

#[test]
fn counted_whiles_in_the_interpreter_print_what_one_core_prints() {
    let (got, t) = run(&python(&format!("{WORK}{}", PROGRAMS[0])));
    // Each in two forms, from 0 and from another count (docs/DESIGN_V197.md).
    assert_eq!(t.1, 6, "three loops taken");
    assert_eq!(got, single(&python(&format!("{WORK}{}", PROGRAMS[0]))));
    for p in &PROGRAMS[1..] {
        let src = python(&format!("{WORK}{p}"));
        assert_eq!(run(&src).0, single(&src), "{src}");
    }
}

#[test]
fn a_while_that_leaves_or_changes_its_end_stays_as_written() {
    for p in [
        // `continue` would skip the count.
        "xs = list(range(100))\nout = []\ni = 0\nwhile i < len(xs):\n    if i % 3 == 0:\n        i += 1\n        continue\n    out.append(work(xs[i]))\n    i += 1\nprint(sum(out))\n",
        // The list it counts to grows.
        "xs = list(range(100))\ni = 0\nwhile i < len(xs):\n    if i < 50:\n        xs.append(work(i))\n    i += 1\nprint(len(xs))\n",
        // The count moves in the body.
        "xs = list(range(100))\nout = []\ni = 0\nwhile i < len(xs):\n    out.append(work(xs[i]))\n    if i == 7:\n        i += 2\n    i += 1\nprint(sum(out))\n",
    ] {
        let src = python(&format!("{WORK}{p}"));
        let (got, t) = run(&src);
        assert_eq!(t.1, 0, "{src}");
        assert_eq!(got, single(&src), "{src}");
    }
}

#[test]
fn counted_whiles_built_print_what_the_interpreter_prints() {
    if !native_toolchain_ready() {
        return;
    }
    for p in PROGRAMS {
        let src = python(&format!("{WORK}{p}"));
        assert_same_run_env(&src, EAGER);
        assert_same_run_env(&src, &[("AHSARE_THREADS", "1")]);
    }
}
