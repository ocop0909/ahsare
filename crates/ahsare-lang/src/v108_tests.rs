//! Tests for docs/DESIGN_V108.md: `sorted`, `max` and `min` with a key, and `print`, as
//! instructions, in the interpreter, in machine code and in built programs.

use crate::aot_dyn_tests::{assert_same_run, native_toolchain_ready};

fn python(src: &str) -> String {
    format!("{src}{}\n", crate::lexer::PYTHON_RULES_LINE)
}

const SRC: &str = "xs = [5, -3, 8, 1, 8, -3]\nws = [\"pear\", \"fig\", \"apple\", \"kiwi\", \"plum\"]\nprint(sorted(xs, key=abs), sorted(ws, key=len), sorted(ws, key=len, reverse=True))\nprint(max(xs, key=abs), min(xs, key=abs), max(ws, key=len), min(ws, key=len))\nprint(max(xs, key=lambda x: x % 3), min(ws, key=lambda w: w[-1]))\nd = {\"a\": 2, \"b\": 1, \"c\": 2}\nprint(max(d, key=d.get), min(d.items(), key=lambda kv: kv[1]), sorted(d, key=lambda k: -d[k]))\nprint([w.upper() for w in sorted(ws, key=lambda w: (len(w), w))])\nprint(\"n\", len(xs), max(range(10), key=lambda i: i % 4), sum(sorted(xs)))\ntry:\n    max([], key=abs)\nexcept ValueError as e:\n    print(\"ValueError\", e)\ntry:\n    min([], key=abs)\nexcept ValueError as e:\n    print(\"ValueError\", e)\ndef first_bad(v):\n    print(\"key\", v)\n    return len(v)\ntry:\n    max([\"ab\", 3, \"c\"], key=first_bad)\nexcept TypeError:\n    print(\"TypeError\")\nbig = [(i * 7919) % 100003 for i in range(20000)]\nprint(max(big, key=lambda x: x % 1000), min(big, key=lambda x: -x), sorted(big, key=lambda x: -x)[:3])\n";

const OUT: &[&str] = &[
    "[1, -3, -3, 5, 8, 8] ['fig', 'pear', 'kiwi', 'plum', 'apple'] ['apple', 'pear', 'kiwi', 'plum', 'fig']",
    "8 1 apple fig",
    "5 apple",
    "a ('b', 1) ['a', 'c', 'b']",
    "['FIG', 'KIWI', 'PEAR', 'PLUM', 'APPLE']",
    "n 6 3 16",
    "ValueError max() iterable argument is empty",
    "ValueError min() iterable argument is empty",
    "key ab",
    "key 3",
    "TypeError",
    "26999 100001 [100001, 99999, 99997]",
];

#[test]
fn keys_order_and_pick_as_python_does() {
    let run = crate::run_source(&python(SRC));
    assert!(run.error.is_none(), "{:?}", run.error);
    assert_eq!(run.stdout, OUT);
}

/// Every loop and call asks for machine code at its first pass, on a thread with the
/// command-line tool's stack.
#[cfg(all(feature = "jit", not(target_arch = "wasm32")))]
#[test]
fn machine_code_orders_and_picks_as_the_interpreter_does() {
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
fn ahsare_programs_order_by_key_and_print_as_before() {
    let src = "fn f(v):\n    print(\"f\", v)\n    return v\nxs = [5, -3, 8, 1]\nprint(xs by -it, [f(v) for v in xs by it], f(1), xs)\nprint(\"a\", 1.5, true, [1, \"b\"], {\"k\": 2})\n";
    let run = crate::run_source(src);
    assert!(run.error.is_none(), "{:?}", run.error);
    assert_eq!(
        run.stdout,
        [
            "f -3",
            "f 1",
            "f 5",
            "f 8",
            "f 1",
            "[8, 5, 1, -3] [-3, 1, 5, 8] 1 [5, -3, 8, 1]",
            "a 1.5 true [1, \"b\"] {\"k\": 2}",
        ]
    );
}

#[test]
fn built_programs_order_and_pick_as_the_interpreter_does() {
    if native_toolchain_ready() {
        assert_same_run(&python(SRC));
    }
}
