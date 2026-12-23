//! Tests for docs/DESIGN_V92.md: an Int and a Float compare exactly, also past 2^53, in the
//! interpreter, in machine code made while it runs and in `in` / `.index` / `.count`.

fn python(src: &str) -> String {
    format!("{src}{}\n", crate::lexer::PYTHON_RULES_LINE)
}

#[test]
fn an_int_past_two_to_the_53_is_not_rounded_to_a_float() {
    let src = "a = 2**53 + 1\nb = 2.0**53\nprint(a == b, a > b, a != b, a >= b, b < a, b == a)\nbig = 9223372036854775807\nprint(big == 9.223372036854776e18, big < 9.223372036854776e18, -big < -9.223372036854776e18)\nprint(a in [b], [b].count(a), [b, a].index(a), [a] == [b], 2**53 == b, 2**53 - 1 < b)\nprint(sorted([b, a, 2**53 - 1]), max(a, b), min(b, a))\n";
    let out = crate::run_source(&python(src)).stdout;
    assert_eq!(
        out,
        [
            "False True True True True False",
            "False True False",
            "False 0 1 False True True",
            "[9007199254740991, 9007199254740992.0, 9007199254740993] 9007199254740993 9007199254740992.0",
        ]
    );
}

#[test]
fn a_hot_loop_compares_exactly_too() {
    // Long enough for the loop to be made machine code while it runs.
    let src = "def count():\n    c = 0\n    for k in range(30000):\n        v = 9007199254740987 + (k % 11)\n        if v < 9007199254740992.0:\n            c += 1\n        if v == 9007199254740992.0:\n            c += 100\n        if k < 0.5:\n            c += 1000\n    return c\nprint(count())\n";
    let out = crate::run_source(&python(src)).stdout;
    // 13,638 values below 2^53, 2,727 equal to it, and k = 0: Python's 287338.
    assert_eq!(out, ["287338"]);
}

#[test]
fn ahsare_programs_compare_exactly() {
    let out = crate::run_source(
        "a = 9007199254740993\nb = 9007199254740992.0\nprint(a == b)\nprint(a > b)\nprint(3 == 3.0)\nprint(2 < 2.5)\n",
    )
    .stdout;
    assert_eq!(out, ["false", "true", "true", "true"]);
}
