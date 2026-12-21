//! `sin`, `cos`, `tan`, `asin`, `acos`, `atan`, `atan2`, `exp`, `log`, `log2`, `log10` and
//! `hypot` with the same bits on every platform and in every engine (docs/DESIGN_V60.md).
//!
//! A platform's own `sin` or `log` may differ from another's in the last bit, so a program
//! printing `sin(1.3)` could print other digits on Windows than on Linux. Here every function
//! uses only the operations IEEE 754 rounds the same way everywhere (`+ - * /`, `sqrt`,
//! `floor`), in double-double arithmetic (about 106 bits), in a fixed order, and rounds once
//! at the end; the C runtime of `ahsare build` (`aot_runtime.c`, `ahs_dm_*`) runs the same
//! steps. With so many bits carried the result is the correctly rounded one except in cases
//! far rarer than any program meets.

use crate::stdlib::{
    dd_add, dd_div, dd_exp, dd_ln, dd_mul, scale_by_power_of_two, split_exponent, two_prod,
    two_sum, LN2,
};

type DD = (f64, f64);

/// `pi / 2` in four pieces, each the Float nearest what the earlier ones leave out.
const PIO2: [f64; 4] = [
    std::f64::consts::FRAC_PI_2,
    6.123_233_995_736_766e-17,
    -1.497_384_904_859_169_8e-33,
    5.562_271_104_316_826e-50,
];
const PIO2_DD: DD = (PIO2[0], PIO2[1]);
const PI_DD: DD = (std::f64::consts::PI, 1.224_646_799_147_353_2e-16);
const PIO4_DD: DD = (std::f64::consts::FRAC_PI_4, 3.061_616_997_868_383e-17);
const LN10: DD = (std::f64::consts::LN_10, -2.170_756_223_382_249_4e-16);

/// `1 / k!` for `k` from 0 to 7 as double-double, and from 0 to 29 as Floats.
const INV_FACT_DD: [DD; 8] = [
    (1.0, 0.0),
    (1.0, 0.0),
    (0.5, 0.0),
    (0.166_666_666_666_666_66, 9.251_858_538_542_97e-18),
    (0.041_666_666_666_666_664, 2.312_964_634_635_742_7e-18),
    (0.008_333_333_333_333_333, 1.156_482_317_317_871_4e-19),
    (0.001_388_888_888_888_889, -5.300_543_954_373_577e-20),
    (0.000_198_412_698_412_698_4, 1.720_955_829_342_070_5e-22),
];
const INV_FACT: [f64; 30] = [
    1.0,
    1.0,
    0.5,
    0.166_666_666_666_666_66,
    0.041_666_666_666_666_664,
    0.008_333_333_333_333_333,
    0.001_388_888_888_888_889,
    0.000_198_412_698_412_698_4,
    2.480_158_730_158_73e-5,
    2.755_731_922_398_589_3e-6,
    2.755_731_922_398_589e-7,
    2.505_210_838_544_172e-8,
    2.087_675_698_786_81e-9,
    1.605_904_383_682_161_3e-10,
    1.147_074_559_772_972_5e-11,
    7.647_163_731_819_816e-13,
    4.779_477_332_387_385e-14,
    2.811_457_254_345_520_6e-15,
    1.561_920_696_858_622_5e-16,
    8.220_635_246_624_33e-18,
    4.110_317_623_312_165e-19,
    1.957_294_106_339_126_3e-20,
    8.896_791_392_450_574e-22,
    3.868_170_170_630_684e-23,
    1.611_737_571_096_118_4e-24,
    6.446_950_284_384_474e-26,
    2.479_596_263_224_797_6e-27,
    9.183_689_863_795_546e-29,
    3.279_889_237_069_838e-30,
    1.130_996_288_644_771_6e-31,
];
/// `1/3`, `1/5`, `1/7` as double-double.
const THIRD: DD = (0.333_333_333_333_333_3, 1.850_371_707_708_594e-17);
const FIFTH: DD = (0.2, -1.110_223_024_625_156_6e-17);
const SEVENTH: DD = (0.142_857_142_857_142_85, 7.930_164_461_608_26e-18);
/// `atan(j / 8)` for `j` from 0 to 8, as double-double.
const ATAN_EIGHTHS: [DD; 9] = [
    (0.0, 0.0),
    (0.124_354_994_546_761_44, -3.125_324_142_453_938_3e-18),
    (0.244_978_663_126_864_14, 1.069_875_561_873_445_1e-17),
    (0.358_770_670_270_572_25, -2.462_381_558_263_863_5e-17),
    (0.463_647_609_000_806_1, 2.269_877_745_296_168_7e-17),
    (0.558_599_315_343_562_4, -5.455_630_548_591_626_4e-18),
    (0.643_501_108_793_284_4, 1.583_478_505_144_428_6e-17),
    (0.718_829_999_621_624_5, -2.147_838_844_445_698_3e-17),
    (std::f64::consts::FRAC_PI_4, 3.061_616_997_868_383e-17),
];
/// How far the quick forms may be from the exact value, relative to it. Their own error is
/// under 2^-69; this leaves room.
const QUICK_ERR: f64 = 1.355_252_715_606_880_5e-20; // 2^-66

