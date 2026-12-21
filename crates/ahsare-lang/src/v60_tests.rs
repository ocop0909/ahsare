//! Tests for docs/DESIGN_V60.md: math functions with the same bits on every platform, and the
//! correctly rounded result where the platform's own may miss it.

use super::*;

fn out(src: &str) -> Vec<String> {
    match AhsareInterpreter::from_source_keeping_output(src) {
        Ok(interp) => interp.logs().to_vec(),
        Err((e, logs)) => panic!("program failed: {e}\nafter output {logs:?}\n{src}"),
    }
}

fn fails(src: &str) -> String {
    match AhsareInterpreter::from_source_keeping_output(src) {
        Ok(interp) => panic!("expected an error, printed {:?}", interp.logs()),
        Err((e, _)) => e.to_string(),
    }
}

/// A math function, an argument and the bits of its correctly rounded value.
type Case = (fn(f64) -> Option<f64>, f64, u64);

fn bits(x: f64) -> u64 {
    x.to_bits()
}

#[test]
fn values_that_are_exact() {
    assert_eq!(
        out("print(sin(0.0), cos(0.0), atan(1.0) * 4 == 3.141592653589793, exp(0), log(1), log2(8), log10(1000), hypot(3, 4))\n"),
        ["0 1 true 1 0 3 3 5"]
    );
    assert_eq!(
        out("print(atan2(0.0, -1.0), asin(1.0) * 2, acos(-1.0), log(8, 2), exp(1) == 2.718281828459045)\n"),
        ["3.141592653589793 3.141592653589793 3.141592653589793 3 true"]
    );
}

#[test]
fn correctly_rounded_where_a_platform_may_miss() {
    // Each checked against a 300-bit computation; glibc 2.39 gives the Float next to these.
    let cases: &[Case] = &[
        (
            crate::det_math::asin,
            0.894_410_131_061_160_5,
            bits(1.107_110_572_066_428_7),
        ),
        (
            crate::det_math::cos,
            155_187.022_521_332_28,
            bits(0.198_096_575_863_734_1),
        ),
        (
            crate::det_math::log10,
            0.200_535_606_776_277_85,
            bits(-0.697_808_503_574_927_9),
        ),
        (
            crate::det_math::log10,
            7.897_098_269_314_282,
            bits(0.897_467_542_287_521_2),
        ),
        (
            crate::det_math::sin,
            -3.531_792_833_937_54e265,
            bits(0.160_069_051_160_647_49),
        ),
        (
            |x| Some(crate::det_math::atan(x)),
            0.097_503_317_595_780_88,
            bits(0.097_196_083_542_397_4),
        ),
    ];
    for (f, x, want) in cases {
        assert_eq!(f(*x).map(bits), Some(*want), "at {x}");
    }
}

#[test]
fn large_arguments_are_reduced_exactly() {
    // sin(1e22) needs pi to about 1100 bits; the true value is -0.8522008497671888.
    assert_eq!(crate::det_math::sin(1e22), Some(-0.852_200_849_767_188_8));
    assert_eq!(crate::det_math::cos(1e300), Some(-0.575_386_111_957_549_1));
}

#[test]
fn outside_what_a_function_takes() {
    assert!(fails("print(log(0))\n").contains("`log` needs a positive number"));
    assert!(fails("print(asin(2))\n").contains("`asin` needs a number from -1 to 1"));
    assert!(fails("print(exp(1000))\n").contains("too large for a Float"));
    assert!(fails("print(sin(\"a\"))\n").contains("`sin` expects a number"));
}

#[test]
fn a_python_program_uses_the_math_module() {
    let src = format!(
        "import math\nprint(round(math.sin(math.pi / 6), 12), math.log(math.e), math.atan2(1, 1) * 4 == math.pi, round(math.tau, 4))\n{}\n",
        crate::lexer::PYTHON_RULES_LINE
    );
    assert_eq!(out(&src), ["0.5 1.0 True 6.2832"]);
}
