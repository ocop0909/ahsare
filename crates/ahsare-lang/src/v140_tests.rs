//! Tests for docs/DESIGN_V140.md: a loop that makes one call on the `then` side of an `if`
//! and another on its `else` side works both out ahead on every core, as one
//! `a if cond else b`, in the interpreter and in built programs.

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
    let src = python(src);
    let (got, t) = run(&src);
    assert_eq!(t, taken, "taken (comprehensions, loops)\n{src}");
    assert_eq!(got, single(&src), "{src}");
}

/// Every parallel site spread over four threads at once, whatever its size.
const EAGER: &[(&str, &str)] = &[("AHSARE_PAR_EAGER", "1"), ("AHSARE_THREADS", "4")];

const WORK: &str = "def work(n):\n    #PURE\n    s = 0\n    for k in range(30):\n        s = (s * 31 + n + k) % 1000003\n    return s\ndef other(n):\n    #PURE\n    return str(n * 7)[:3]\ndef half(n):\n    #PURE\n    return 100 // (n % 7)\n";

const PROGRAMS: &[&str] = &[
    // Both sides, over a named list and a range, a number on one side and a text on the
    // other; an `elif` whose two sides call; a nested `if` on one side.
    "xs = list(range(400))\nout = []\nfor x in xs:\n    if x % 3 == 0:\n        out.append(work(x))\n    else:\n        out.append(other(x))\nt = 0\nfor x in range(400):\n    if x % 5 == 0:\n        t += 1\n    elif x % 2 == 0:\n        t += work(x)\n    else:\n        t += len(other(x + 1))\nu = []\nfor x in range(400):\n    if x > 100:\n        if x % 4 != 1:\n            u.append(work(x))\n    else:\n        u.append(len(other(x)))\nprint(len(out), out[:4], t, sum(u))\n",
    // The same call on both sides is one call; a call written on both sides of one `if`
    // and again after it is taken as the one call it is.
    "a = []\nfor x in range(300):\n    if x % 2 == 0:\n        a.append(work(x) + 1)\n    else:\n        a.append(work(x + 1))\n    a.append(work(x))\nprint(sum(a))\n",
    // An error on one side stops the loop in order.
    "got = []\ntry:\n    for x in range(300):\n        if x % 2 == 0:\n            got.append(work(x))\n        else:\n            got.append(half(x))\nexcept ZeroDivisionError:\n    print(\"stopped after\", len(got))\n",
];

#[test]
fn two_calls_in_the_interpreter_print_what_one_core_prints() {
    same_both_ways(&format!("{WORK}{}", PROGRAMS[0]), (0, 3));
    same_both_ways(&format!("{WORK}{}", PROGRAMS[1]), (0, 1));
    let src = python(&format!("{WORK}{}", PROGRAMS[2]));
    assert_eq!(run(&src).0, single(&src));
}

#[test]
fn two_calls_on_every_core_print_what_one_core_prints() {
    if !native_toolchain_ready() {
        return;
    }
    for p in PROGRAMS {
        let src = python(&format!("{WORK}{p}"));
        assert_same_run_env(&src, EAGER);
        assert_same_run_env(&src, &[("AHSARE_THREADS", "1")]);
    }
}