/// The bits of `2 / pi` after the binary point, 64 to a word, for reducing large arguments.
const TWO_OVER_PI: [u64; 22] = [
    0xa2f9_836e_4e44_1529,
    0xfc27_57d1_f534_ddc0,
    0xdb62_9599_3c43_9041,
    0xfe51_63ab_debb_c561,
    0xb724_6e3a_424d_d2e0,
    0x0649_2eea_09d1_921c,
    0xfe1d_eb1c_b129_a73e,
    0xe882_35f5_2ebb_4484,
    0xe99c_7026_b45f_7e41,
    0x3991_d639_8353_39f4,
    0x9c84_5f8b_bdf9_283b,
    0x1ff8_97ff_de05_980f,
    0xef2f_118b_5a0a_6d1f,
    0x6d36_7ecf_27cb_09b7,
    0x4f46_3f66_9e5f_ea2d,
    0x7527_bac7_ebe5_f17b,
    0x3d07_39f7_8a52_92ea,
    0x6bfb_5fb1_1f8d_5d08,
    0x5603_3046_fc7b_6bab,
    0xf0cf_bc20_9af4_361d,
    0xa9e3_9161_5ee6_1b08,
    0x6599_855f_14a0_6840,
];

fn neg(x: DD) -> DD {
    (-x.0, -x.1)
}

fn round(x: DD) -> f64 {
    x.0 + x.1
}

/// `sqrt(x)` for `x >= 0`: the Float square root and one Newton step in double-double.
fn dd_sqrt(x: DD) -> DD {
    let s = x.0.sqrt();
    if s == 0.0 {
        return (0.0, 0.0);
    }
    let (p, e) = two_prod(s, s);
    let r = ((x.0 - p) - e) + x.1;
    let t = r / (2.0 * s);
    two_sum(s, t)
}

/// Bit `i` of `2 / pi` (bit 1 is the first after the point); 0 before it.
fn bit_of_two_over_pi(i: i64) -> u32 {
    if i < 1 {
        return 0;
    }
    let i = (i - 1) as usize;
    ((TWO_OVER_PI[i / 64] >> (63 - (i % 64))) & 1) as u32
}

