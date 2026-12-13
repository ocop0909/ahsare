//! How numbers cross JSON, the same in every engine (`aot_runtime.c` mirrors this file).
//!
//! **Writing.** A finite Float is written with the shortest digits that read back to the same
//! double, and always with a decimal point or an exponent, so it reads back as a Float at
//! every magnitude: `1e16`, `1.5e-7`, `100.0`, `-0.0`. The spelling is Ahsare's own rule, not
//! whatever the JSON library of the day prints, so the bytes stay stable across releases.
//!
//! **Exact reading.** `json_decode_exact` refuses a document `json_decode` would read with a
//! loss. `aot_runtime.c` applies the same rules while it parses (its `exact` flag) and
//! reports the same messages at the same byte offsets.
//!
//! - an integer (no `.` or exponent) outside the 64-bit `Int` range: `json_decode` reads it
//!   as an approximate Float, so two different ids could become one value;
//! - a number with non-zero digits that reads as zero (`1e-400`);
//! - a key repeated inside one object: `json_decode` keeps the last value.

use std::collections::HashSet;
use std::io;

/// The shortest decimal digits of a finite, non-zero `x` and their exponent:
/// `x ≈ 0.d1d2…dn × 10^kk`. The rule, spelt out so that `aot_runtime.c` can follow it step by
/// step: take the fewest digits `p` for which some `p`-digit decimal reads back as `x`; that
/// decimal is the one closest to `x`, ties to an even last digit. The correctly rounded
/// `p`-digit decimal is tried first, then its neighbour on the other side of `x` (where the
/// rounding interval of a power of two is lopsided).
fn shortest_digits(x: f64) -> (String, i32) {
    let a = x.abs();
    for p in 1..=17usize {
        // `{:.Ne}` rounds exactly, ties to even (as C's printf does).
        let sci = format!("{:.*e}", p - 1, a);
        let (mantissa, exp) = sci.split_once('e').unwrap_or((&sci, "0"));
        let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
        let exp: i32 = exp.parse().unwrap_or(0);
        let value: f64 = sci.parse().unwrap_or(f64::NAN);
        if value == a {
            return trimmed(digits, exp);
        }
        // The neighbour across `x`: one unit in the last place towards it.
        let n: u64 = digits.parse().unwrap_or(0);
        let top = 10u64.pow(p as u32);
        let (n, exp) = if value < a {
            if n + 1 == top {
                (top / 10, exp + 1)
            } else {
                (n + 1, exp)
            }
        } else if n == top / 10 {
            (top - 1, exp - 1)
        } else {
            (n - 1, exp)
        };
        let digits = n.to_string();
        let text = format!("{}.{}e{}", &digits[..1], &digits[1..], exp);
        if text.parse::<f64>().ok() == Some(a) {
            return trimmed(digits, exp);
        }
    }
    // 17 digits always read back; this is not reached for a finite double.
    let sci = format!("{:.16e}", a);
    let (mantissa, exp) = sci.split_once('e').unwrap_or((&sci, "0"));
    trimmed(mantissa.replace('.', ""), exp.parse().unwrap_or(0))
}

/// Drops trailing zeros; returns the digits and `kk` (`x = 0.digits × 10^kk`).
fn trimmed(mut digits: String, exp10: i32) -> (String, i32) {
    while digits.len() > 1 && digits.ends_with('0') {
        digits.pop();
    }
    (digits, exp10 + 1)
}

/// The JSON spelling of a finite float (see the module documentation).
pub(crate) fn float_text(x: f64) -> String {
    if x == 0.0 {
        return if x.is_sign_negative() { "-0.0" } else { "0.0" }.to_string();
    }
    let (digits, kk) = shortest_digits(x);
    let nd = digits.len() as i32;
    let mut out = String::new();
    if x < 0.0 {
        out.push('-');
    }
    if nd <= kk && kk <= 16 {
        out.push_str(&digits);
        out.extend(std::iter::repeat_n('0', (kk - nd) as usize));
        out.push_str(".0");
    } else if 0 < kk && kk <= 16 {
        out.push_str(&digits[..kk as usize]);
        out.push('.');
        out.push_str(&digits[kk as usize..]);
    } else if -5 < kk && kk <= 0 {
        out.push_str("0.");
        out.extend(std::iter::repeat_n('0', (-kk) as usize));
        out.push_str(&digits);
    } else {
        out.push_str(&digits[..1]);
        if nd > 1 {
            out.push('.');
            out.push_str(&digits[1..]);
        }
        out.push_str(&format!("e{}", kk - 1));
    }
    out
}

