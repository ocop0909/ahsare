//! Whole numbers past 64 bits, for programs read by Python's rules (docs/DESIGN_V89.md).
//!
//! A [`Big`] is a sign and the magnitude in 32-bit digits, the lowest first, with no zero
//! digit on top. A value only becomes a `Big` when it does not fit in an `Int`, and every
//! result that fits in one goes back to an `Int` ([`Big::into_value`]), so the two never
//! hold the same number.

use std::cmp::Ordering;

/// A whole number of any size: `neg` and the digits of its magnitude, lowest first.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Big {
    neg: bool,
    mag: Vec<u32>,
}

impl Big {
    /// The number `n`.
    pub fn from_i64(n: i64) -> Big {
        Big::from_parts(n < 0, n.unsigned_abs() as u128)
    }

    /// The number `n`.
    pub fn from_i128(n: i128) -> Big {
        Big::from_parts(n < 0, n.unsigned_abs())
    }

    /// The number as an `i128`, when it fits.
    pub fn to_i128(&self) -> Option<i128> {
        if self.mag.len() > 4 {
            return None;
        }
        let m = self
            .mag
            .iter()
            .rev()
            .fold(0u128, |acc, d| (acc << 32) | u128::from(*d));
        if self.neg {
            if m <= 1u128 << 127 {
                Some((m as i128).wrapping_neg())
            } else {
                None
            }
        } else {
            i128::try_from(m).ok()
        }
    }

    fn from_parts(neg: bool, mut m: u128) -> Big {
        let mut mag = Vec::new();
        while m > 0 {
            mag.push(m as u32);
            m >>= 32;
        }
        Big::make(neg, mag)
    }

    fn make(neg: bool, mut mag: Vec<u32>) -> Big {
        while mag.last() == Some(&0) {
            mag.pop();
        }
        Big {
            neg: neg && !mag.is_empty(),
            mag,
        }
    }

    pub fn is_zero(&self) -> bool {
        self.mag.is_empty()
    }

    pub fn is_negative(&self) -> bool {
        self.neg
    }

    /// The number as an `Int`, when it fits.
    pub fn to_i64(&self) -> Option<i64> {
        if self.mag.len() > 2 {
            return None;
        }
        let m = self
            .mag
            .iter()
            .rev()
            .fold(0u64, |acc, d| (acc << 32) | u64::from(*d));
        if self.neg {
            if m <= 1u64 << 63 {
                Some((m as i64).wrapping_neg())
            } else {
                None
            }
        } else {
            i64::try_from(m).ok()
        }
    }

    /// The nearest Float, rounded half to even as Python's `float(n)` rounds; `None` when
    /// it is too large for one.
    pub fn to_f64(&self) -> Option<f64> {
        let x: f64 = self.to_string().parse().ok()?;
        x.is_finite().then_some(x)
    }

    /// The whole part of a finite Float.
    pub fn from_f64(x: f64) -> Option<Big> {
        if !x.is_finite() {
            return None;
        }
        let t = x.trunc();
        Big::parse(&format!("{t:.0}"))
    }

    pub fn neg(&self) -> Big {
        Big::make(!self.neg, self.mag.clone())
    }

    pub fn abs(&self) -> Big {
        Big::make(false, self.mag.clone())
    }

    pub fn add(&self, other: &Big) -> Big {
        if self.neg == other.neg {
            return Big::make(self.neg, add_mag(&self.mag, &other.mag));
        }
        match cmp_mag(&self.mag, &other.mag) {
            Ordering::Equal => Big::make(false, Vec::new()),
            Ordering::Greater => Big::make(self.neg, sub_mag(&self.mag, &other.mag)),
            Ordering::Less => Big::make(other.neg, sub_mag(&other.mag, &self.mag)),
        }
    }

    pub fn sub(&self, other: &Big) -> Big {
        self.add(&other.neg())
    }

    pub fn mul(&self, other: &Big) -> Big {
        Big::make(self.neg != other.neg, mul_mag(&self.mag, &other.mag))
    }