/// `x mod pi/2` for a finite `x >= 0`: the number of quarter turns (mod 4) and what is left,
/// in `[-pi/4, pi/4]` or close to it.
fn reduce(x: f64) -> (u32, DD) {
    if x <= PIO4_DD.0 {
        return (0, (x, 0.0));
    }
    if x < 4_503_599_627_370_496.0 {
        // Below 2^52: `k` is a whole Float and each `k * piece` is exact as two Floats.
        let k = (x * std::f64::consts::FRAC_2_PI + 0.5).floor();
        let mut r = (x, 0.0);
        for piece in PIO2 {
            r = dd_add(r, neg(two_prod(k, piece)));
        }
        let quarter = (k % 4.0) as u32;
        return (quarter, r);
    }
    // Larger: `x = m * 2^e` with a whole `m < 2^53`, and only the bits of `2 / pi` from
    // `e - 1` on decide `x * 2/pi` mod 4 (Payne and Hanek). 192 of them, times `m`, give the
    // two bits of the whole part and 190 of the fraction.
    let bits = x.to_bits();
    let e = ((bits >> 52) & 0x7ff) as i64 - 1075;
    let m = (bits & ((1u64 << 52) - 1)) | (1u64 << 52);
    let mut window = [0u32; 6];
    for (j, limb) in window.iter_mut().enumerate() {
        let mut v = 0u32;
        for b in 0..32 {
            v = (v << 1) | bit_of_two_over_pi(e - 1 + (j as i64) * 32 + b);
        }
        *limb = v;
    }
    // The product, in 32-bit limbs, most significant first.
    let ml = [(m >> 32) as u32, m as u32];
    let mut prod = [0u128; 8];
    for (a, &ma) in ml.iter().enumerate() {
        for (b, &wb) in window.iter().enumerate() {
            prod[a + b + 1] += u128::from(ma) * u128::from(wb);
        }
    }
    let mut limbs = [0u32; 8];
    let mut carry = 0u128;
    for k in (0..8).rev() {
        let v = prod[k] + carry;
        limbs[k] = v as u32;
        carry = v >> 32;
    }
    // The low 192 bits are limbs 2..8; bits 191 and 190 are the whole part.
    let mut low = [limbs[2], limbs[3], limbs[4], limbs[5], limbs[6], limbs[7]];
    let mut quarter = low[0] >> 30;
    low[0] &= 0x3fff_ffff;
    let mut negative = false;
    if low[0] & 0x2000_0000 != 0 {
        // Half a quarter turn or more: one more turn, and the fraction is `-(1 - f)`.
        quarter = (quarter + 1) & 3;
        negative = true;
        let mut borrow = 0i64;
        for k in (0..6).rev() {
            let top: i64 = if k == 0 { 0x4000_0000 } else { 0 };
            let v = top - i64::from(low[k]) - borrow;
            if v < 0 {
                low[k] = (v + (1i64 << 32)) as u32;
                borrow = 1;
            } else {
                low[k] = v as u32;
                borrow = 0;
            }
        }
    }
    // The fraction is `low / 2^190`: its first 106 bits as two Floats.
    let take = |from: u32, count: u32| -> u64 {
        // Bits counted from the top of the 190-bit fraction (bit 0 is worth 1/2).
        let mut v = 0u64;
        for b in from..from + count {
            let pos = b + 2; // two bits of whole part before the fraction
            let limb = low[(pos / 32) as usize];
            v = (v << 1) | u64::from((limb >> (31 - pos % 32)) & 1);
        }
        v
    };
    let hi = take(0, 53) as f64 * 1.110_223_024_625_156_5e-16; // 2^-53
    let lo = take(53, 53) as f64 * 1.232_595_164_407_831e-32; // 2^-106
    let f = two_sum(hi, lo);
    let mut r = dd_mul(f, PIO2_DD);
    if negative {
        r = neg(r);
    }
    (quarter, r)
}

/// The Float nearest `v` when `v` is within `rel * |v|` of the exact value and no Float
/// halfway point lies that close: then the exact value rounds to the same Float. `None` when
/// that cannot be told, and the careful form decides (Ziv's way).
fn settled(v: DD, rel: f64) -> Option<f64> {
    let (h, l) = two_sum(v.0, v.1);
    if !h.is_finite() {
        return None;
    }
    if h == 0.0 {
        return if l == 0.0 { Some(h) } else { None };
    }
    let a = h.abs();
    if a < 1e-290 {
        return None;
    }
    let e = a * rel;
    let bits = a.to_bits();
    let up = f64::from_bits(bits + 1) - a;
    let down = a - f64::from_bits(bits - 1);
    let lm = if h > 0.0 { l } else { -l };
    if lm + e < up * 0.5 && lm - e > -down * 0.5 {
        Some(h)
    } else {
        None
    }
}

/// `sin(r)` and `cos(r)` for `|r| <= pi/4` (or a little more): the first terms of the
/// series in double-double, the small rest as Floats.
fn sin_quick(r: DD) -> DD {
    let z = dd_mul(r, r);
    let zh = z.0;
    // sum over j of (-1)^j z^j / (2j + 9)!
    let mut p = INV_FACT[29];
    let mut k = 27;
    while k >= 9 {
        p = INV_FACT[k] - zh * p;
        k -= 2;
    }
    let mut a = dd_add(neg(INV_FACT_DD[7]), dd_mul(z, (p, 0.0)));
    a = dd_add(INV_FACT_DD[5], dd_mul(z, a));
    a = dd_add(neg(INV_FACT_DD[3]), dd_mul(z, a));
    dd_add(r, dd_mul(r, dd_mul(z, a)))
}

