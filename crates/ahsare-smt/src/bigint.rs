//! Exact arbitrary-precision signed integers and rationals for sound
//! overflow-free linear arithmetic and Simplex feasibility checking.

use std::cmp::Ordering;
use std::ops::{Add, Div, Mul, Neg, Sub};

/// Unsigned arbitrary-precision integer in little-endian base-`2^32` limbs.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
struct BigUint {
    limbs: Vec<u32>,
}

impl BigUint {
    const fn zero() -> Self {
        Self { limbs: Vec::new() }
    }

    fn from_u128(mut v: u128) -> Self {
        let mut limbs = Vec::new();
        while v != 0 {
            limbs.push(v as u32);
            v >>= 32;
        }
        Self { limbs }
    }

    fn trim(&mut self) {
        while matches!(self.limbs.last(), Some(&0)) {
            self.limbs.pop();
        }
    }

    fn is_zero(&self) -> bool {
        self.limbs.is_empty()
    }

    fn is_one(&self) -> bool {
        self.limbs.len() == 1 && self.limbs[0] == 1
    }

    fn bit_len(&self) -> usize {
        match self.limbs.last() {
            None => 0,
            Some(&top) => (self.limbs.len() - 1) * 32 + (32 - top.leading_zeros() as usize),
        }
    }

    fn get_bit(&self, idx: usize) -> u32 {
        let limb_idx = idx / 32;
        let bit_idx = idx % 32;
        if limb_idx < self.limbs.len() {
            (self.limbs[limb_idx] >> bit_idx) & 1
        } else {
            0
        }
    }

    fn set_bit(&mut self, idx: usize) {
        let limb_idx = idx / 32;
        let bit_idx = idx % 32;
        if limb_idx >= self.limbs.len() {
            self.limbs.resize(limb_idx + 1, 0);
        }
        self.limbs[limb_idx] |= 1u32 << bit_idx;
    }

    fn shl1_add_bit(&mut self, bit: u32) {
        let mut carry = bit;
        for limb in &mut self.limbs {
            let next_carry = *limb >> 31;
            *limb = (*limb << 1) | carry;
            carry = next_carry;
        }
        if carry != 0 {
            self.limbs.push(carry);
        }
    }

    fn to_u128(&self) -> Option<u128> {
        if self.limbs.len() > 4 {
            return None;
        }
        let mut acc = 0u128;
        for (i, &limb) in self.limbs.iter().enumerate() {
            acc |= (limb as u128) << (i * 32);
        }
        Some(acc)
    }

    fn cmp_u(&self, other: &Self) -> Ordering {
        if self.limbs.len() != other.limbs.len() {
            return self.limbs.len().cmp(&other.limbs.len());
        }
        for (a, b) in self.limbs.iter().rev().zip(other.limbs.iter().rev()) {
            match a.cmp(b) {
                Ordering::Equal => continue,
                ord => return ord,
            }
        }
        Ordering::Equal
    }

    fn add_u(&self, other: &Self) -> Self {
        let n = self.limbs.len().max(other.limbs.len());
        let mut out = Vec::with_capacity(n + 1);
        let mut carry: u64 = 0;
        for i in 0..n {
            let a = *self.limbs.get(i).unwrap_or(&0) as u64;
            let b = *other.limbs.get(i).unwrap_or(&0) as u64;
            let sum = a + b + carry;
            out.push(sum as u32);
            carry = sum >> 32;
        }
        if carry != 0 {
            out.push(carry as u32);
        }
        let mut res = Self { limbs: out };
        res.trim();
        res
    }

    /// Requires `self >= other`.
    fn sub_u(&self, other: &Self) -> Self {
        let mut out = Vec::with_capacity(self.limbs.len());
        let mut borrow: i64 = 0;
        for i in 0..self.limbs.len() {
            let a = self.limbs[i] as i64;
            let b = *other.limbs.get(i).unwrap_or(&0) as i64;
            let mut diff = a - b - borrow;
            if diff < 0 {
                diff += 1i64 << 32;
                borrow = 1;
            } else {
                borrow = 0;
            }
            out.push(diff as u32);
        }
        let mut res = Self { limbs: out };
        res.trim();
        res
    }

    fn mul_u(&self, other: &Self) -> Self {
        if self.is_zero() || other.is_zero() {
            return Self::zero();
        }
        let mut out = vec![0u32; self.limbs.len() + other.limbs.len()];
        for (i, &a) in self.limbs.iter().enumerate() {
            let mut carry: u64 = 0;
            for (j, &b) in other.limbs.iter().enumerate() {
                let prod = (a as u64) * (b as u64) + (out[i + j] as u64) + carry;
                out[i + j] = prod as u32;
                carry = prod >> 32;
            }
            out[i + other.limbs.len()] = carry as u32;
        }
        let mut res = Self { limbs: out };
        res.trim();
        res
    }

