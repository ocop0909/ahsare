//! Tests for docs/DESIGN_V134.md: a loop whose call sits under an `if` inside an `if`, or on
//! the `else` side of an `if` (an `elif` too), works the call out ahead on every core with
//! the conditions joined as its guard, in the interpreter and in built programs.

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

const WORK: &str = "def work(n):\n    #PURE\n    s = 0\n    for k in range(30):\n        s = (s * 31 + n + k) % 1000003\n    return s\ndef half(n):\n    #PURE\n    return 100 // (n % 7)\n";

const PROGRAMS: &[&str] = &[
    // Two and three `if`s deep, over a range and over a list held in a name.
    "xs = list(range(400))\nout = []\nfor x in xs:\n    if x % 2 == 0:\n        if x % 3 != 1:\n            out.append(work(x))\nt = 0\nfor x in range(400):\n    if x > 3:\n        if x % 5 != 0:\n            if x % 7 != 2:\n                t += work(x)\nprint(len(out), sum(out), t)\n",
    // The `else` side and an `elif`, a condition that reads what the body changes.
    "t = 0\nc = 0\nfor x in range(400):\n    if x % 5 == 0:\n        c += 1\n    else:\n        t += work(x)\nr = []\nfor x in range(400):\n    if x % 4 == 0:\n        r.append(0)\n    elif x % 3 == 1:\n        r.append(work(x + 1))\n    else:\n        r.append(-1)\nu = 0\nk = 0\nfor x in range(400):\n    if k % 3 == 0:\n        k += 1\n    else:\n        u += work(x)\n        k += 2\nprint(t, c, sum(r), u, k)\n",
    // An error under the inner `if` stops the loop in order.
    "got = []\ntry:\n    for x in range(300):\n        if x > 10:\n            if x % 2 == 1:\n                got.append(half(x))\nexcept ZeroDivisionError:\n    print(\"stopped after\", len(got))\ngot2 = []\ntry:\n    for x in range(300):\n        if x < 3:\n            got2.append(0)\n        else:\n            got2.append(half(x))\nexcept ZeroDivisionError:\n    print(\"stopped after\", len(got2))\n",
];

#[test]
fn calls_under_nested_ifs_in_the_interpreter_print_what_one_core_prints() {
    same_both_ways(&format!("{WORK}{}", PROGRAMS[0]), (0, 2));
    same_both_ways(&format!("{WORK}{}", PROGRAMS[1]), (0, 2));
    let src = python(&format!("{WORK}{}", PROGRAMS[2]));
    assert_eq!(run(&src).0, single(&src));
}

#[test]
fn calls_under_nested_ifs_on_every_core_print_what_one_core_prints() {
    if !native_toolchain_ready() {
        return;
    }
    for p in PROGRAMS {
        let src = python(&format!("{WORK}{p}"));
        assert_same_run_env(&src, EAGER);
        assert_same_run_env(&src, &[("AHSARE_THREADS", "1")]);
    }
}