fn cos_quick(r: DD) -> DD {
    let z = dd_mul(r, r);
    let zh = z.0;
    // sum over j of (-1)^j z^j / (2j + 8)!
    let mut p = INV_FACT[28];
    let mut k = 26;
    while k >= 8 {
        p = INV_FACT[k] - zh * p;
        k -= 2;
    }
    let mut a = dd_add(neg(INV_FACT_DD[6]), dd_mul(z, (p, 0.0)));
    a = dd_add(INV_FACT_DD[4], dd_mul(z, a));
    a = dd_add((-0.5, 0.0), dd_mul(z, a));
    dd_add((1.0, 0.0), dd_mul(z, a))
}

/// The quick `sin(x)` and `cos(x)`, for `|x| < 2^20` whose remainder is not tiny.
fn sin_cos_quick(x: f64) -> Option<(DD, DD)> {
    let ax = x.abs();
    if ax >= 1_048_576.0 {
        return None;
    }
    let (q, r) = reduce(ax);
    if r.0.abs() < 9.313_225_746_154_785e-10 && ax > PIO4_DD.0 {
        return None;
    }
    let (s, c) = (sin_quick(r), cos_quick(r));
    let (s, c) = match q {
        0 => (s, c),
        1 => (c, neg(s)),
        2 => (neg(s), neg(c)),
        _ => (neg(c), s),
    };
    Some(if x < 0.0 { (neg(s), c) } else { (s, c) })
}

/// The quick `atan(x)` for `x >= 0` finite: `atan(j/8)` from a table plus the series of
/// `atan(t)`, `t = (x - j/8) / (1 + x j/8)`, `|t| <= 1/16`.
fn atan_quick(x: DD) -> DD {
    if x.0 > 1.0 {
        let inner = atan_quick(dd_div((1.0, 0.0), x));
        return dd_add(PIO2_DD, neg(inner));
    }
    let j = (x.0 * 8.0 + 0.5).floor();
    let c = j * 0.125;
    let t = dd_div(
        dd_add(x, (-c, 0.0)),
        dd_add((1.0, 0.0), dd_mul(x, (c, 0.0))),
    );
    let w = dd_mul(t, t);
    let wh = w.0;
    // sum over i of (-1)^i w^i / (2i + 5)
    let mut q = 1.0 / 23.0;
    let mut odd = 21.0;
    while odd >= 5.0 {
        q = 1.0 / odd - wh * q;
        odd -= 2.0;
    }
    let mut a = dd_add(neg(THIRD), dd_mul(w, (q, 0.0)));
    a = dd_add((1.0, 0.0), dd_mul(w, a));
    dd_add(ATAN_EIGHTHS[j as usize], dd_mul(t, a))
}

/// The quick `ln(x)` for a finite `x > 0`: `x = m 2^k`, `ln(m) = 2 atanh(z)` with
/// `z = (m - 1)/(m + 1)`, the first terms in double-double.
fn ln_quick(x: f64) -> DD {
    let (m, k) = split_exponent(x);
    let z = dd_div((m - 1.0, 0.0), two_sum(m, 1.0));
    let w = dd_mul(z, z);
    let wh = w.0;
    // sum over i of w^i / (2i + 9)
    let mut q = 1.0 / 29.0;
    let mut odd = 27.0;
    while odd >= 9.0 {
        q = 1.0 / odd + wh * q;
        odd -= 2.0;
    }
    let mut a = dd_add(SEVENTH, dd_mul(w, (q, 0.0)));
    a = dd_add(FIFTH, dd_mul(w, a));
    a = dd_add(THIRD, dd_mul(w, a));
    a = dd_add((1.0, 0.0), dd_mul(w, a));
    let lnm = dd_mul(z, a);
    dd_add(dd_mul(LN2, (k as f64, 0.0)), (2.0 * lnm.0, 2.0 * lnm.1))
}

