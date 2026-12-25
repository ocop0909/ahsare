//! Tests for docs/DESIGN_V131.md: a loop `for k, v in pairs:` whose call reads both the key
//! and the value works the call out ahead on every core, with the pair whole as its element,
//! in the interpreter and in built programs; a value is taken only while the loop's pair still
//! holds what it was worked out from.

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

fn dynamic_c(src: &str) -> String {
    let tokens = crate::lexer::lex(src).unwrap();
    let program = crate::parser::parse(&tokens).unwrap();
    crate::checker::check_program(&program).unwrap();
    crate::aot_dyn::emit_dynamic_c99(&program, "t.ahs").unwrap()
}

/// Every parallel site spread over four threads at once, whatever its size.
const EAGER: &[(&str, &str)] = &[("AHSARE_PAR_EAGER", "1"), ("AHSARE_THREADS", "4")];

const WORK: &str = "def work(a, b):\n    #PURE\n    s = len(str(a))\n    for k in range(30):\n        s = (s * 31 + len(str(b)) + k) % 1000003\n    return s\n";

const PROGRAMS: &[&str] = &[
    // A map's pairs; results appended, summed, and under an `if` on the key.
    "d = {\"k\" + str(i): i * 7 for i in range(300)}\nout = []\nfor k, v in d.items():\n    out.append(work(k, v))\nt = 0\nfor k, v in d.items():\n    if len(k) > 3:\n        t += work(v, k)\nprint(len(out), sum(out), t)\n",
    // A list of pairs held in a name whose pairs the body changes ahead of the loop, part by
    // part and whole.
    "rows = [[i, \"t\" * (i % 9)] for i in range(250)]\nres = []\nfor a, b in rows:\n    res.append(work(a, b))\n    if a + 2 < len(rows):\n        rows[a + 2][1] = \"zz\"\n    if a + 5 < len(rows) and a % 4 == 0:\n        rows[a + 5] = [a, \"q\"]\nprint(sum(res))\n",
    // Pairs that hold a list are never worked out ahead; an error stops in order.
    "ps = [[i, [i]] for i in range(100)]\nz = 0\nfor a, b in ps:\n    z += work(a, len(b))\nprint(z)\ndef half(a, b):\n    #PURE\n    return 100 // ((a + b) % 7)\nh = {i: i + 1 for i in range(200)}\ngot = []\ntry:\n    for k, v in h.items():\n        got.append(half(k, v))\nexcept ZeroDivisionError:\n    print(\"stopped after\", len(got))\n",
];

#[test]
fn key_and_value_loops_in_the_interpreter_print_what_one_core_prints() {
    same_both_ways(&format!("{WORK}{}", PROGRAMS[0]), (0, 2));
    same_both_ways(&format!("{WORK}{}", PROGRAMS[1]), (0, 1));
    let (got, _) = run(&python(&format!("{WORK}{}", PROGRAMS[2])));
    assert_eq!(got, single(&python(&format!("{WORK}{}", PROGRAMS[2]))));
}

#[test]
fn key_and_value_loops_on_every_core_print_what_one_core_prints() {
    if !native_toolchain_ready() {
        return;
    }
    for p in PROGRAMS {
        let src = python(&format!("{WORK}{p}"));
        assert_same_run_env(&src, EAGER);
        assert_same_run_env(&src, &[("AHSARE_THREADS", "1")]);
    }
}

#[test]
fn built_key_and_value_loops_work_over_the_pairs() {
    let c = dynamic_c(&python(&format!("{WORK}{}", PROGRAMS[1])));
    assert!(
        c.contains("ahs_par_ready_pairs("),
        "every pair checked plain"
    );
    assert!(
        c.contains("ahs_par_snap_pairs("),
        "the pairs worked from kept"
    );
    assert!(
        c.contains("ahs_par_same_pair("),
        "the loop's pair compared before a value is taken"
    );
    assert!(
        !c.contains("ahs_par_seconds(it"),
        "the pairs whole, not their seconds"
    );
}