    /// Python's `//` and `%`: the quotient rounded toward minus infinity, and the remainder
    /// with the sign of the divisor. `None` for a zero divisor.
    pub fn div_mod_floor(&self, other: &Big) -> Option<(Big, Big)> {
        if other.is_zero() {
            return None;
        }
        let (q, r) = div_mag(&self.mag, &other.mag);
        let mut q = Big::make(self.neg != other.neg, q);
        let mut r = Big::make(self.neg, r);
        if !r.is_zero() && r.neg != other.neg {
            q = q.sub(&Big::from_i64(1));
            r = r.add(other);
        }
        Some((q, r))
    }

    /// Division that cuts toward zero and the remainder with the sign of `self`: the steps
    /// of `/` and `%` on Ints, which the readings of Python's `//` and `%` are made of.
    pub fn div_mod_trunc(&self, other: &Big) -> Option<(Big, Big)> {
        if other.is_zero() {
            return None;
        }
        let (q, r) = div_mag(&self.mag, &other.mag);
        Some((Big::make(self.neg != other.neg, q), Big::make(self.neg, r)))
    }

    /// The digits of the magnitude in base 2, 8 or 16 (`bits` of 1, 3 or 4), lower case.
    pub fn power_of_two_digits(&self, bits: u32) -> String {
        let total = self.bit_length();
        if total == 0 {
            return "0".into();
        }
        let bit = |i: u64| -> u32 {
            let limb = (i / 32) as usize;
            self.mag.get(limb).map_or(0, |d| (d >> (i % 32)) & 1)
        };
        let count = total.div_ceil(u64::from(bits));
        let mut out = String::with_capacity(count as usize);
        for k in (0..count).rev() {
            let mut v = 0;
            for j in (0..u64::from(bits)).rev() {
                v = (v << 1) | bit(k * u64::from(bits) + j);
            }
            out.push(char::from_digit(v, 16).unwrap_or('0'));
        }
        out
    }

    /// `self ** e`.
    pub fn pow(&self, mut e: u64) -> Big {
        let mut base = self.clone();
        let mut acc = Big::from_i64(1);
        while e > 0 {
            if e & 1 == 1 {
                acc = acc.mul(&base);
            }
            e >>= 1;
            if e > 0 {
                base = base.mul(&base);
            }
        }
        acc
    }

    /// The number of bits of the magnitude (`int.bit_length`).
    pub fn bit_length(&self) -> u64 {
        match self.mag.last() {
            None => 0,
            Some(top) => 32 * (self.mag.len() as u64 - 1) + u64::from(32 - top.leading_zeros()),
        }
    }

    /// `self << k`.
    pub fn shl(&self, k: u64) -> Big {
        if self.is_zero() {
            return self.clone();
        }
        let (words, bits) = ((k / 32) as usize, (k % 32) as u32);
        let mut mag = vec![0u32; words];
        let mut carry = 0u32;
        for d in &self.mag {
            if bits == 0 {
                mag.push(*d);
            } else {
                mag.push((d << bits) | carry);
                carry = d >> (32 - bits);
            }
        }
        if carry != 0 {
            mag.push(carry);
        }
        Big::make(self.neg, mag)
    }

    /// `self >> k`, rounded toward minus infinity as Python shifts.
    pub fn shr(&self, k: u64) -> Big {
        let (words, bits) = ((k / 32) as usize, (k % 32) as u32);
        if words >= self.mag.len() {
            return Big::from_i64(if self.neg { -1 } else { 0 });
        }
        let mut lost = self.mag[..words].iter().any(|d| *d != 0);
        let rest = &self.mag[words..];
        let mut mag = Vec::with_capacity(rest.len());
        for (i, d) in rest.iter().enumerate() {
            let hi = rest.get(i + 1).copied().unwrap_or(0);
            mag.push(if bits == 0 {
                *d
            } else {
                (d >> bits) | (hi << (32 - bits))
            });
        }
        if bits != 0 && rest[0] & ((1u32 << bits) - 1) != 0 {
            lost = true;
        }
        let q = Big::make(self.neg, mag);
        if self.neg && lost {
            q.sub(&Big::from_i64(1))
        } else {
            q
        }
    }