/// The quick `e ** t` for a double-double `t` known to within `slack` (absolute): `None`
/// when the result is not a normal Float or its rounding cannot be told.
fn exp_quick(t: DD, slack: f64) -> Option<f64> {
    if !(t.0 > -707.0 && t.0 < 709.0) {
        return None;
    }
    let n = (t.0 * std::f64::consts::LOG2_E + 0.5).floor();
    let r = dd_add(t, neg(dd_mul(LN2, (n, 0.0))));
    let rh = r.0;
    // sum over j of r^j / (j + 6)!
    let mut q = INV_FACT[18];
    let mut k = 17;
    while k >= 6 {
        q = INV_FACT[k] + rh * q;
        k -= 1;
    }
    let mut a = dd_add(INV_FACT_DD[5], dd_mul(r, (q, 0.0)));
    a = dd_add(INV_FACT_DD[4], dd_mul(r, a));
    a = dd_add(INV_FACT_DD[3], dd_mul(r, a));
    a = dd_add((0.5, 0.0), dd_mul(r, a));
    a = dd_add((1.0, 0.0), dd_mul(r, a));
    a = dd_add((1.0, 0.0), dd_mul(r, a));
    let v = settled(a, QUICK_ERR + slack)?;
    Some(scale_by_power_of_two(v, n as i64))
}

/// `b ** e` for finite `b > 0` and `e`, the quick way; `None` sends it the careful way.
pub(crate) fn power_quick(b: f64, e: f64) -> Option<f64> {
    let t = dd_mul(ln_quick(b), (e, 0.0));
    exp_quick(t, t.0.abs() * QUICK_ERR)
}

/// `sin(r)` and `cos(r)` for `|r| <= pi/4` (or a little more), as Taylor series in Horner
/// form: `r (1 - r^2/(2*3) (1 - r^2/(4*5) (...)))` and `1 - r^2/(1*2) (1 - ...)`.
fn sin_kernel(r: DD) -> DD {
    let z = dd_mul(r, r);
    let mut acc = (1.0, 0.0);
    let mut j = 14.0;
    while j >= 1.0 {
        let d = (2.0 * j) * (2.0 * j + 1.0);
        acc = dd_add((1.0, 0.0), neg(dd_div(dd_mul(z, acc), (d, 0.0))));
        j -= 1.0;
    }
    dd_mul(r, acc)
}

fn cos_kernel(r: DD) -> DD {
    let z = dd_mul(r, r);
    let mut acc = (1.0, 0.0);
    let mut j = 14.0;
    while j >= 1.0 {
        let d = (2.0 * j - 1.0) * (2.0 * j);
        acc = dd_add((1.0, 0.0), neg(dd_div(dd_mul(z, acc), (d, 0.0))));
        j -= 1.0;
    }
    acc
}

/// `sin(x)` and `cos(x)` as double-double, for a finite `x`.
fn sin_cos(x: f64) -> (DD, DD) {
    let (q, r) = reduce(x.abs());
    let (s, c) = (sin_kernel(r), cos_kernel(r));
    let (s, c) = match q {
        0 => (s, c),
        1 => (c, neg(s)),
        2 => (neg(s), neg(c)),
        _ => (neg(c), s),
    };
    if x < 0.0 {
        (neg(s), c)
    } else {
        (s, c)
    }
}

pub(crate) fn sin(x: f64) -> Option<f64> {
    if x.is_nan() {
        return Some(x);
    }
    if x.is_infinite() {
        return None;
    }
    // `sin(-0.0)` is `-0.0`.
    if x == 0.0 {
        return Some(x);
    }
    if let Some(v) = sin_cos_quick(x).and_then(|(s, _)| settled(s, QUICK_ERR)) {
        return Some(v);
    }
    Some(round(sin_cos(x).0))
}

pub(crate) fn cos(x: f64) -> Option<f64> {
    if x.is_nan() {
        return Some(x);
    }
    if x.is_infinite() {
        return None;
    }
    if let Some(v) = sin_cos_quick(x).and_then(|(_, c)| settled(c, QUICK_ERR)) {
        return Some(v);
    }
    Some(round(sin_cos(x).1))
}

pub(crate) fn tan(x: f64) -> Option<f64> {
    if x.is_nan() {
        return Some(x);
    }
    if x.is_infinite() {
        return None;
    }
    if x == 0.0 {
        return Some(x);
    }
    if let Some(v) = sin_cos_quick(x).and_then(|(s, c)| settled(dd_div(s, c), 2.0 * QUICK_ERR)) {
        return Some(v);
    }
    let (s, c) = sin_cos(x);
    Some(round(dd_div(s, c)))
}

