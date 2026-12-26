//! Tests for docs/DESIGN_V172.md: in a function that calls itself, a `return` of two calls of
//! the program's own functions that change nothing (`total(n.l) + total(n.r)`,
//! `merge(msort(a), msort(b))`) makes them side by side near the top of the recursion, and
//! prints what one core prints, errors included.

use super::*;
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
/// in a branch never taken), so nothing goes side by side.
fn single(src: &str) -> Result<Vec<String>, String> {
    let marked = src.replace("#PURE", "if len([]) > 1:\n        print(\"never\")");
    match AhsareInterpreter::from_source_keeping_output(&marked) {
        Ok(interp) => Ok(interp.logs().to_vec()),
        Err((e, logs)) => Err(format!("{logs:?}\n{e}")),
    }
}

const WORK: &str = "class N:\n    def __init__(self, v, l, r):\n        self.v = v\n        self.l = l\n        self.r = r\ndef build(lo, hi):\n    if lo >= hi:\n        return None\n    m = (lo + hi) // 2\n    return N(m, build(lo, m), build(m + 1, hi))\ndef total(n):\n    #PURE\n    if n is None:\n        return 0\n    return n.v % 7 + total(n.l) + total(n.r)\ndef merge(a, b):\n    #PURE\n    out = []\n    i = 0\n    j = 0\n    while i < len(a) and j < len(b):\n        if a[i] <= b[j]:\n            out.append(a[i])\n            i += 1\n        else:\n            out.append(b[j])\n            j += 1\n    return out + a[i:] + b[j:]\ndef msort(xs):\n    #PURE\n    if len(xs) <= 1:\n        return xs\n    m = len(xs) // 2\n    return merge(msort(xs[:m]), msort(xs[m:]))\ndef cnt(xs):\n    #PURE\n    if len(xs) < 2:\n        return len(xs)\n    k = len(xs) // 2\n    return cnt(xs[:k]) + cnt(xs[k:]) + xs[0] // (xs[0] % 13)\n";

const PROGRAMS: &[&str] = &[
    // A tree of records, a sort that merges halves.
    "print(total(build(0, 3000)))\ndata = [(i * 7919) % 1009 for i in range(3000)]\ns = msort(data)\nprint(s[:5], s[-1], len(s))\n",
    // A call that fails deep down on one side: the error is the one one core gives.
    "try:\n    print(cnt([i + 1 for i in range(3000)]))\nexcept ZeroDivisionError as e:\n    print(\"error\", e)\nprint(cnt([i * 13 + 1 for i in range(3000)]))\n",
];

#[test]
fn two_calls_side_by_side_print_what_one_core_prints() {
    for p in PROGRAMS {
        let src = python(&format!("{WORK}{p}"));
        assert_eq!(run(&src), single(&src), "{src}");
    }
}

#[test]
fn a_function_of_plain_numbers_stays_as_written() {
    let mut program = crate::parser::parse(
        &crate::lexer::lex(&python("def fib(n):\n    if n < 2:\n        return n\n    return fib(n - 1) + fib(n - 2)\nprint(fib(20))\n"))
            .expect("lex"),
    )
    .expect("parse");
    let before = program.functions.len();
    crate::par::parallelize(&mut program);
    assert_eq!(program.functions.len(), before, "no function made");
}