    /// `&`, `|` and `^` on two's complement digits, as Python works them out.
    pub fn bit_op(&self, other: &Big, op: char) -> Big {
        let len = self.mag.len().max(other.mag.len()) + 1;
        let a = self.twos(len);
        let b = other.twos(len);
        let out: Vec<u32> = a
            .iter()
            .zip(&b)
            .map(|(x, y)| match op {
                '&' => x & y,
                '|' => x | y,
                _ => x ^ y,
            })
            .collect();
        Big::from_twos(out)
    }

    /// `~self`, `-self - 1`.
    pub fn invert(&self) -> Big {
        self.neg().sub(&Big::from_i64(1))
    }

    fn twos(&self, len: usize) -> Vec<u32> {
        let mut out = self.mag.clone();
        out.resize(len, 0);
        if self.neg {
            for d in &mut out {
                *d = !*d;
            }
            for d in &mut out {
                let (v, carry) = d.overflowing_add(1);
                *d = v;
                if !carry {
                    break;
                }
            }
        }
        out
    }

    fn from_twos(mut digits: Vec<u32>) -> Big {
        let neg = digits.last().is_some_and(|d| d >> 31 == 1);
        if neg {
            for d in &mut digits {
                *d = !*d;
            }
            for d in &mut digits {
                let (v, carry) = d.overflowing_add(1);
                *d = v;
                if !carry {
                    break;
                }
            }
        }
        Big::make(neg, digits)
    }

    /// Reads decimal digits with an optional sign (no spaces, no underscores).
    pub fn parse(text: &str) -> Option<Big> {
        let (neg, digits) = match text.as_bytes().first()? {
            b'-' => (true, &text[1..]),
            b'+' => (false, &text[1..]),
            _ => (false, text),
        };
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let mut mag: Vec<u32> = Vec::new();
        for chunk in digits.as_bytes().chunks(9) {
            let mut scale = 1u64;
            let mut v = 0u64;
            for b in chunk {
                v = v * 10 + u64::from(b - b'0');
                scale *= 10;
            }
            // mag = mag * scale + v
            let mut carry = v;
            for d in &mut mag {
                let t = u64::from(*d) * scale + carry;
                *d = t as u32;
                carry = t >> 32;
            }
            while carry > 0 {
                mag.push(carry as u32);
                carry >>= 32;
            }
        }
        Some(Big::make(neg, mag))
    }

    /// Compares two numbers.
    pub fn cmp(&self, other: &Big) -> Ordering {
        match (self.neg, other.neg) {
            (false, true) => Ordering::Greater,
            (true, false) => Ordering::Less,
            (false, false) => cmp_mag(&self.mag, &other.mag),
            (true, true) => cmp_mag(&other.mag, &self.mag),
        }
    }

    /// The number as an `Int` when it fits, else as a `Big`.
    pub fn into_value(self) -> crate::Value {
        match self.to_i64() {
            Some(n) => crate::Value::Int(n),
            None => crate::Value::Big(std::sync::Arc::new(self)),
        }
    }
}

impl std::fmt::Display for Big {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.mag.is_empty() {
            return f.write_str("0");
        }
        // Nine decimal digits at a time, by division of the magnitude by 10^9.
        let mut parts = Vec::new();
        let mut mag = self.mag.clone();
        while !mag.is_empty() {
            let mut rem = 0u64;
            for d in mag.iter_mut().rev() {
                let cur = (rem << 32) | u64::from(*d);
                *d = (cur / 1_000_000_000) as u32;
                rem = cur % 1_000_000_000;
            }
            while mag.last() == Some(&0) {
                mag.pop();
            }
            parts.push(rem as u32);
        }
        let mut out = String::with_capacity(parts.len() * 9 + 1);
        if self.neg {
            out.push('-');
        }
        let mut iter = parts.iter().rev();
        if let Some(top) = iter.next() {
            out.push_str(&top.to_string());
        }
        for p in iter {
            out.push_str(&format!("{p:09}"));
        }
        f.write_str(&out)
    }
}