/// serde_json's compact output with Ahsare's float spelling.
pub(crate) struct Floats;

impl serde_json::ser::Formatter for Floats {
    fn write_f64<W: ?Sized + io::Write>(&mut self, writer: &mut W, value: f64) -> io::Result<()> {
        writer.write_all(float_text(value).as_bytes())
    }

    fn write_f32<W: ?Sized + io::Write>(&mut self, writer: &mut W, value: f32) -> io::Result<()> {
        self.write_f64(writer, f64::from(value))
    }
}

/// `value` as compact JSON text with Ahsare's float spelling.
pub(crate) fn to_text(value: &serde_json::Value) -> Result<String, String> {
    use serde::Serialize;
    let mut buf = Vec::new();
    let mut ser = serde_json::Serializer::with_formatter(&mut buf, Floats);
    value.serialize(&mut ser).map_err(|e| e.to_string())?;
    String::from_utf8(buf).map_err(|e| e.to_string())
}

/// Checks `src`, which serde_json has already accepted as JSON, against the exact rules.
pub(crate) fn check_exact(src: &str) -> Result<(), String> {
    let mut walker = Walker {
        b: src.as_bytes(),
        k: 0,
    };
    walker.value()
}

struct Walker<'a> {
    b: &'a [u8],
    k: usize,
}

