//! Tests for docs/DESIGN_V169.md: the call a loop works out ahead grows to the largest
//! expression around it made on every pass that changes nothing either (`g(r[0]) + g(r[1])`,
//! `f(x) % 10`), so a second call in it is worked out ahead too, in the interpreter and in
//! built programs.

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

const WORK: &str = "class P:\n    def __init__(self, a):\n        self.a = a\ndef work(n):\n    #PURE\n    s = 0\n    for k in range(20):\n        s = (s * 31 + n + k) % 1000003\n    return s\ndef g(p):\n    #PURE\n    return work(p.a)\ndef half(n):\n    #PURE\n    return 100 // (n % 7)\ndef noisy(n):\n    print(\"n\", n)\n    return n\nxs = list(range(1, 300))\nrows = [[P(i), P(i + 1)] for i in range(300)]\n";

const PROGRAMS: &[&str] = &[
    // Two calls in one expression, a builtin around a call, a condition, a sum.
    "out = []\nfor r in rows:\n    out.append(g(r[0]) + g(r[1]))\nt = []\nfor x in xs:\n    t.append(str(work(x) % 10) + str(work(x + 1)))\nc = 0\nfor x in xs:\n    if work(x) % 3 == 1:\n        c += 1\ns = 0\nfor x in xs:\n    s += max(work(x), work(x * 2)) - 1\nprint(sum(out), len(\"\".join(t)), c, s)\n",
    // A call that prints stays where it is; errors in order, from either call.
    "out = []\nfor x in xs:\n    out.append(work(x) + noisy(x % 3))\nprint(sum(out))\ngot = []\ntry:\n    for x in xs:\n        got.append(work(x) + half(x + 3))\nexcept ZeroDivisionError:\n    print(\"stopped after\", len(got))\n",
];

#[test]
fn whole_expressions_in_the_interpreter_print_what_one_core_prints() {
    for p in PROGRAMS {
        let src = python(&format!("{WORK}{p}"));
        assert_eq!(run(&src), single(&src), "{src}");
    }
}

#[test]
fn whole_expressions_on_every_core_print_what_one_core_prints() {
    if !native_toolchain_ready() {
        return;
    }
    for p in PROGRAMS {
        let src = python(&format!("{WORK}{p}"));
        assert_same_run_env(&src, EAGER);
        assert_same_run_env(&src, &[("AHSARE_THREADS", "1")]);
    }
}