fn cmp_mag(a: &[u32], b: &[u32]) -> Ordering {
    a.len()
        .cmp(&b.len())
        .then_with(|| a.iter().rev().cmp(b.iter().rev()))
}

fn add_mag(a: &[u32], b: &[u32]) -> Vec<u32> {
    let (long, short) = if a.len() >= b.len() { (a, b) } else { (b, a) };
    let mut out = Vec::with_capacity(long.len() + 1);
    let mut carry = 0u64;
    for (i, d) in long.iter().enumerate() {
        let t = u64::from(*d) + u64::from(short.get(i).copied().unwrap_or(0)) + carry;
        out.push(t as u32);
        carry = t >> 32;
    }
    if carry > 0 {
        out.push(carry as u32);
    }
    out
}

/// `a - b` for `a` at least `b`.
fn sub_mag(a: &[u32], b: &[u32]) -> Vec<u32> {
    let mut out = Vec::with_capacity(a.len());
    let mut borrow = 0i64;
    for (i, d) in a.iter().enumerate() {
        let mut t = i64::from(*d) - i64::from(b.get(i).copied().unwrap_or(0)) - borrow;
        if t < 0 {
            t += 1 << 32;
            borrow = 1;
        } else {
            borrow = 0;
        }
        out.push(t as u32);
    }
    out
}

fn mul_mag(a: &[u32], b: &[u32]) -> Vec<u32> {
    if a.is_empty() || b.is_empty() {
        return Vec::new();
    }
    let mut out = vec![0u32; a.len() + b.len()];
    for (i, x) in a.iter().enumerate() {
        let mut carry = 0u64;
        for (j, y) in b.iter().enumerate() {
            let t = u64::from(*x) * u64::from(*y) + u64::from(out[i + j]) + carry;
            out[i + j] = t as u32;
            carry = t >> 32;
        }
        let mut k = i + b.len();
        while carry > 0 {
            let t = u64::from(out[k]) + carry;
            out[k] = t as u32;
            carry = t >> 32;
            k += 1;
        }
    }
    out
}

/// The quotient and remainder of two magnitudes (`b` not zero), by Knuth's algorithm D.
fn div_mag(a: &[u32], b: &[u32]) -> (Vec<u32>, Vec<u32>) {
    if cmp_mag(a, b) == Ordering::Less {
        return (Vec::new(), a.to_vec());
    }
    if b.len() == 1 {
        let d = u64::from(b[0]);
        let mut q = vec![0u32; a.len()];
        let mut rem = 0u64;
        for i in (0..a.len()).rev() {
            let cur = (rem << 32) | u64::from(a[i]);
            q[i] = (cur / d) as u32;
            rem = cur % d;
        }
        return (q, vec![rem as u32]);
    }
    // Normalize so that the divisor's top digit has its top bit set.
    let s = b[b.len() - 1].leading_zeros();
    let shift = |v: &[u32], extra: bool| -> Vec<u32> {
        let mut out = Vec::with_capacity(v.len() + 1);
        let mut carry = 0u32;
        for d in v {
            if s == 0 {
                out.push(*d);
            } else {
                out.push((d << s) | carry);
                carry = d >> (32 - s);
            }
        }
        if extra {
            out.push(carry);
        }
        out
    };
    let v = shift(b, false);
    let mut u = shift(a, true);
    let n = v.len();
    let m = a.len() - n;
    let mut q = vec![0u32; m + 1];
    let base = 1u64 << 32;
    for j in (0..=m).rev() {
        let num = (u64::from(u[j + n]) << 32) | u64::from(u[j + n - 1]);
        let mut qhat = num / u64::from(v[n - 1]);
        let mut rhat = num % u64::from(v[n - 1]);
        while qhat >= base || qhat * u64::from(v[n - 2]) > ((rhat << 32) | u64::from(u[j + n - 2]))
        {
            qhat -= 1;
            rhat += u64::from(v[n - 1]);
            if rhat >= base {
                break;
            }
        }
        // u[j..j+n+1] -= qhat * v
        let mut borrow = 0i64;
        let mut carry = 0u64;
        for i in 0..n {
            let p = qhat * u64::from(v[i]) + carry;
            carry = p >> 32;
            let t = i64::from(u[i + j]) - borrow - (p & 0xFFFF_FFFF) as i64;
            u[i + j] = t as u32;
            borrow = i64::from(t < 0);
        }
        let t = i64::from(u[j + n]) - borrow - carry as i64;
        u[j + n] = t as u32;
        if t < 0 {
            // Added back once: qhat was one too large.
            qhat -= 1;
            let mut c = 0u64;
            for i in 0..n {
                let s2 = u64::from(u[i + j]) + u64::from(v[i]) + c;
                u[i + j] = s2 as u32;
                c = s2 >> 32;
            }
            u[j + n] = u[j + n].wrapping_add(c as u32);
        }
        q[j] = qhat as u32;
    }
    // The remainder: the low n digits of u, shifted back.
    let mut r = vec![0u32; n];
    for i in 0..n {
        r[i] = if s == 0 {
            u[i]
        } else {
            (u[i] >> s) | (u[i + 1] << (32 - s))
        };
    }
    (q, r)
}