/// `atan(x)` for `x >= 0` (finite) as double-double: past 1 it is `pi/2 - atan(1/x)`; then
/// three halvings, `atan(t) = 2 atan(t / (1 + sqrt(1 + t^2)))`, bring `t` under `tan(pi/32)`
/// and a 17-term series ends it.
fn atan_dd(x: DD) -> DD {
    if x.0 > 1.0 {
        let inner = atan_dd(dd_div((1.0, 0.0), x));
        return dd_add(PIO2_DD, neg(inner));
    }
    let mut t = x;
    for _ in 0..3 {
        let root = dd_sqrt(dd_add((1.0, 0.0), dd_mul(t, t)));
        t = dd_div(t, dd_add((1.0, 0.0), root));
    }
    let z = dd_mul(t, t);
    let mut acc = dd_div((1.0, 0.0), (33.0, 0.0));
    let mut odd = 31.0;
    while odd >= 1.0 {
        acc = dd_add(dd_div((1.0, 0.0), (odd, 0.0)), neg(dd_mul(z, acc)));
        odd -= 2.0;
    }
    let a = dd_mul(t, acc);
    (a.0 * 8.0, a.1 * 8.0)
}

pub(crate) fn atan(x: f64) -> f64 {
    if x.is_nan() || x == 0.0 {
        return x;
    }
    if x.is_infinite() {
        return PIO2_DD.0.copysign(x);
    }
    let a = settled(atan_quick((x.abs(), 0.0)), QUICK_ERR)
        .unwrap_or_else(|| round(atan_dd((x.abs(), 0.0))));
    a.copysign(x)
}

pub(crate) fn atan2(y: f64, x: f64) -> f64 {
    if y.is_nan() || x.is_nan() {
        return f64::NAN;
    }
    let pi = PI_DD.0;
    if y == 0.0 {
        // The sign of `x` (also of a zero `x`) picks 0 or pi; the sign of `y` stays.
        return if x > 0.0 || (x == 0.0 && x.is_sign_positive()) {
            y
        } else {
            pi.copysign(y)
        };
    }
    if x == 0.0 {
        return PIO2_DD.0.copysign(y);
    }
    if y.is_infinite() {
        let a = if x.is_infinite() {
            if x > 0.0 {
                PIO4_DD.0
            } else {
                round(dd_mul(PIO4_DD, (3.0, 0.0)))
            }
        } else {
            PIO2_DD.0
        };
        return a.copysign(y);
    }
    if x.is_infinite() {
        return if x > 0.0 {
            0.0f64.copysign(y)
        } else {
            pi.copysign(y)
        };
    }
    let ratio = dd_div((y.abs(), 0.0), (x.abs(), 0.0));
    if ratio.0.is_infinite() || ratio.0 == 0.0 || !ratio.0.is_normal() {
        let a = if ratio.0.is_infinite() {
            PIO2_DD
        } else {
            atan_dd(ratio)
        };
        let a = if x < 0.0 { dd_add(PI_DD, neg(a)) } else { a };
        return round(a).copysign(y);
    }
    let turn = |a: DD| if x < 0.0 { dd_add(PI_DD, neg(a)) } else { a };
    let v = settled(turn(atan_quick(ratio)), 2.0 * QUICK_ERR)
        .unwrap_or_else(|| round(turn(atan_dd(ratio))));
    v.copysign(y)
}

/// `|x| / sqrt(1 - x^2)` for `|x| < 1`, in double-double.
fn sine_over_cosine(x: f64) -> DD {
    let ax = x.abs();
    let one_minus = two_sum(1.0, -ax);
    let one_plus = two_sum(1.0, ax);
    let root = dd_sqrt(dd_mul(one_minus, one_plus));
    dd_div((ax, 0.0), root)
}

/// `sqrt(1 - x^2) / |x|` for `0 < |x| < 1`, in double-double.
fn cosine_over_sine(x: f64) -> DD {
    let ax = x.abs();
    let one_minus = two_sum(1.0, -ax);
    let one_plus = two_sum(1.0, ax);
    let root = dd_sqrt(dd_mul(one_minus, one_plus));
    dd_div(root, (ax, 0.0))
}

