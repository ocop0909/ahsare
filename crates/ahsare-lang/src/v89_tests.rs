//! Tests for docs/DESIGN_V89.md: whole numbers past 64 bits under Python's rules, exact as
//! Python's, and still an error under Ahsare's own.

fn python(src: &str) -> String {
    format!("{src}{}\n", crate::lexer::PYTHON_RULES_LINE)
}

const SRC: &str = "import math, json\na, b = 0, 1\nfor _ in range(100):\n    a, b = b, a + b\nprint(a, a // 7, a % 7, -a // 7, -a % 7, a > 10**20, a - a)\nprint(2**64, 9223372036854775807 + 1, (-9223372036854775807 - 1) * -1, 3**50, (-3)**41)\nprint(math.factorial(30), math.gcd(2**80, 6**40), math.isqrt(10**30), math.log2(2**90))\nM = 2**61 - 1\nh = 0\nfor c in \"hello world\" * 10:\n    h = (h * 131 + ord(c)) % M\nprint(h, int(\"123456789012345678901234567890\") + 1, int(\"ff\" * 10, 16))\nx = 1 << 70\nprint(x >> 3, x | 5, x ^ 3, ~x, -x >> 1, x & (x - 1))\nd = {x: \"big\", 3: \"small\"}\nprint(d[2**70], x in d, sorted([x, 5, -x, 2**64]), max(x, 2**65), sum([x, x, 1]))\nprint(f\"{x:,}\", f\"{x:x}\", f\"{x:>30}|\", \"%d\" % -x, json.dumps({\"n\": x}), json.loads(\"123456789012345678901234567890\"))\nprint(float(2**70), 10**30 / 10**10, a / 3, round(2**70, -5), round(9223372036854775807, -1), abs(-2**80))\nprint(123456789012345678901234567890 * 10, -7 % 2**3, 10**25 % -7)\n";

#[test]
fn python_whole_numbers_have_no_top() {
    let out = crate::run_source(&python(SRC)).stdout;
    assert_eq!(
        out,
        [
            "354224848179261915075 50603549739894559296 3 -50603549739894559297 4 True 0",
            "18446744073709551616 9223372036854775808 9223372036854775808 717897987691852588770249 -36472996377170786403",
            "265252859812191058636308480000000 1099511627776 1000000000000000 90.0",
            "280740251256638205 123456789012345678901234567891 1208925819614629174706175",
            "147573952589676412928 1180591620717411303429 1180591620717411303427 -1180591620717411303425 -590295810358705651712 0",
            "big True [-1180591620717411303424, 5, 18446744073709551616, 1180591620717411303424] 1180591620717411303424 2361183241434822606849",
            "1,180,591,620,717,411,303,424 400000000000000000         1180591620717411303424| -1180591620717411303424 {\"n\": 1180591620717411303424} 123456789012345678901234567890",
            "1.1805916207174113e+21 1e+20 1.180749493930873e+20 1180591620717411300000 9223372036854775810 1208925819614629174706176",
            "1234567890123456789012345678900 1 -4",
        ]
    );
}

#[test]
fn a_literal_past_64_bits_in_an_f_string_and_a_floor_division_there() {
    let src = "v = 3\nprint(f'{(v * 9258884451963569402):,}', f'{(v // (v or 7)):,}')\ndef f():\n    return 8\nprint(-7 % f(), -7.5 % f(), 'x%s' % f())\n";
    let out = crate::run_source(&python(src)).stdout;
    assert_eq!(out, ["27,776,653,355,890,708,206 1", "1 0.5 x8"]);
}

#[test]
fn ahsare_programs_keep_the_overflow_error() {
    let r = crate::run_source("x = 9223372036854775807\nprint(x + 1)\n");
    assert!(r.stdout.is_empty(), "{:?}", r.stdout);
    let error = format!("{:?}", r.error);
    assert!(error.contains("Integer overflow"), "{error}");
}

#[test]
fn the_digits_of_a_big_number_and_back() {
    use crate::bigint::Big;
    let b = Big::parse("-123456789012345678901234567890").unwrap();
    assert_eq!(b.to_string(), "-123456789012345678901234567890");
    assert_eq!(
        Big::from_i128(-(1i128 << 100)).to_i128(),
        Some(-(1i128 << 100))
    );
    assert_eq!(Big::from_i64(255).power_of_two_digits(4), "ff");
    assert_eq!(Big::from_i64(8).power_of_two_digits(3), "10");
}