#[cfg(test)]
mod tests {
    use super::Big;

    fn b(s: &str) -> Big {
        Big::parse(s).unwrap()
    }

    #[test]
    fn digits_read_and_written() {
        for s in [
            "0",
            "1",
            "-1",
            "4294967296",
            "18446744073709551616",
            "-340282366920938463463374607431768211457",
            "15511210043330985984000000",
        ] {
            assert_eq!(b(s).to_string(), s);
        }
        assert_eq!(b("-0").to_string(), "0");
        assert_eq!(b("+12").to_string(), "12");
    }

    #[test]
    fn sums_products_quotients() {
        let x = b("123456789012345678901234567890");
        let y = b("-987654321098765432109876543210987");
        assert_eq!(x.add(&y).to_string(), "-987530864309753086430975308643097");
        assert_eq!(
            x.mul(&y).to_string(),
            "-121932631137021795226185032733744775182992648986186782045407430"
        );
        let (q, r) = y.div_mod_floor(&x).unwrap();
        assert_eq!(
            (q.to_string(), r.to_string()),
            (
                "-8001".to_string(),
                "123447789012344778901234476903".to_string()
            )
        );
        let (q, r) = b("100000000000000000000").div_mod_floor(&b("-7")).unwrap();
        assert_eq!(
            (q.to_string(), r.to_string()),
            ("-14285714285714285715".to_string(), "-5".to_string())
        );
        assert_eq!(
            b("2").pow(100).to_string(),
            "1267650600228229401496703205376"
        );
        assert_eq!(b("-3").pow(41).to_string(), "-36472996377170786403");
    }

    #[test]
    fn shifts_and_bits() {
        assert_eq!(
            b("1").shl(100).to_string(),
            "1267650600228229401496703205376"
        );
        assert_eq!(
            b("-1267650600228229401496703205377").shr(100).to_string(),
            "-2"
        );
        let x = b("340282366920938463463374607431768211455");
        assert_eq!(
            x.bit_op(&b("18446744073709551615"), '&').to_string(),
            "18446744073709551615"
        );
        assert_eq!(
            b("-5").bit_op(&b("18446744073709551615"), '&').to_string(),
            "18446744073709551611"
        );
        assert_eq!(b("-5").bit_op(&b("3"), '|').to_string(), "-5");
        assert_eq!(b("-5").bit_op(&b("-3"), '^').to_string(), "6");
        assert_eq!(b("18446744073709551616").bit_length(), 65);
    }
}