pub(crate) fn asin(x: f64) -> Option<f64> {
    if x.is_nan() {
        return Some(x);
    }
    if x.abs() > 1.0 {
        return None;
    }
    if x == 0.0 {
        return Some(x);
    }
    if x.abs() == 1.0 {
        return Some(PIO2_DD.0.copysign(x));
    }
    let ratio = sine_over_cosine(x);
    let a = settled(atan_quick(ratio), 2.0 * QUICK_ERR).unwrap_or_else(|| round(atan_dd(ratio)));
    Some(a.copysign(x))
}

pub(crate) fn acos(x: f64) -> Option<f64> {
    if x.is_nan() {
        return Some(x);
    }
    if x.abs() > 1.0 {
        return None;
    }
    if x == 1.0 {
        return Some(0.0);
    }
    if x == -1.0 {
        return Some(PI_DD.0);
    }
    if x == 0.0 {
        return Some(PIO2_DD.0);
    }
    // acos(x) = atan(sqrt(1 - x^2) / x), turned by pi for a negative x.
    let ratio = cosine_over_sine(x);
    let turn = |a: DD| if x < 0.0 { dd_add(PI_DD, neg(a)) } else { a };
    Some(
        settled(turn(atan_quick(ratio)), 2.0 * QUICK_ERR)
            .unwrap_or_else(|| round(turn(atan_dd(ratio)))),
    )
}

/// `e ** x`; `None` when the result is too large for a Float.
pub(crate) fn exp(x: f64) -> Option<f64> {
    if x.is_nan() {
        return Some(x);
    }
    if x == f64::INFINITY {
        return Some(x);
    }
    if x < -746.0 {
        return Some(0.0);
    }
    if x > 710.0 {
        return None;
    }
    if let Some(v) = exp_quick((x, 0.0), 0.0) {
        return Some(v);
    }
    let v = dd_exp((x, 0.0));
    if v.is_infinite() {
        None
    } else {
        Some(v)
    }
}

/// `ln(x)` as double-double for a finite `x > 0`.
fn ln_dd(x: f64) -> DD {
    dd_ln(x)
}

/// The logarithm of `x` in a base given as its natural logarithm (`None` for `ln`);
/// `None` when `x` is not positive.
fn log_in(x: f64, base: Option<DD>) -> Option<f64> {
    if x.is_nan() {
        return Some(x);
    }
    if x <= 0.0 {
        return None;
    }
    if x == f64::INFINITY {
        return Some(x);
    }
    let quick = ln_quick(x);
    let found = match base {
        None => settled(quick, QUICK_ERR),
        Some(b) => settled(dd_div(quick, b), 2.0 * QUICK_ERR),
    };
    if let Some(v) = found {
        return Some(v);
    }
    let l = ln_dd(x);
    Some(match base {
        None => round(l),
        Some(b) => round(dd_div(l, b)),
    })
}

pub(crate) fn log(x: f64) -> Option<f64> {
    log_in(x, None)
}

pub(crate) fn log2(x: f64) -> Option<f64> {
    log_in(x, Some(LN2))
}

pub(crate) fn log10(x: f64) -> Option<f64> {
    log_in(x, Some(LN10))
}

/// `log(x, base)`: `None` when `x` or `base` is not positive or `base` is 1.
pub(crate) fn log_base(x: f64, base: f64) -> Option<f64> {
    if base.is_nan() {
        return Some(base);
    }
    if base <= 0.0 || base == 1.0 {
        return None;
    }
    if base == f64::INFINITY {
        return log_in(x, None).map(|_| 0.0);
    }
    log_in(x, Some(ln_dd(base)))
}

pub(crate) fn hypot(x: f64, y: f64) -> f64 {
    if x.is_infinite() || y.is_infinite() {
        return f64::INFINITY;
    }
    if x.is_nan() || y.is_nan() {
        return f64::NAN;
    }
    let (a, b) = (x.abs(), y.abs());
    let big = a.max(b);
    if big == 0.0 {
        return 0.0;
    }
    // Scale by an exact power of two so the squares neither overflow nor lose bits.
    let (up, down) = if big > 1e300 {
        (2f64.powi(-600), 2f64.powi(600))
    } else if big < 1e-300 {
        (2f64.powi(600), 2f64.powi(-600))
    } else {
        (1.0, 1.0)
    };
    let (a, b) = (a * up, b * up);
    let s = dd_add(two_prod(a, a), two_prod(b, b));
    round(dd_sqrt(s)) * down
}
