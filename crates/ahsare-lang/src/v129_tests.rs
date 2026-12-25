//! Tests for docs/DESIGN_V129.md: the interpreter works out ahead the call of a loop over a
//! list held in a name whose body changes values in place (`out.append(f(x))`), and of
//! `for k, v in d.items()` on the value, taking a value only while the loop's element is the
//! one it was worked out from; loops of a few written passes are not taken.
//!
//! Threads are forced on (`PAR_FORCE`); each program is compared with the same program whose
//! functions the analysis refuses (`#PURE` becomes a `print` in a branch never taken).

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
fn a_loop_over_a_named_list_that_appends_is_worked_out_ahead() {
    same_both_ways(
        &format!("{WORK}xs = list(range(400))\nout = []\nfor x in xs:\n    out.append(work(x))\nprint(len(out), out[:3], sum(out))\n"),
        (0, 1),
    );
}

#[test]
fn slots_the_body_changes_ahead_are_called_again() {
    same_both_ways(
        &format!("{WORK}nums = list(range(400))\nres = []\nk = 0\nfor x in nums:\n    res.append(work(x))\n    k += 1\n    if k < 400 and k % 3 == 0:\n        nums[k] = 7\nprint(sum(res))\n"),
        (0, 1),
    );
}

#[test]
fn item_loops_work_on_the_value() {
    same_both_ways(
        &format!("{WORK}d = {{\"k\" + str(i): i * 7 for i in range(300)}}\nr = []\nfor k, v in d.items():\n    r.append(work(v))\nprint(len(r), sum(r))\nrows = [[i, i * 3] for i in range(250)]\nt = []\nfor a, b in rows:\n    t.append(work(b))\n    if a + 2 < len(rows):\n        rows[a + 2][1] = 5\nprint(sum(t))\n"),
        // Each `for k, v in` is written as a loop for a map and one for a list of pairs,
        // and both are taken since the interpreter walks maps too (DESIGN_V141).
        (0, 4),
    );
}

#[test]
fn errors_come_in_order_in_a_checked_loop() {
    same_both_ways(
        "def half(x):\n    #PURE\n    return 100 // (x % 7)\nvals = [i + 1 for i in range(200)]\ngot = []\ntry:\n    for v in vals:\n        got.append(half(v))\nexcept ZeroDivisionError:\n    print(\"stopped after\", len(got))\n",
        (0, 1),
    );
}

#[test]
fn a_loop_of_a_few_written_passes_is_not_taken() {
    same_both_ways(
        &format!("{WORK}t = 0\nfor i in range(3):\n    t += work(i)\nfor x in [1, 2, 3]:\n    t += work(x)\nprint(t)\n"),
        (0, 0),
    );
}
