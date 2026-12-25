//! Tests for docs/DESIGN_V155.md: worker threads are kept between parallel jobs, in the
//! interpreter and in built programs, so a program that spreads many small jobs gives the
//! same output as on one thread, also when some of the jobs stop with an error.

use super::*;
use crate::aot_dyn_tests::{assert_same_run_env, native_toolchain_ready};
use std::sync::atomic::Ordering;

fn python(src: &str) -> String {
    format!("{src}{}\n", crate::lexer::PYTHON_RULES_LINE)
}

fn run(src: &str) -> Result<Vec<String>, String> {
    crate::interpreter::PAR_FORCE.store(true, Ordering::Relaxed);
    match AhsareInterpreter::from_source_keeping_output(src) {
        Ok(interp) => Ok(interp.logs().to_vec()),
        Err((e, logs)) => Err(format!("{logs:?}\n{e}")),
    }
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

const WORK: &str = "def f(i, j):\n    #PURE\n    s = 0\n    for k in range(20):\n        s = (s * 31 + i * j + k) % 1000003\n    return s\ndef g(i, j):\n    #PURE\n    return 100 // ((i + j) % 13)\n";

const PROGRAMS: &[&str] = &[
    // A table built a row at a time, a comprehension per row, and rows that stop with an
    // error part of the way, caught, between rows that do not.
    "grid = []\nfor i in range(120):\n    row = []\n    for j in range(40):\n        row.append(f(i, j))\n    grid.append(row)\nt = [sum([f(i, j) for j in range(40)]) for i in range(60)]\nbad = 0\nfor i in range(60):\n    try:\n        r = []\n        for j in range(30):\n            r.append(g(i, j))\n        bad += len(r)\n    except ZeroDivisionError:\n        bad += 1000\nprint(sum(sum(r) for r in grid), sum(t), bad)\n",
];

#[test]
fn many_small_jobs_in_the_interpreter_print_what_one_core_prints() {
    for p in PROGRAMS {
        let src = python(&format!("{WORK}{p}"));
        for _ in 0..3 {
            assert_eq!(run(&src), single(&src), "{src}");
        }
    }
}

#[test]
fn many_small_jobs_on_every_core_print_what_one_core_prints() {
    if !native_toolchain_ready() {
        return;
    }
    for p in PROGRAMS {
        let src = python(&format!("{WORK}{p}"));
        assert_same_run_env(&src, EAGER);
        assert_same_run_env(&src, &[("AHSARE_THREADS", "1")]);
    }
}
