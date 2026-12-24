//! Tests for docs/DESIGN_V111.md: the threads of a parallel comprehension read the elements
//! where their list keeps them and give plain numbers back as plain numbers; the output, its
//! order and the error report are those of one thread.

use std::sync::atomic::Ordering;

fn python(src: &str) -> String {
    format!("{src}{}\n", crate::lexer::PYTHON_RULES_LINE)
}

fn both(src: &str) -> (crate::ProgramRun, crate::ProgramRun) {
    let one = crate::stack::run_with_profile_stack(|| crate::run_source(&python(src)));
    let many = crate::stack::run_with_profile_stack(|| {
        crate::interpreter::PAR_FORCE.store(true, Ordering::Relaxed);
        crate::run_source(&python(src))
    });
    (one, many)
}

/// Items of several kinds from block to block: the list the blocks make together holds
/// each as it came.
#[test]
fn kinds_change_from_block_to_block() {
    let src = "def f(i):\n    if i < 300:\n        return i * 3\n    if i < 600:\n        return i / 4\n    if i % 7 == 0:\n        return None\n    return str(i)\nxs = [f(i) for i in range(1000) if i % 5 != 1]\nprint(len(xs), xs[:3], xs[300:303], xs[-3:], sum(x for x in xs if type(x) is int))\nys = [f(i) for i in list(range(1000))[::-1]]\nprint(ys[:2], ys[-2:], len(ys))\nzs = [f(i) for i in 'abc' * 0] + [len(c) for c in 'xyz']\nprint(zs)\n";
    let (one, many) = both(src);
    assert!(one.error.is_none(), "{:?}", one.error);
    assert_eq!(one.stdout, many.stdout);
    assert_eq!(many.stdout.len(), 3);
}

/// The first element that fails, in order, is the one reported, as on one thread.
#[test]
fn the_first_failure_in_order_is_reported() {
    let src = "def f(i):\n    return 100 // (i - 637)\nxs = [f(i) for i in range(2000)]\nprint(len(xs))\n";
    let (one, many) = both(src);
    let (Some(a), Some(b)) = (&one.error, &many.error) else {
        panic!("{:?} {:?}", one.error, many.error);
    };
    assert_eq!(a.to_string(), b.to_string());
    assert_eq!(one.stdout, many.stdout);
}
