//! Tests for docs/DESIGN_V191.md: two calls side by side in built programs read trees of any
//! depth, and a function of plain numbers in a program of Ahsare's own rules goes side by
//! side too where the machine has more than one core.

use crate::aot_dyn_tests::{assert_same_run_env, native_toolchain_ready};

fn python(src: &str) -> String {
    format!("{src}{}\n", crate::lexer::PYTHON_RULES_LINE)
}

fn dynamic_c(src: &str) -> String {
    let tokens = crate::lexer::lex(src).unwrap();
    let program = crate::parser::parse(&tokens).unwrap();
    crate::checker::check_program(&program).unwrap();
    crate::aot_dyn::emit_dynamic_c99(&program, "t.ahs").unwrap()
}

const EAGER: &[(&str, &str)] = &[("AHSARE_PAR_EAGER", "1"), ("AHSARE_THREADS", "4")];

const TREE: &str = "class Node:\n    def __init__(self, v, left, right):\n        self.v = v\n        self.left = left\n        self.right = right\n        self.tag = \"n\" + str(v % 5)\ndef build(lo, hi):\n    if lo >= hi:\n        return None\n    m = (lo + hi) // 2\n    return Node(m, build(lo, m), build(m + 1, hi))\ndef weight(n):\n    if n is None:\n        return 0\n    return n.v % 7 + len(n.tag) + weight(n.left) + weight(n.right)\ndef nested(xs):\n    if len(xs) < 2:\n        return sum(len(x) for x in xs)\n    h = len(xs) // 2\n    return nested(xs[:h]) + nested(xs[h:])\n";

const PROGRAMS: &[&str] = &[
    // A tree twelve levels deep with texts in it, lists of lists of texts.
    "t = build(0, 4000)\nprint(weight(t), weight(t.left))\nrows = [[str(i), [str(i * 2), \"x\" * (i % 4)]] for i in range(500)]\nprint(nested(rows))\n",
];

#[test]
fn trees_of_any_depth_are_read_by_threads() {
    let c = dynamic_c(&python(&format!("{TREE}{}", PROGRAMS[0])));
    assert!(c.contains("ahs_par_ready_all("), "whole trees checked");
}

#[test]
fn deep_trees_side_by_side_print_what_one_core_prints() {
    if !native_toolchain_ready() {
        return;
    }
    for p in PROGRAMS {
        let src = python(&format!("{TREE}{p}"));
        assert_same_run_env(&src, EAGER);
        assert_same_run_env(&src, &[("AHSARE_THREADS", "1")]);
    }
}

#[test]
fn numbers_of_ahsare_programs_go_side_by_side_on_several_cores() {
    let ahs = "fn fib(n):\n    if n < 2:\n        return n\n    return fib(n - 1) + fib(n - 2)\nprint(fib(20))\n";
    let cores = match std::env::var("AHSARE_THREADS").ok().and_then(|t| t.parse::<usize>().ok()) {
        Some(n) if n > 0 => n,
        _ => std::thread::available_parallelism().map_or(1, |n| n.get()),
    };
    let want = usize::from(cores > 1);
    assert_eq!(dynamic_c(ahs).matches("ahs_fork_two(ahs_pw_").count(), want, "{ahs}");
    if native_toolchain_ready() {
        assert_same_run_env(ahs, EAGER);
        assert_same_run_env(ahs, &[("AHSARE_THREADS", "1")]);
    }
}