    fn div_rem_u(&self, divisor: &Self) -> (Self, Self) {
        assert!(!divisor.is_zero(), "division by zero");
        match self.cmp_u(divisor) {
            Ordering::Less => return (Self::zero(), self.clone()),
            Ordering::Equal => {
                let mut q = Self::zero();
                q.set_bit(0);
                return (q, Self::zero());
            }
            Ordering::Greater => {}
        }

        let mut q = Self::zero();
        let mut r = Self::zero();
        for bit_idx in (0..self.bit_len()).rev() {
            r.shl1_add_bit(self.get_bit(bit_idx));
            if r.cmp_u(divisor) != Ordering::Less {
                r = r.sub_u(divisor);
                q.set_bit(bit_idx);
            }
        }
        q.trim();
        r.trim();
        (q, r)
    }

    fn gcd_u(mut a: Self, mut b: Self) -> Self {
        while !b.is_zero() {
            let (_, r) = a.div_rem_u(&b);
            a = b;
            b = r;
        }
        a
    }
}

/// Exact signed arbitrary-precision integer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BigInt {
    sign: i8, // -1, 0, or 1
    mag: BigUint,
}

impl Default for BigInt {
    fn default() -> Self {
        Self::zero()
    }
}

impl BigInt {
    pub const fn zero() -> Self {
        Self {
            sign: 0,
            mag: BigUint::zero(),
        }
    }

    pub fn one() -> Self {
        Self::from_i64(1)
    }

    pub fn from_i64(v: i64) -> Self {
        Self::from_i128(v as i128)
    }

    pub fn from_i128(v: i128) -> Self {
        if v == 0 {
            Self::zero()
        } else if v > 0 {
            Self {
                sign: 1,
                mag: BigUint::from_u128(v as u128),
            }
        } else {
            Self {
                sign: -1,
                mag: BigUint::from_u128(v.unsigned_abs()),
            }
        }
    }

    fn from_parts(sign: i8, mut mag: BigUint) -> Self {
        mag.trim();
        if mag.is_zero() || sign == 0 {
            Self::zero()
        } else {
            Self {
                sign: if sign > 0 { 1 } else { -1 },
                mag,
            }
        }
    }

    pub fn is_zero(&self) -> bool {
        self.sign == 0
    }

    pub fn is_one(&self) -> bool {
        self.sign == 1 && self.mag.is_one()
    }

    pub fn is_pos(&self) -> bool {
        self.sign > 0
    }

    pub fn is_neg(&self) -> bool {
        self.sign < 0
    }

    pub fn abs(&self) -> Self {
        if self.is_zero() {
            Self::zero()
        } else {
            Self {
                sign: 1,
                mag: self.mag.clone(),
            }
        }
    }

    pub fn to_i64(&self) -> Option<i64> {
        let v = self.to_i128()?;
        i64::try_from(v).ok()
    }

    pub fn to_i128(&self) -> Option<i128> {
        let u = self.mag.to_u128()?;
        if self.sign >= 0 {
            i128::try_from(u).ok()
        } else if u == (i128::MAX as u128) + 1 {
            Some(i128::MIN)
        } else {
            i128::try_from(u).ok().map(|x| -x)
        }
    }

    pub fn gcd(&self, other: &Self) -> Self {
        if self.is_zero() {
            return other.abs();
        }
        if other.is_zero() {
            return self.abs();
        }
        Self::from_parts(1, BigUint::gcd_u(self.mag.clone(), other.mag.clone()))
    }

    /// Truncating division and remainder: `a == q * b + r`.
    pub fn div_rem(&self, divisor: &Self) -> (Self, Self) {
        assert!(!divisor.is_zero(), "division by zero");
        if self.is_zero() {
            return (Self::zero(), Self::zero());
        }
        let (q_mag, r_mag) = self.mag.div_rem_u(&divisor.mag);
        let q = Self::from_parts(self.sign * divisor.sign, q_mag);
        let r = Self::from_parts(self.sign, r_mag);
        (q, r)
    }

    /// Floor division: `floor(self / divisor)`.
    pub fn floor_div(&self, divisor: &Self) -> Self {
        assert!(!divisor.is_zero(), "division by zero");
        if self.is_zero() {
            return Self::zero();
        }
        let (q_mag, r_mag) = self.mag.div_rem_u(&divisor.mag);
        if r_mag.is_zero() || self.sign == divisor.sign {
            Self::from_parts(self.sign * divisor.sign, q_mag)
        } else {
            let one = BigUint::from_u128(1);
            Self::from_parts(-1, q_mag.add_u(&one))
        }
    }

    /// Ceiling division: `ceil(self / divisor)`.
    pub fn ceil_div(&self, divisor: &Self) -> Self {
        -((-self).floor_div(divisor))
    }
}