impl Walker<'_> {
    fn ws(&mut self) {
        while self.k < self.b.len() && matches!(self.b[self.k], b' ' | b'\t' | b'\n' | b'\r') {
            self.k += 1;
        }
    }

    fn peek(&self) -> u8 {
        self.b.get(self.k).copied().unwrap_or(0)
    }

    fn value(&mut self) -> Result<(), String> {
        self.ws();
        match self.peek() {
            b'{' => self.object(),
            b'[' => {
                self.k += 1;
                self.ws();
                if self.peek() == b']' {
                    self.k += 1;
                    return Ok(());
                }
                loop {
                    self.value()?;
                    self.ws();
                    let c = self.peek();
                    self.k += 1;
                    if c == b']' {
                        return Ok(());
                    }
                }
            }
            b'"' => {
                self.string();
                Ok(())
            }
            b't' | b'n' => {
                self.k += 4;
                Ok(())
            }
            b'f' => {
                self.k += 5;
                Ok(())
            }
            _ => self.number(),
        }
    }

    fn object(&mut self) -> Result<(), String> {
        let mut keys = HashSet::new();
        self.k += 1;
        self.ws();
        if self.peek() == b'}' {
            self.k += 1;
            return Ok(());
        }
        loop {
            self.ws();
            let at = self.k;
            let raw = self.string();
            let key: String = serde_json::from_slice(raw).unwrap_or_default();
            if !keys.insert(key.clone()) {
                return Err(format!("Duplicate JSON key `{key}` at byte {at}"));
            }
            self.ws();
            self.k += 1; // ':'
            self.value()?;
            self.ws();
            let c = self.peek();
            self.k += 1;
            if c == b'}' {
                return Ok(());
            }
        }
    }

    /// Skips a string literal and returns it with its quotes.
    fn string(&mut self) -> &[u8] {
        let start = self.k;
        self.k += 1;
        while self.k < self.b.len() && self.b[self.k] != b'"' {
            self.k += if self.b[self.k] == b'\\' { 2 } else { 1 };
        }
        self.k += 1;
        &self.b[start..self.k.min(self.b.len())]
    }

    fn number(&mut self) -> Result<(), String> {
        let at = self.k;
        while self.k < self.b.len()
            && matches!(
                self.b[self.k],
                b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9'
            )
        {
            self.k += 1;
        }
        let text = std::str::from_utf8(&self.b[at..self.k]).unwrap_or("");
        let integer = !text.contains(['.', 'e', 'E']);
        if integer {
            if text.parse::<i64>().is_err() {
                return Err(format!("JSON integer out of Int range at byte {at}"));
            }
            return Ok(());
        }
        let mantissa = text.split(['e', 'E']).next().unwrap_or("");
        let nonzero = mantissa.bytes().any(|c| matches!(c, b'1'..=b'9'));
        if nonzero && text.parse::<f64>().is_ok_and(|f| f == 0.0) {
            return Err(format!("JSON number underflows to zero at byte {at}"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{check_exact as check, float_text};

    #[test]
    fn exact_documents_pass() {
        for ok in [
            "0",
            "-0",
            "9223372036854775807",
            "-9223372036854775808",
            "1e16",
            "1.5e-300",
            "0.0e5",
            "{\"a\": [1, {\"a\": 2}], \"b\": \"x\\\"}\"}",
            "[true, false, null, \"\\\\\"]",
        ] {
            assert_eq!(check(ok), Ok(()), "{ok}");
        }
    }

    #[test]
    fn lossy_documents_name_the_problem_and_its_byte() {
        let cases = [
            (
                "9223372036854775808",
                "JSON integer out of Int range at byte 0",
            ),
            (
                "[1, -9223372036854775809]",
                "JSON integer out of Int range at byte 4",
            ),
            ("[1e-400]", "JSON number underflows to zero at byte 1"),
            ("{\"a\":1,\"a\":2}", "Duplicate JSON key `a` at byte 7"),
            // The same key spelt with an escape is still the same key.
            (
                "{\"a\":1, \"\\u0061\":2}",
                "Duplicate JSON key `a` at byte 8",
            ),
        ];
        for (src, want) in cases {
            assert_eq!(check(src), Err(want.to_string()), "{src}");
        }
    }

    #[test]
    fn floats_have_one_spelling_that_reads_back_as_a_float() {
        let cases = [
            (0.0, "0.0"),
            (-0.0, "-0.0"),
            (1.5, "1.5"),
            (100.0, "100.0"),
            (0.1, "0.1"),
            (1e-5, "0.00001"),
            (1e-7, "1e-7"),
            (1.5e-7, "1.5e-7"),
            (1e15, "1000000000000000.0"),
            (1e16, "1e16"),
            (1.2345e16, "1.2345e16"),
            (123456789012345.6, "123456789012345.6"),
            (9.223372036854776e18, "9.223372036854776e18"),
            (5e-324, "5e-324"),
            (f64::MAX, "1.7976931348623157e308"),
            (-2.5e-300, "-2.5e-300"),
            // Exactly between two 17-digit decimals: the even last digit wins.
            (-(1_149_636_667_324_797.0 + 0.25), "-1149636667324797.2"),
            // The correctly rounded 16 digits miss; their neighbour reads back.
            (6.290184345309701e-235, "6.290184345309701e-235"),
        ];
        for (x, want) in cases {
            assert_eq!(float_text(x), want, "{x:e}");
        }
    }

    /// An independent reference: Rust's own parser must give back every bit of the float,
    /// and the text must be a JSON number that is not an integer.
    #[test]
    fn random_float_bit_patterns_round_trip_through_their_spelling() {
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        let mut checked = 0;
        for exp in 0..2046u64 {
            // Every binade's power of two, where the rounding interval is lopsided.
            let x = f64::from_bits(exp << 52);
            for v in [x, -x] {
                let text = float_text(v);
                assert_eq!(
                    text.parse::<f64>().unwrap().to_bits(),
                    v.to_bits(),
                    "{text}"
                );
            }
        }
        while checked < 20_000 {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let x = f64::from_bits(state);
            if !x.is_finite() {
                continue;
            }
            checked += 1;
            let text = float_text(x);
            assert_eq!(
                text.parse::<f64>().unwrap().to_bits(),
                x.to_bits(),
                "{text}"
            );
            assert!(text.contains(['.', 'e']), "{text}");
            assert!(serde_json::from_str::<serde_json::Value>(&text)
                .unwrap()
                .is_f64());
        }
    }
}
