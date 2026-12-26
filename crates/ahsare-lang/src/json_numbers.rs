//! How numbers cross JSON, the same in every engine (`aot_runtime.c` mirrors this file).
//!
//! **Writing.** A finite Float is written with the shortest digits that read back to the same
//! double, and always with a decimal point or an exponent, so it reads back as a Float at
//! every magnitude: `1e16`, `1.5e-7`, `100.0`, `-0.0`. The spelling is Ahsare's own rule, not
//! whatever the JSON library of the day prints, so the bytes stay stable across releases.
//!
//! **Exact reading.** `json_decode_exact` refuses a document `json_decode` would read with a
//! loss. Reading is one parser written twice, here and in `aot_runtime.c`, so both engines
//! report the same messages at the same byte offsets.
//!
//! - an integer (no `.` or exponent) outside the 64-bit `Int` range: `json_decode` reads it
//!   as an approximate Float, so two different ids could become one value;
//! - a number with non-zero digits that reads as zero (`1e-400`);
//! - a key repeated inside one object: `json_decode` keeps the last value.

use crate::error::LangError;
use crate::value::Value;
use std::io;

/// Extract only the significant digits from serde_json's shortest representation.
/// Its choice of decimal point, exponent notation and padding is ignored. The
/// spelling returned to programs stays under the control of `float_text`.
fn shortest_digits(x: f64) -> (String, i32) {
    let text = serde_json::to_string(&x.abs()).expect("finite JSON float");
    let (mantissa, exponent) = match text.split_once('e') {
        Some((m, e)) => (m, e.parse::<i32>().expect("decimal exponent")),
        None => (text.as_str(), 0),
    };
    let point = mantissa.find('.').unwrap_or(mantissa.len());
    let digits = mantissa.replace('.', "");
    let significant = digits.trim_start_matches('0');
    let leading = digits.len() - significant.len();
    let kk = exponent + point as i32 - leading as i32;
    (significant.trim_end_matches('0').to_owned(), kk)
}

/// The shortest decimal digits of a finite, non-zero `x` and their exponent:
/// `x ≈ 0.d1d2…dn × 10^kk`. The rule, spelt out so that `aot_runtime.c` can follow it step by
/// step: take the fewest digits `p` for which some `p`-digit decimal reads back as `x`; that
/// decimal is the one closest to `x`, ties to an even last digit. The correctly rounded
/// `p`-digit decimal is tried first, then its neighbour on the other side of `x` (where the
/// rounding interval of a power of two is lopsided).
#[cfg(test)]
fn reference_digits(x: f64) -> (String, i32) {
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
#[cfg(test)]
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
pub fn to_text(value: &serde_json::Value) -> Result<String, String> {
    use serde::Serialize;
    let mut buf = Vec::new();
    let mut ser = serde_json::Serializer::with_formatter(&mut buf, Floats);
    value.serialize(&mut ser).map_err(|e| e.to_string())?;
    String::from_utf8(buf).map_err(|e| e.to_string())
}

/// Reads JSON text into a value: the same algorithm as `jp_value` in `aot_runtime.c`, step
/// for step, so both engines accept the same documents, build the same values and fail with
/// the same message at the same byte (`JSON decoding failed at byte N`). With `exact`
/// (`json_decode_exact`) it also refuses what the plain reading would change (see the module
/// documentation).
pub(crate) fn decode(src: &str, exact: bool) -> Result<Value, LangError> {
    let mut p = Parser {
        b: src.as_bytes(),
        k: 0,
        depth: 0,
        exact,
    };
    let out = p.value()?;
    p.ws();
    if p.k != p.b.len() {
        return Err(p.fail());
    }
    Ok(out)
}

struct Parser<'a> {
    b: &'a [u8],
    k: usize,
    depth: usize,
    exact: bool,
}