impl Ord for BigInt {
    fn cmp(&self, other: &Self) -> Ordering {
        match self.sign.cmp(&other.sign) {
            Ordering::Equal => match self.sign {
                0 => Ordering::Equal,
                1 => self.mag.cmp_u(&other.mag),
                _ => other.mag.cmp_u(&self.mag),
            },
            ord => ord,
        }
    }
}

impl PartialOrd for BigInt {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Neg for &BigInt {
    type Output = BigInt;

    fn neg(self) -> BigInt {
        BigInt {
            sign: -self.sign,
            mag: self.mag.clone(),
        }
    }
}

impl Neg for BigInt {
    type Output = BigInt;

    fn neg(mut self) -> BigInt {
        self.sign = -self.sign;
        self
    }
}

impl Add for &BigInt {
    type Output = BigInt;

    fn add(self, other: &BigInt) -> BigInt {
        if self.is_zero() {
            return other.clone();
        }
        if other.is_zero() {
            return self.clone();
        }
        if self.sign == other.sign {
            BigInt::from_parts(self.sign, self.mag.add_u(&other.mag))
        } else {
            match self.mag.cmp_u(&other.mag) {
                Ordering::Equal => BigInt::zero(),
                Ordering::Greater => BigInt::from_parts(self.sign, self.mag.sub_u(&other.mag)),
                Ordering::Less => BigInt::from_parts(other.sign, other.mag.sub_u(&self.mag)),
            }
        }
    }
}

impl Sub for &BigInt {
    type Output = BigInt;

    fn sub(self, other: &BigInt) -> BigInt {
        self + &(-other)
    }
}

impl Mul for &BigInt {
    type Output = BigInt;

    fn mul(self, other: &BigInt) -> BigInt {
        if self.is_zero() || other.is_zero() {
            return BigInt::zero();
        }
        BigInt::from_parts(self.sign * other.sign, self.mag.mul_u(&other.mag))
    }
}

/// Exact reduced rational number (`den > 0`, `gcd(|num|, den) == 1`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BigRational {
    num: BigInt,
    den: BigInt,
}

impl BigRational {
    pub fn zero() -> Self {
        Self {
            num: BigInt::zero(),
            den: BigInt::one(),
        }
    }

    pub fn from_bigint(num: BigInt) -> Self {
        Self {
            num,
            den: BigInt::one(),
        }
    }

    pub fn new(mut num: BigInt, mut den: BigInt) -> Self {
        assert!(!den.is_zero(), "rational denominator cannot be zero");
        if num.is_zero() {
            return Self::zero();
        }
        if den.is_neg() {
            num = -num;
            den = -den;
        }
        let g = num.gcd(&den);
        if !g.is_one() {
            num = num.div_rem(&g).0;
            den = den.div_rem(&g).0;
        }
        Self { num, den }
    }

    pub fn is_zero(&self) -> bool {
        self.num.is_zero()
    }

    pub fn is_pos(&self) -> bool {
        self.num.is_pos()
    }

    pub fn is_neg(&self) -> bool {
        self.num.is_neg()
    }

    pub fn is_integer(&self) -> bool {
        self.den.is_one()
    }

    pub fn to_i64(&self) -> Option<i64> {
        if self.is_integer() {
            self.num.to_i64()
        } else {
            None
        }
    }
}

impl Ord for BigRational {
    fn cmp(&self, other: &Self) -> Ordering {
        let lhs = &self.num * &other.den;
        let rhs = &other.num * &self.den;
        lhs.cmp(&rhs)
    }
}

impl PartialOrd for BigRational {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Neg for &BigRational {
    type Output = BigRational;

    fn neg(self) -> BigRational {
        BigRational {
            num: -&self.num,
            den: self.den.clone(),
        }
    }
}

impl Neg for BigRational {
    type Output = BigRational;

    fn neg(mut self) -> BigRational {
        self.num = -self.num;
        self
    }
}

impl Add for &BigRational {
    type Output = BigRational;

    fn add(self, other: &BigRational) -> BigRational {
        if self.is_zero() {
            return other.clone();
        }
        if other.is_zero() {
            return self.clone();
        }
        let num = &(&self.num * &other.den) + &(&other.num * &self.den);
        let den = &self.den * &other.den;
        BigRational::new(num, den)
    }
}

impl Sub for &BigRational {
    type Output = BigRational;

    fn sub(self, other: &BigRational) -> BigRational {
        self + &(-other)
    }
}

impl Mul for &BigRational {
    type Output = BigRational;

    fn mul(self, other: &BigRational) -> BigRational {
        if self.is_zero() || other.is_zero() {
            return BigRational::zero();
        }
        BigRational::new(&self.num * &other.num, &self.den * &other.den)
    }
}

impl Div for &BigRational {
    type Output = BigRational;

    fn div(self, other: &BigRational) -> BigRational {
        assert!(!other.is_zero(), "division by zero");
        if self.is_zero() {
            return BigRational::zero();
        }
        BigRational::new(&self.num * &other.den, &self.den * &other.num)
    }
}
