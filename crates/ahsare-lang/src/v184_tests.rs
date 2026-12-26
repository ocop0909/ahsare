//! Tests for docs/DESIGN_V184.md: in a built program, a function that calls itself makes two
//! calls of its own functions that change nothing (`total(n.l) + total(n.r)`,
//! `merge(msort(a), msort(b))`, `fib(n - 1) + fib(n - 2)` in Python's programs) side by side near the top of the
//! recursion, and prints what one core and the interpreter print, errors included.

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

/// Every call side by side that may be, whatever its size, on four threads.
const EAGER: &[(&str, &str)] = &[("AHSARE_PAR_EAGER", "1"), ("AHSARE_THREADS", "4")];

const WORK: &str = "class N:\n    def __init__(self, v, l, r):\n        self.v = v\n        self.l = l\n        self.r = r\ndef build(lo, hi):\n    if lo >= hi:\n        return None\n    m = (lo + hi) // 2\n    return N(m, build(lo, m), build(m + 1, hi))\ndef total(n):\n    if n is None:\n        return 0\n    return n.v % 7 + total(n.l) + total(n.r)\ndef merge(a, b):\n    out = []\n    i = 0\n    j = 0\n    while i < len(a) and j < len(b):\n        if a[i] <= b[j]:\n            out.append(a[i])\n            i += 1\n        else:\n            out.append(b[j])\n            j += 1\n    return out + a[i:] + b[j:]\ndef msort(xs):\n    if len(xs) <= 1:\n        return xs\n    m = len(xs) // 2\n    return merge(msort(xs[:m]), msort(xs[m:]))\ndef fib(n):\n    if n < 2:\n        return n\n    return fib(n - 1) + fib(n - 2)\ndef cnt(xs):\n    if len(xs) < 2:\n        return len(xs)\n    k = len(xs) // 2\n    return cnt(xs[:k]) + cnt(xs[k:]) + xs[0] // (xs[0] % 13)\n";

const PROGRAMS: &[&str] = &[
    // A tree of records (threads read it only where it is shallow), a sort, plain numbers.
    "print(total(build(0, 3000)))\ndata = [(i * 7919) % 1009 for i in range(3000)]\ns = msort(data)\nprint(s[:5], s[-1], len(s))\nprint(fib(22))\n",
    // A call that fails deep down on one side: the error is the one one core gives.
    "try:\n    print(cnt([i + 1 for i in range(3000)]))\nexcept ZeroDivisionError as e:\n    print(\"error\", e)\nprint(cnt([i * 13 + 1 for i in range(3000)]))\n",
];

#[test]
fn recursive_calls_are_built_side_by_side() {
    let c = dynamic_c(&python(&format!("{WORK}{}", PROGRAMS[0])));
    // `build` and `fib` among them: a Python program's whole numbers have no bound, so it
    // takes the dynamic backend anyway.
    assert_eq!(c.matches("ahs_fork_two(ahs_pw_").count(), 5, "five places");
    // In a program of Ahsare's own rules, a function of plain numbers is left to the typed
    // backend.
    let ahs = "fn fib(n):\n    if n < 2:\n        return n\n    return fib(n - 1) + fib(n - 2)\nprint(fib(20))\n";
    assert_eq!(dynamic_c(ahs).matches("ahs_fork_two(ahs_pw_").count(), 0, "{ahs}");
}

#[test]
fn recursive_calls_side_by_side_print_what_one_core_prints() {
    if !native_toolchain_ready() {
        return;
    }
    for p in PROGRAMS {
        let src = python(&format!("{WORK}{p}"));
        assert_same_run_env(&src, EAGER);
        assert_same_run_env(&src, &[("AHSARE_THREADS", "1")]);
    }
}
