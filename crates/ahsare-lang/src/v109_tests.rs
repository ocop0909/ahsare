//! Tests for docs/DESIGN_V109.md: records hold their shape by address, a class's first
//! record is made by instructions, and threads ask for no machine code; the same output on
//! one thread, on several, in machine code and built.

use crate::aot_dyn_tests::{assert_same_run, native_toolchain_ready};
use std::sync::atomic::Ordering;

fn python(src: &str) -> String {
    format!("{src}{}\n", crate::lexer::PYTHON_RULES_LINE)
}

const SRC: &str = "class P:\n    def __init__(self, x, y=0):\n        self.x = x\n        self.y = y\n    def norm(self):\n        return self.x * self.x + self.y * self.y\nps = [P(i, i % 3) for i in range(30000)]\nprint(len(ps), sum(p.norm() for p in ps), ps[7].x, ps[7].y)\na = ps[0]\nb = a\nb.x = 99\nprint(a.x, a is b, ps[0].x, P(1, 2) == P(1, 2))\nfrom dataclasses import dataclass\n@dataclass\nclass D:\n    a: int\n    b: str = \"z\"\nds = [D(i % 4) for i in range(20000)]\nprint(ds[:2], D(1) == D(1), len(set(d.a for d in ds)))\nprint(max(ps, key=lambda p: p.norm()).x, sorted(ds[:6], key=lambda d: -d.a)[0])\n";

const OUT: &[&str] = &[
    "30000 8999550055000 7 1",
    "99 True 99 False",
    "[D(a=0, b='z'), D(a=1, b='z')] True 4",
    "29999 D(a=3, b='z')",
];

#[test]
fn objects_are_made_and_compared_as_python_does() {
    let run = crate::run_source(&python(SRC));
    assert!(run.error.is_none(), "{:?}", run.error);
    assert_eq!(run.stdout, OUT);
}

/// Every comprehension goes to threads at once, on at least four.
#[test]
fn objects_made_on_threads_are_the_same() {
    crate::interpreter::PAR_FORCE.store(true, Ordering::Relaxed);
    let run = crate::stack::run_with_profile_stack(|| crate::run_source(&python(SRC)));
    assert!(run.error.is_none(), "{:?}", run.error);
    assert_eq!(run.stdout, OUT);
}

/// Every loop and call asks for machine code at its first pass.
#[cfg(all(feature = "jit", not(target_arch = "wasm32")))]
#[test]
fn machine_code_reads_the_objects_as_the_interpreter_does() {
    let (run, made) = crate::stack::run_with_profile_stack(|| {
        crate::vmjit::eager(Some(1));
        let before = crate::vmjit::made();
        let run = crate::run_source(&python(SRC));
        crate::vmjit::eager(None);
        (run, crate::vmjit::made() - before)
    });
    assert!(made > 0, "no list got machine code");
    assert!(run.error.is_none(), "{:?}", run.error);
    assert_eq!(run.stdout, OUT);
}

#[test]
fn one_shape_per_model_and_field_names() {
    let made = |name: &str, field: &str| {
        let mut fields = std::collections::BTreeMap::new();
        fields.insert(field.to_string(), crate::Value::Int(1));
        crate::value::Record::new(name, fields)
    };
    let (a, b, c) = (made("Pt", "x"), made("Pt", "x"), made("Pt", "y"));
    assert!(std::ptr::eq(a.shape(), b.shape()));
    assert!(!std::ptr::eq(a.shape(), c.shape()));
    assert!(a == b && a != c);
}

#[test]
fn built_programs_make_the_objects_as_the_interpreter_does() {
    if native_toolchain_ready() {
        assert_same_run(&python(SRC));
    }
}

/// A function that gets hot only on the threads of a parallel comprehension still gets
/// machine code there.
#[cfg(all(feature = "jit", not(target_arch = "wasm32")))]
#[test]
fn functions_hot_on_threads_get_machine_code() {
    let src = "def row(y):\n    out = 0\n    for x in range(30):\n        out += (x * y) % 7\n    return out\nrows = [row(y) for y in range(20000)]\nprint(sum(rows))\n";
    let (run, made) = crate::stack::run_with_profile_stack(|| {
        crate::interpreter::PAR_FORCE.store(true, Ordering::Relaxed);
        let before = crate::vmjit::made();
        let run = crate::run_source(&python(src));
        (run, crate::vmjit::made() - before)
    });
    assert!(run.error.is_none(), "{:?}", run.error);
    assert_eq!(run.stdout, ["1499925"]);
    assert!(made > 0, "the threads made no machine code");
}

/// A run that keeps the errors a `try` took (`--caught`) keeps every one of them when its
/// loops would go to threads: the threads do not listen, so such a run stays on one.
#[test]
fn errors_a_try_took_are_kept_with_threads_on() {
    let src = "fn item(xs, i):\n    return xs[i] * 2\nfn safe(xs, i):\n    try:\n        return item(xs, i)\n    except e:\n        return -1\ntotal = 0\nfor k in 0..5:\n    total += safe([1, 2, 3], k)\nprint(total)\n";
    crate::interpreter::PAR_FORCE.store(true, Ordering::Relaxed);
    crate::set_caught_reported(true);
    let run = crate::run_source(src);
    crate::set_caught_reported(false);
    assert_eq!(run.stdout, ["10"]);
    assert_eq!(run.caught.0.len(), 2, "{:?}", run.caught);
}
