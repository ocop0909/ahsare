//! Tests for docs/DESIGN_V143.md: the interpreter works out ahead the call of Ahsare's own
//! `for k, v in m:` loop over a map when the call works on the value, over the map's values,
//! and takes a value only while the loop's value is the one it was worked out from.

use super::*;
use std::sync::atomic::Ordering;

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

/// Ahsare's `for k, v in m` is written as two loops, one for a map and one for a list of
/// pairs, so a loop taken counts twice.
fn same_both_ways(src: &str, taken: (usize, usize)) {
    let (got, t) = run(src);
    assert_eq!(t, taken, "taken (comprehensions, loops)\n{src}");
    assert_eq!(got, single(src), "{src}");
}

const WORK: &str = "fn work(n):\n    #PURE\n    let s = 0\n    for k in 0..30:\n        s = (s * 31 + n + k) % 1000003\n    return s\n";

#[test]
fn a_map_loop_on_the_value_is_worked_out_ahead() {
    same_both_ways(
        &format!("{WORK}let m = {{}}\nfor i in 0..400:\n    m[\"k\" + str(i)] = i * 3\nlet out = []\nfor k, v in m:\n    out.push(work(v))\nprint(len(out), sum(out))\n"),
        (0, 2),
    );
}

#[test]
fn values_the_body_sets_ahead_are_called_again() {
    same_both_ways(
        &format!("{WORK}let m = {{}}\nfor i in 0..300:\n    m[i] = i\nlet out = []\nfor k, v in m:\n    out.push(work(v))\n    if k + 1 < 300:\n        m[k + 1] = 7\nprint(sum(out))\n"),
        (0, 2),
    );
}

#[test]
fn values_that_are_lists_or_a_call_on_the_key_are_left_alone() {
    let src = format!("{WORK}let w = {{}}\nfor i in 0..200:\n    w[i] = [i]\nlet z = 0\nfor k, v in w:\n    z += work(len(v))\nlet t = 0\nfor k, v in w:\n    t += work(k)\nprint(z, t)\n");
    assert_eq!(run(&src).0, single(&src));
}
