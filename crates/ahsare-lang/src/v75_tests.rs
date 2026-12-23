//! Tests for docs/DESIGN_V75.md: `x ** 2` and `x ** 1` of a Float take one multiplication (or
//! none), which is already correctly rounded, on both engines.

use crate::aot_dyn_tests::{assert_same_run, native_toolchain_ready};

const SQUARES: &str = "s = 12345\nbad = 0\nfor i in range(20000):\n    s = (s * 1103515245 + 12345) % 2147483648\n    k = s % 201 - 100\n    x = (s / 2147483648.0 - 0.5) * 20.0 * 10.0 ** k\n    if x ** 2 != x * x or x ** 2.0 != x * x or (-x) ** 1 != -x:\n        bad += 1\nprint(bad, 1e200 ** 2, (-3.0) ** 2, 0.1 ** 2, 2.5 ** 1.0)\n";

#[test]
fn a_square_is_one_multiplication() {
    assert_eq!(
        crate::run_source(SQUARES).stdout,
        ["0 inf 9 0.010000000000000002 2.5"]
    );
}

#[test]
fn a_built_square_is_the_same() {
    if !native_toolchain_ready() {
        return;
    }
    assert_same_run(SQUARES);
}