impl Parser<'_> {
    fn fail(&self) -> LangError {
        LangError::RuntimeError(format!("JSON decoding failed at byte {}", self.k))
    }

    fn at(&self) -> Option<u8> {
        self.b.get(self.k).copied()
    }

    fn ws(&mut self) {
        while matches!(self.at(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.k += 1;
        }
    }

    fn lit(&mut self, word: &[u8]) -> bool {
        if self.b[self.k..].starts_with(word) {
            self.k += word.len();
            true
        } else {
            false
        }
    }

    fn digit(&self) -> bool {
        self.at().is_some_and(|c| c.is_ascii_digit())
    }

    fn hex4(&mut self) -> Result<u32, LangError> {
        if self.k + 4 > self.b.len() {
            return Err(self.fail());
        }
        let mut v = 0u32;
        for _ in 0..4 {
            let c = self.b[self.k];
            self.k += 1;
            let d = match c {
                b'0'..=b'9' => c - b'0',
                b'a'..=b'f' => c - b'a' + 10,
                b'A'..=b'F' => c - b'A' + 10,
                _ => return Err(self.fail()),
            };
            v = (v << 4) | u32::from(d);
        }
        Ok(v)
    }

    fn string(&mut self) -> Result<String, LangError> {
        let mut out: Vec<u8> = Vec::new();
        self.k += 1; // opening quote
        loop {
            let Some(c) = self.at() else {
                return Err(self.fail());
            };
            self.k += 1;
            if c == b'"' {
                break;
            }
            if c < 0x20 {
                return Err(self.fail());
            }
            if c != b'\\' {
                out.push(c);
                continue;
            }
            let Some(c) = self.at() else {
                return Err(self.fail());
            };
            self.k += 1;
            match c {
                b'"' | b'\\' | b'/' => out.push(c),
                b'n' => out.push(b'\n'),
                b't' => out.push(b'\t'),
                b'r' => out.push(b'\r'),
                b'b' => out.push(8),
                b'f' => out.push(12),
                b'u' => {
                    let mut cp = self.hex4()?;
                    if (0xD800..0xDC00).contains(&cp) {
                        if !self.lit(b"\\u") {
                            return Err(self.fail());
                        }
                        let lo = self.hex4()?;
                        if !(0xDC00..=0xDFFF).contains(&lo) {
                            return Err(self.fail());
                        }
                        cp = 0x10000 + ((cp - 0xD800) << 10) + (lo - 0xDC00);
                    } else if (0xDC00..=0xDFFF).contains(&cp) {
                        return Err(self.fail());
                    }
                    let ch = char::from_u32(cp).ok_or_else(|| self.fail())?;
                    let mut buf = [0u8; 4];
                    out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                }
                _ => return Err(self.fail()),
            }
        }
        // The text was valid UTF-8 and escapes add whole characters.
        String::from_utf8(out).map_err(|_| self.fail())
    }

    fn number(&mut self) -> Result<Value, LangError> {
        let s = self.k;
        let mut is_float = false;
        if self.at() == Some(b'-') {
            self.k += 1;
        }
        if !self.digit() {
            return Err(self.fail());
        }
        if self.at() == Some(b'0') {
            self.k += 1;
            if self.digit() {
                return Err(self.fail()); // leading zero
            }
        } else {
            while self.digit() {
                self.k += 1;
            }
        }
        if self.at() == Some(b'.') {
            is_float = true;
            self.k += 1;
            if !self.digit() {
                return Err(self.fail());
            }
            while self.digit() {
                self.k += 1;
            }
        }
        if matches!(self.at(), Some(b'e' | b'E')) {
            is_float = true;
            self.k += 1;
            if matches!(self.at(), Some(b'+' | b'-')) {
                self.k += 1;
            }
            if !self.digit() {
                return Err(self.fail());
            }
            while self.digit() {
                self.k += 1;
            }
        }
        let text = std::str::from_utf8(&self.b[s..self.k]).unwrap_or("");
        if !is_float {
            if let Ok(v) = text.parse::<i64>() {
                // `-0` reads as the float -0.0.
                return Ok(if v == 0 && text.starts_with('-') {
                    Value::Float(-0.0)
                } else {
                    Value::Int(v)
                });
            }
            if self.exact {
                return Err(LangError::RuntimeError(format!(
                    "JSON integer out of Int range at byte {s}"
                )));
            }
            // Python reads every whole number exactly (docs/DESIGN_V89.md).
            if crate::dict::python_rules_running() {
                if let Some(b) = crate::bigint::Big::parse(text) {
                    return Ok(b.into_value());
                }
            }
        }
        let f = text.parse::<f64>().unwrap_or(f64::INFINITY);
        if !f.is_finite() {
            self.k = s;
            return Err(LangError::RuntimeError(format!(
                "JSON number out of range at byte {s}"
            )));
        }
        if self.exact && f == 0.0 {
            let mantissa = text.split(['e', 'E']).next().unwrap_or("");
            if mantissa.bytes().any(|c| matches!(c, b'1'..=b'9')) {
                return Err(LangError::RuntimeError(format!(
                    "JSON number underflows to zero at byte {s}"
                )));
            }
        }
        Ok(Value::Float(f))
    }

    fn value(&mut self) -> Result<Value, LangError> {
        self.ws();
        let Some(c) = self.at() else {
            return Err(self.fail());
        };
        self.depth += 1;
        if self.depth > 128 {
            return Err(LangError::RuntimeError("JSON nesting too deep".into()));
        }
        match c {
            b'{' => {
                // In the order of the text, as Python's `json.loads` keeps it.
                let mut map = crate::Dict::new();
                self.k += 1;
                self.ws();
                if self.at() == Some(b'}') {
                    self.k += 1;
                    self.depth -= 1;
                    return Ok(Value::map(map));
                }
                loop {
                    self.ws();
                    if self.at() != Some(b'"') {
                        return Err(self.fail());
                    }
                    let key_at = self.k;
                    let key = self.string()?;
                    if self.exact && map.contains_key(&key) {
                        return Err(LangError::RuntimeError(format!(
                            "Duplicate JSON key `{key}` at byte {key_at}"
                        )));
                    }
                    self.ws();
                    if self.at() != Some(b':') {
                        return Err(self.fail());
                    }
                    self.k += 1;
                    let val = self.value()?;
                    map.insert(key, val);
                    self.ws();
                    match self.at() {
                        Some(b',') => self.k += 1,
                        Some(b'}') => {
                            self.k += 1;
                            break;
                        }
                        _ => return Err(self.fail()),
                    }
                }
                self.depth -= 1;
                Ok(Value::map(map))
            }
            b'[' => {
                let mut items = Vec::new();
                self.k += 1;
                self.ws();
                if self.at() == Some(b']') {
                    self.k += 1;
                    self.depth -= 1;
                    return Ok(Value::list(items));
                }
                loop {
                    items.push(self.value()?);
                    self.ws();
                    match self.at() {
                        Some(b',') => self.k += 1,
                        Some(b']') => {
                            self.k += 1;
                            break;
                        }
                        _ => return Err(self.fail()),
                    }
                }
                self.depth -= 1;
                Ok(Value::list(items))
            }
            b'"' => {
                self.depth -= 1;
                Ok(Value::Str(crate::Text::from(self.string()?)))
            }
            _ => {
                self.depth -= 1;
                if self.lit(b"true") {
                    return Ok(Value::Bool(true));
                }
                if self.lit(b"false") {
                    return Ok(Value::Bool(false));
                }
                if self.lit(b"null") {
                    return Ok(Value::Unit);
                }
                self.number()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{decode, float_text};

    fn check(src: &str) -> Result<(), String> {
        decode(src, true).map(|_| ()).map_err(|e| match e {
            crate::LangError::RuntimeError(m) => m,
            other => other.to_string(),
        })
    }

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

    #[test]
    fn fast_digits_match_original_including_rounding_boundaries() {
        let compare = |x: f64| {
            if x.is_finite() && x != 0.0 {
                assert_eq!(super::shortest_digits(x), super::reference_digits(x), "{x:e}");
            }
        };
        for exponent in 1..=2046_u64 {
            let center = exponent << 52;
            for bits in [center - 1, center, center + 1] {
                compare(f64::from_bits(bits));
            }
        }
        let mut bits = 0x9e37_79b9_7f4a_7c15_u64;
        for _ in 0..20_000 {
            bits ^= bits << 13;
            bits ^= bits >> 7;
            bits ^= bits << 17;
            compare(f64::from_bits(bits));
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
