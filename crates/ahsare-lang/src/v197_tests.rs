//! Tests for docs/DESIGN_V197.md: a counted `while` from 0 whose call reads one sequence at
//! the count walks that sequence's places, as `for i in range(len(xs))` does, and a `for`
//! to any end does so too; one core's output either way.

use super::*;
use crate::aot_dyn_tests::{assert_same_run_env, native_toolchain_ready};
use std::sync::atomic::Ordering;

fn python(src: &str) -> String {
    format!("{src}{}\n", crate::lexer::PYTHON_RULES_LINE)
}

fn dynamic_c(src: &str) -> String {
    let tokens = crate::lexer::lex(src).unwrap();
    let program = crate::parser::parse(&tokens).unwrap();
    crate::checker::check_program(&program).unwrap();
    crate::aot_dyn::emit_dynamic_c99(&program, "t.ahs").unwrap()
}

fn run(src: &str, force: bool) -> Result<Vec<String>, String> {
    crate::interpreter::PAR_FORCE.store(force, Ordering::Relaxed);
    let out = match AhsareInterpreter::from_source_keeping_output(src) {
        Ok(interp) => Ok(interp.logs().to_vec()),
        Err((e, logs)) => Err(format!("{logs:?}\n{e}")),
    };
    crate::interpreter::PAR_FORCE.store(false, Ordering::Relaxed);
    out
}

/// The same program with its functions refused by the analysis (`#PURE` becomes a `print`
/// in a branch never taken), so nothing goes side by side.
fn single(src: &str) -> Result<Vec<String>, String> {
    run(&src.replace("#PURE", "if len([]) > 1:\n        print(\"never\")"), false)
}

const EAGER: &[(&str, &str)] = &[("AHSARE_PAR_EAGER", "1"), ("AHSARE_THREADS", "4")];

const WORK: &str = "def score(w):\n    #PURE\n    t = 0\n    for ch in w * 20:\n        if ch in \"aeiou\":\n            t += ord(ch)\n        else:\n            t -= 1\n    return t\n";

const PROGRAMS: &[&str] = &[
    // From 0 to the length, to a name, from 3, a `for` to a name.
    "ws = [\"w\" + str(i * 7919 % 10007) + \"aeiobcd\"[i % 7:] for i in range(400)]\nout = []\ni = 0\nwhile i < len(ws):\n    out.append(score(ws[i]))\n    i += 1\nn = len(ws)\nbest = 0\nj = 0\nwhile j < n:\n    s = score(ws[j][::-1])\n    if s > best:\n        best = s\n    j += 1\nk = 3\nt = 0\nwhile k < n:\n    t += score(ws[k])\n    k += 1\nm = 300\nr = []\nfor q in range(m):\n    r.append(score(ws[q]))\nprint(sum(out), best, t, sum(r), i, j, k)\n",
    // An end past the list: the place past it fails as on one core.
    "ws = [\"ab\" * (i % 5 + 1) for i in range(200)]\nout = []\ni = 0\ntry:\n    while i < 250:\n        out.append(score(ws[i]))\n        i += 1\nexcept IndexError:\n    print(\"stopped at\", i, len(out), sum(out))\nr = []\ntry:\n    for q in range(210):\n        r.append(score(ws[q]))\nexcept IndexError:\n    print(\"for stopped at\", len(r))\n",
];

#[test]
fn a_while_from_zero_walks_the_places_of_its_list() {
    let c = dynamic_c(&python(&format!("{WORK}{}", PROGRAMS[0])));
    assert!(c.matches("ahs_par_upto((size_t)").count() >= 3, "places walked");
}

#[test]
fn places_walked_print_what_one_core_prints() {
    for p in PROGRAMS {
        let src = python(&format!("{WORK}{p}"));
        assert_eq!(run(&src, true), single(&src), "{src}");
    }
    if native_toolchain_ready() {
        for p in PROGRAMS {
            let src = python(&format!("{WORK}{p}"));
            assert_same_run_env(&src, EAGER);
            assert_same_run_env(&src, &[("AHSARE_THREADS", "1")]);
        }
    }
}
