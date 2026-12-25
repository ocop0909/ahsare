//! Tests for docs/DESIGN_V158.md: a loop whose body changes values in place only straight in
//! a list or map the block made just before it (`out = []` ... `out.append(f(x))`) is worked
//! out as one that changes nothing in place: its elements and captured values need not be
//! plain, in the interpreter and in built programs.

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

const WORK: &str = "class P:\n    def __init__(self, name, age):\n        self.name = name\n        self.age = age\ndef score(p):\n    #PURE\n    h = 0\n    for j in range(20):\n        h = (h * 31 + p.age + len(p.name) + j) % 1000003\n    return h\ndef rowsum(r):\n    #PURE\n    return r[0] * 3 + len(r)\ndef rowbad(r):\n    #PURE\n    return 100 // (r[0] % 7)\npeople = [P(\"n\" + str(i), (i * 7) % 90) for i in range(300)]\nrows = [[i, i + 1] for i in range(300)]\n";

const PROGRAMS: &[&str] = &[
    // Records and lists as elements, a map filled in, a list the block made with values in it.
    "out = []\nfor p in people:\n    out.append(score(p))\nres = []\nfor r in rows:\n    res.append(rowsum(r))\nd = {}\nfor p in people:\n    d[p.name] = score(p)\nacc = [0]\nfor r in rows:\n    acc.append(rowsum(r))\n    acc[0] = len(acc)\nprint(sum(out), sum(res), len(d), sum(d.values()), acc[0])\n",
    // Changes through the list the loop fills, or elsewhere: as before, checked.
    "out = []\nfor p in people:\n    out.append(p)\n    out[-1].age += 1\n    out.append(score(p))\nprint(sum(v for v in out if type(v) == int))\nres = []\nfor r in rows:\n    res.append(rowsum(r))\n    rows[(r[0] + 3) % 300].append(1)\nprint(sum(res))\nal = []\nother = al\nfor r in rows:\n    al.append(rowsum(r))\n    other.append(0)\nprint(len(al))\n",
    // An error stops the loop in order.
    "got = []\ntry:\n    for r in rows:\n        got.append(rowbad(r))\nexcept ZeroDivisionError:\n    print(\"stopped after\", len(got))\n",
];

#[test]
fn own_list_loops_in_the_interpreter_print_what_one_core_prints() {
    for p in PROGRAMS {
        let src = python(&format!("{WORK}{p}"));
        assert_eq!(run(&src), single(&src), "{src}");
    }
}

#[test]
fn own_list_loops_on_every_core_print_what_one_core_prints() {
    if !native_toolchain_ready() {
        return;
    }
    for p in PROGRAMS {
        let src = python(&format!("{WORK}{p}"));
        assert_same_run_env(&src, EAGER);
        assert_same_run_env(&src, &[("AHSARE_THREADS", "1")]);
    }
}
