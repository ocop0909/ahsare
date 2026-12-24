//! Tests for docs/DESIGN_V117.md: a `for` loop whose call that changes nothing sits under an
//! `if` runs its condition and its call on every core in the interpreter too, with one core's
//! output and error report.
//!
//! Threads are forced on (`PAR_FORCE`), so even small loops go to threads; each program is
//! compared with the same program whose functions the analysis refuses (`#PURE` becomes a
//! `print` in a branch never taken).

use super::*;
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

const WORK: &str = "def work(n):\n    #PURE\n    s = 0\n    for k in range(30):\n        s = (s * 31 + n + k) % 1000003\n    return s\n";

#[test]
fn a_call_under_an_if_is_worked_out_ahead() {
    same_both_ways(
        &format!("{WORK}t = []\nfor i in range(500):\n    if i % 7 == 2:\n        t.append(work(i))\nprint(len(t), t[:3], sum(t))\n"),
        (0, 1),
    );
}

#[test]
fn a_condition_that_calls_a_function_is_worked_out_ahead_too() {
    same_both_ways(
        &format!("{WORK}def odd(n):\n    #PURE\n    return work(n) % 2 == 1\nc = 0\nfor i in range(300):\n    if odd(i):\n        c += work(i * 3)\nprint(c)\n"),
        (0, 1),
    );
}

#[test]
fn errors_come_in_order_under_an_if() {
    same_both_ways(
        "def bad(n):\n    #PURE\n    return 100 // (n % 9)\nv = 0\ntry:\n    for i in range(1, 300):\n        if i > 3:\n            v += bad(i)\nexcept ZeroDivisionError:\n    print(\"stopped at\", v)\nw = 0\ntry:\n    for i in range(1, 300):\n        if bad(i) > 20:\n            w += bad(i + 1)\nexcept ZeroDivisionError:\n    print(\"condition stopped at\", w)\n",
        (0, 2),
    );
}

#[test]
fn a_condition_on_a_name_the_body_changes_is_not_taken() {
    same_both_ways(
        &format!("{WORK}lim = 3\nt = 0\nfor i in range(200):\n    if i % lim == 0:\n        t += work(i)\n        lim = 3 + t % 2\nprint(t, lim)\n"),
        (0, 0),
    );
}
