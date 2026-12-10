//! Exact IEEE-754 `binary16` (`f16`) and `bfloat16` (`bf16`) <-> `f32` conversions.

/// Converts IEEE-754 `binary16` (`f16`) bit representation to `f32`.
///
/// Handles normal, subnormal, signed zero, infinity, and NaN bit patterns.
#[inline]
pub fn f16_bits_to_f32(bits: u16) -> f32 {
    let sign = (u32::from(bits) & 0x8000) << 16;
    let exp = u32::from((bits >> 10) & 0x1F);
    let mut frac = u32::from(bits & 0x03FF);

    if exp == 0 {
        if frac == 0 {
            return f32::from_bits(sign);
        }
        // Subnormal f16: value = (-1)^s * frac * 2^-24.
        let mut f32_exp: u32 = 127 - 14; // 113
        while (frac & 0x0400) == 0 {
            frac <<= 1;
            f32_exp -= 1;
        }
        frac &= 0x03FF;
        return f32::from_bits(sign | (f32_exp << 23) | (frac << 13));
    }

    if exp == 0x1F {
        if frac == 0 {
            return f32::from_bits(sign | 0x7F80_0000);
        }
        // Quiet NaN preserving payload bits.
        return f32::from_bits(sign | 0x7FC0_0000 | (frac << 13));
    }

    let f32_exp = exp + (127 - 15);
    f32::from_bits(sign | (f32_exp << 23) | (frac << 13))
}

/// Converts an `f32` value to IEEE-754 `binary16` (`f16`) bits using round-to-nearest-even.
#[inline]
pub fn f32_to_f16_bits(v: f32) -> u16 {
    let bits = v.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xFF) as i32;
    let frac = bits & 0x007F_FFFF;

    if exp == 0xFF {
        if frac == 0 {
            return sign | 0x7C00;
        }
        // Quiet NaN ensuring non-zero mantissa so it never turns into Inf.
        return sign | 0x7E00 | (((frac >> 13) as u16) & 0x03FF);
    }

    if exp == 0 {
        // f32 zero or subnormal (< 2^-126) always underflows to signed zero in f16.
        return sign;
    }

    let unbiased = exp - 127;
    if unbiased > 15 {
        return sign | 0x7C00;
    }

    if unbiased >= -14 {
        let mut h_exp = (unbiased + 15) as u32;
        let rem = frac & 0x1FFF;
        let mut mant = frac >> 13;
        if rem > 0x1000 || (rem == 0x1000 && (mant & 1) == 1) {
            mant += 1;
            if mant == 0x0400 {
                mant = 0;
                h_exp += 1;
                if h_exp >= 31 {
                    return sign | 0x7C00;
                }
            }
        }
        return sign | ((h_exp as u16) << 10) | (mant as u16);
    }

    if unbiased >= -25 {
        // Subnormal range (or rounds up to min normal 2^-14).
        let full_mant = frac | 0x0080_0000;
        let shift = (-1 - unbiased) as u32; // 14..=24
        let half = 1u32 << (shift - 1);
        let mask = (1u32 << shift) - 1;
        let rem = full_mant & mask;
        let mut sub_mant = full_mant >> shift;
        if rem > half || (rem == half && (sub_mant & 1) == 1) {
            sub_mant += 1;
        }
        return sign | (sub_mant as u16);
    }

    sign
}

/// Converts `bfloat16` (`bf16`) bit representation to `f32` (`u32::from(bits) << 16`).
#[inline]
pub fn bf16_bits_to_f32(bits: u16) -> f32 {
    f32::from_bits(u32::from(bits) << 16)
}

/// Converts an `f32` value to `bfloat16` (`bf16`) bits using round-to-nearest-even.
#[inline]
pub fn f32_to_bf16_bits(v: f32) -> u16 {
    let bits = v.to_bits();
    if v.is_nan() {
        return ((bits >> 16) as u16) | 0x0040;
    }
    let lsb = (bits >> 16) & 1;
    let rounding_bias = 0x7FFF + lsb;
    ((bits.wrapping_add(rounding_bias)) >> 16) as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exhaustive_f16_roundtrip_all_65536_patterns() {
        for bits in 0u16..=u16::MAX {
            let f = f16_bits_to_f32(bits);
            let back = f32_to_f16_bits(f);
            if f.is_nan() {
                assert!(f16_bits_to_f32(back).is_nan());
            } else {
                assert_eq!(
                    back, bits,
                    "f16 roundtrip mismatch for 0x{bits:04x} (f32={f})"
                );
            }
        }
    }

    #[test]
    fn exhaustive_bf16_roundtrip_all_65536_patterns() {
        for bits in 0u16..=u16::MAX {
            let f = bf16_bits_to_f32(bits);
            let back = f32_to_bf16_bits(f);
            if f.is_nan() {
                assert!(bf16_bits_to_f32(back).is_nan());
            } else {
                assert_eq!(
                    back, bits,
                    "bf16 roundtrip mismatch for 0x{bits:04x} (f32={f})"
                );
            }
        }
    }

    #[test]
    fn f16_known_edge_values() {
        assert_eq!(f16_bits_to_f32(0x0000).to_bits(), 0.0f32.to_bits());
        assert_eq!(f16_bits_to_f32(0x8000).to_bits(), (-0.0f32).to_bits());
        assert_eq!(f16_bits_to_f32(0x3C00), 1.0);
        assert_eq!(f16_bits_to_f32(0xBC00), -1.0);
        assert_eq!(f16_bits_to_f32(0x7BFF), 65504.0);
        assert_eq!(f16_bits_to_f32(0x0400), 2.0f32.powi(-14));
        assert_eq!(f16_bits_to_f32(0x0001), 2.0f32.powi(-24));
        assert_eq!(f16_bits_to_f32(0x7C00), f32::INFINITY);
        assert_eq!(f16_bits_to_f32(0xFC00), f32::NEG_INFINITY);

        assert_eq!(f32_to_f16_bits(65519.0), 0x7BFF);
        assert_eq!(f32_to_f16_bits(65520.0), 0x7C00); // tie-to-even overflows to Inf
        assert_eq!(f32_to_f16_bits(2.0f32.powi(-25)), 0x0000); // tie-to-even -> 0
        assert_eq!(f32_to_f16_bits(3.0 * 2.0f32.powi(-25)), 0x0002); // tie-to-even -> 2
        assert_eq!(f32_to_f16_bits(2.0f32.powi(-25) + 2.0f32.powi(-30)), 0x0001);
    }

    #[test]
    fn bf16_known_edge_values() {
        assert_eq!(bf16_bits_to_f32(0x3F80), 1.0);
        assert_eq!(bf16_bits_to_f32(0xBF80), -1.0);
        assert_eq!(bf16_bits_to_f32(0x7F80), f32::INFINITY);
        assert_eq!(bf16_bits_to_f32(0xFF80), f32::NEG_INFINITY);
        assert_eq!(f32_to_bf16_bits(1.0), 0x3F80);
        assert_eq!(f32_to_bf16_bits(-0.0).to_le(), 0x8000);
        assert!(bf16_bits_to_f32(f32_to_bf16_bits(f32::NAN)).is_nan());
    }
}
