//! 4-bit and 8-bit group-wise weight quantization.
//!
//! Post-training ternary (1.58-bit) quantization does not survive real checkpoints (see the
//! README's TinyLlama measurements); 8-bit and 4-bit integers with one scale per small group of
//! weights do. A quantized `[rows, cols]` weight (the runner's `[in, out]` layout) is stored in
//! `.ahsq` as two ordinary preserved tensors, so the file format does not change:
//!
//! * `name`: the integers, row-major. 8-bit: `I8 [rows, cols]`. 4-bit: `U8 [rows, cols / 2]`,
//!   two weights per byte, each stored as `q + 8` for `q` in `-8..=7`: within a group of `L`
//!   columns, byte `k` holds column `k` in its low nibble and column `L / 2 + k` in its high
//!   nibble (as GGML's Q4_0), so both halves decode as contiguous runs. 4-bit therefore needs
//!   an even `cols` and an even group size.
//! * `name.ahsare_q{bits}g{group}_scale`: `F16` (or `F32` when a scale does not fit `F16`)
//!   `[rows, cols.div_ceil(group)]`, one scale per run of `group` consecutive columns of a row.
//!
//! A weight is `q * scale`. 8-bit scales are `absmax / 127`. 4-bit scales are chosen per group
//! by trying 19 candidate scales around `max / -8` and keeping the one whose rounded integers,
//! with the least-squares scale for them, reconstruct the group best (as llama.cpp does).

use crate::ahsq::{AhsqPreservedTensor, SharedBytes};
use crate::{SafeTensorError, TensorDType};

/// Weight precision for `.ahsq` quantization.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WeightBits {
    /// 1.58-bit ternary `{-1, 0, +1}` (the original `.ahsq` layers).
    #[default]
    Ternary,
    /// 8-bit integers with one scale per group.
    Int8,
    /// 4-bit integers with one scale per group.
    Int4,
}

impl WeightBits {
    /// Parses `1.58`, `8` or `4`.
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "1.58" | "t158" | "ternary" => Some(Self::Ternary),
            "8" | "int8" | "q8" => Some(Self::Int8),
            "4" | "int4" | "q4" => Some(Self::Int4),
            _ => None,
        }
    }

    /// `1.58`, `8` or `4`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Ternary => "1.58",
            Self::Int8 => "8",
            Self::Int4 => "4",
        }
    }

    /// Integer width, or `None` for ternary.
    pub fn int_bits(self) -> Option<u32> {
        match self {
            Self::Ternary => None,
            Self::Int8 => Some(8),
            Self::Int4 => Some(4),
        }
    }
}

/// Group size used for 4/8-bit weights when none is given.
pub const DEFAULT_INT_GROUP_SIZE: usize = 32;

const MARK: &str = ".ahsare_q";

/// Name of the scale tensor of a `bits`-bit weight `name` quantized in groups of `group`.
pub fn group_scale_name(name: &str, bits: u32, group: usize) -> String {
    format!("{name}{MARK}{bits}g{group}_scale")
}

/// `(bits, group)` when `scale_name` is the scale tensor of the weight `name`.
pub fn parse_group_scale_name(scale_name: &str, name: &str) -> Option<(u32, usize)> {
    let rest = scale_name
        .strip_prefix(name)?
        .strip_prefix(MARK)?
        .strip_suffix("_scale")?;
    let (b, g) = rest.split_once('g')?;
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit());
    if !digits(b) || !digits(g) {
        return None;
    }
    let bits: u32 = b.parse().ok()?;
    let group: usize = g.parse().ok()?;
    ((bits == 4 || bits == 8) && group > 0).then_some((bits, group))
}

/// `true` when `name` is the scale tensor of some group-quantized weight.
pub fn is_group_scale_name(name: &str) -> bool {
    name.rfind(MARK)
        .is_some_and(|at| parse_group_scale_name(name, &name[..at]).is_some())
}

/// Least-squares 4-bit quantization of one group: `(scale, q)` with `q` in `-8..=7`.
fn quantize_group_q4(xs: &[f32], q: &mut [i8]) -> f32 {
    let max = xs
        .iter()
        .copied()
        .fold(0.0_f32, |m, x| if x.abs() > m.abs() { x } else { m });
    if max == 0.0 {
        q.fill(0);
        return 0.0;
    }
    let round_q = |x: f32, iscale: f32| (iscale * x).round().clamp(-8.0, 7.0);
    let (mut best_iscale, mut best_gain) = (-8.0 / max, f32::NEG_INFINITY);
    for k in -9..=9 {
        let iscale = (-8.0 + 0.1 * k as f32) / max;
        let (mut sxq, mut sqq) = (0.0_f32, 0.0_f32);
        for &x in xs {
            let v = round_q(x, iscale);
            sxq += x * v;
            sqq += v * v;
        }
        // With the best scale d = sxq / sqq the squared error is sum(x^2) - sxq^2 / sqq.
        if sqq > 0.0 && sxq * sxq / sqq > best_gain {
            best_gain = sxq * sxq / sqq;
            best_iscale = iscale;
        }
    }
    let (mut sxq, mut sqq) = (0.0_f32, 0.0_f32);
    for (o, &x) in q.iter_mut().zip(xs) {
        let v = round_q(x, best_iscale);
        *o = v as i8;
        sxq += x * v;
        sqq += v * v;
    }
    if sqq > 0.0 {
        sxq / sqq
    } else {
        0.0
    }
}

/// Symmetric absmax 8-bit quantization of one group.
fn quantize_group_q8(xs: &[f32], q: &mut [i8]) -> f32 {
    let amax = xs.iter().fold(0.0_f32, |m, x| m.max(x.abs()));
    if amax == 0.0 {
        q.fill(0);
        return 0.0;
    }
    let d = amax / 127.0;
    for (o, &x) in q.iter_mut().zip(xs) {
        *o = (x / d).round().clamp(-127.0, 127.0) as i8;
    }
    d
}

fn fits_f16(s: f32) -> bool {
    // Normal F16 range: smaller scales would lose precision, larger ones overflow.
    s == 0.0 || (6.2e-5..=65000.0).contains(&s.abs())
}

/// Quantizes the `[rows, cols]` row-major weights `w` to `bits` (4 or 8) in groups of `group`
/// columns, returning the integer tensor and its scale tensor named as described in the module
/// documentation.
pub fn quantize_group_int(
    name: &str,
    w: &[f32],
    rows: usize,
    cols: usize,
    bits: u32,
    group: usize,
) -> Result<[AhsqPreservedTensor; 2], SafeTensorError> {
    let invalid = |detail: String| SafeTensorError::InvalidTensorSpec {
        name: name.to_string(),
        detail,
    };
    if bits != 4 && bits != 8 {
        return Err(invalid(format!("unsupported weight width {bits} bits")));
    }
    if group == 0 {
        return Err(SafeTensorError::InvalidQuantizeOption(
            "group_size must be >= 1".into(),
        ));
    }
    if bits == 4 && (!cols.is_multiple_of(2) || !group.is_multiple_of(2)) {
        return Err(invalid(format!(
            "4-bit weights need an even column count and group size (got {cols} columns, group {group})"
        )));
    }
    if w.len() != rows * cols {
        return Err(invalid(format!(
            "expected {} values for [{rows}, {cols}], got {}",
            rows * cols,
            w.len()
        )));
    }
    if let Some(index) = w.iter().position(|x| !x.is_finite()) {
        return Err(SafeTensorError::NonFiniteWeight {
            name: name.to_string(),
            index,
        });
    }
    let ngroups = cols.div_ceil(group);
    let mut scales = Vec::with_capacity(rows * ngroups);
    let mut q = vec![0_i8; rows * cols];
    for r in 0..rows {
        for g in 0..ngroups {
            let (c0, c1) = (g * group, ((g + 1) * group).min(cols));
            let span = r * cols + c0..r * cols + c1;
            let d = if bits == 4 {
                quantize_group_q4(&w[span.clone()], &mut q[span])
            } else {
                quantize_group_q8(&w[span.clone()], &mut q[span])
            };
            scales.push(d);
        }
    }
    let (packed, dtype, shape) = if bits == 8 {
        (
            q.iter().map(|&v| v as u8).collect::<Vec<u8>>(),
            TensorDType::I8,
            vec![rows, cols],
        )
    } else {
        let mut packed = Vec::with_capacity(rows * cols / 2);
        for row in q.chunks_exact(cols.max(1)) {
            for grp in row.chunks(group) {
                let (lo, hi) = grp.split_at(grp.len() / 2);
                packed.extend(
                    lo.iter()
                        .zip(hi)
                        .map(|(&a, &b)| ((a + 8) as u8) | (((b + 8) as u8) << 4)),
                );
            }
        }
        (packed, TensorDType::U8, vec![rows, cols / 2])
    };
    let (scale_dtype, scale_bytes) = if scales.iter().all(|&s| fits_f16(s)) {
        (
            TensorDType::F16,
            scales
                .iter()
                .flat_map(|&s| crate::f32_to_f16_bits(s).to_le_bytes())
                .collect::<Vec<u8>>(),
        )
    } else {
        (
            TensorDType::F32,
            scales.iter().flat_map(|s| s.to_le_bytes()).collect(),
        )
    };
    Ok([
        AhsqPreservedTensor {
            name: name.to_string(),
            dtype,
            shape,
            raw_bytes: packed.into(),
        },
        AhsqPreservedTensor {
            name: group_scale_name(name, bits, group),
            dtype: scale_dtype,
            shape: vec![rows, ngroups],
            raw_bytes: scale_bytes.into(),
        },
    ])
}

/// `F16` bits to `f32` for finite values (zero, subnormal, normal), without branches:
/// the exponent is rebased by multiplying with 2^112. Scales are checked with the exact
/// converter when the matrix is built.
#[inline(always)]
fn f16_finite_to_f32(h: u16) -> f32 {
    let magnitude = f32::from_bits(u32::from(h & 0x7FFF) << 13) * f32::from_bits(0x7780_0000);
    f32::from_bits(magnitude.to_bits() | (u32::from(h & 0x8000) << 16))
}

/// A `[rows, cols]` 4/8-bit group-quantized weight, read in place from the model file.
#[derive(Debug, Clone)]
pub struct GroupIntMat {
    rows: usize,
    cols: usize,
    bits: u32,
    group: usize,
    ngroups: usize,
    q: SharedBytes,
    scale_dtype: TensorDType,
    scales: SharedBytes,
}

impl GroupIntMat {
    /// Checks the integer tensor `q` and its scale tensor against `[rows, cols]`.
    pub fn new(
        q: &AhsqPreservedTensor,
        scale: &AhsqPreservedTensor,
        rows: usize,
        cols: usize,
    ) -> Result<Self, SafeTensorError> {
        let bad = |detail: String| {
            SafeTensorError::InvalidModelConfig(format!("weight '{}': {detail}", q.name))
        };
        let (bits, group) = parse_group_scale_name(&scale.name, &q.name)
            .ok_or_else(|| bad(format!("'{}' is not its scale tensor", scale.name)))?;
        let (want_dtype, want_shape) = if bits == 8 {
            (TensorDType::I8, vec![rows, cols])
        } else {
            if !cols.is_multiple_of(2) || !group.is_multiple_of(2) {
                return Err(bad(format!(
                    "4-bit weights need an even column count and group size (got {cols}, group {group})"
                )));
            }
            (TensorDType::U8, vec![rows, cols / 2])
        };
        if q.dtype != want_dtype || q.shape != want_shape {
            return Err(bad(format!(
                "{bits}-bit weight must be {want_dtype:?} {want_shape:?}, got {:?} {:?}",
                q.dtype, q.shape
            )));
        }
        let ngroups = cols.div_ceil(group);
        if !matches!(scale.dtype, TensorDType::F16 | TensorDType::F32)
            || scale.shape != [rows, ngroups]
            || scale.raw_bytes.len() != rows * ngroups * scale.dtype.byte_size()
        {
            return Err(bad(format!(
                "scale tensor must be F16/F32 [{rows}, {ngroups}], got {:?} {:?}",
                scale.dtype, scale.shape
            )));
        }
        let mat = Self {
            rows,
            cols,
            bits,
            group,
            ngroups,
            q: q.raw_bytes.clone(),
            scale_dtype: scale.dtype,
            scales: scale.raw_bytes.clone(),
        };
        let exact = |i: usize| match mat.scale_dtype {
            TensorDType::F16 => crate::f16_bits_to_f32(u16::from_le_bytes([
                mat.scales[2 * i],
                mat.scales[2 * i + 1],
            ])),
            _ => mat.scale(i),
        };
        if let Some(i) = (0..rows * ngroups).find(|&i| !exact(i).is_finite()) {
            return Err(bad(format!("scale {i} is not finite")));
        }
        Ok(mat)
    }

    /// Integer width (4 or 8).
    pub fn bits(&self) -> u32 {
        self.bits
    }

    /// Columns per scale.
    pub fn group_size(&self) -> usize {
        self.group
    }

    #[inline]
    fn scale(&self, i: usize) -> f32 {
        match self.scale_dtype {
            TensorDType::F16 => f16_finite_to_f32(u16::from_le_bytes([
                self.scales[2 * i],
                self.scales[2 * i + 1],
            ])),
            _ => f32::from_le_bytes([
                self.scales[4 * i],
                self.scales[4 * i + 1],
                self.scales[4 * i + 2],
                self.scales[4 * i + 3],
            ]),
        }
    }

    /// `out[cols] = x[rows] * W`.
    ///
    /// Rows are taken four at a time, so each output element is loaded and stored once per
    /// four rows; within a group the four rows' scales are folded into four coefficients.
    pub fn matvec(&self, x: &[f32], out: &mut [f32]) -> Result<(), SafeTensorError> {
        if x.len() != self.rows || out.len() != self.cols {
            return Err(SafeTensorError::InvalidModelConfig(format!(
                "linear [{}, {}] got input {} and output {}",
                self.rows,
                self.cols,
                x.len(),
                out.len()
            )));
        }
        #[cfg(target_arch = "x86_64")]
        if avx2::available() {
            // SAFETY: the CPU supports AVX2, FMA and F16C, checked just above.
            unsafe { self.matvec_avx2(x, out) };
            return Ok(());
        }
        self.matvec_body(x, out, false);
        Ok(())
    }

    /// [`Self::matvec_body`] compiled with AVX2, FMA and F16C, so the vector kernels inline.
    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2,fma,f16c")]
    unsafe fn matvec_avx2(&self, x: &[f32], out: &mut [f32]) {
        self.matvec_body(x, out, true);
    }

    /// Without `simd`, only the portable kernels run (always the case off x86-64).
    #[inline(always)]
    #[cfg_attr(not(target_arch = "x86_64"), allow(unused_variables))]
    fn matvec_body(&self, x: &[f32], out: &mut [f32], simd: bool) {
        out.fill(0.0);
        #[cfg(target_arch = "x86_64")]
        if simd && self.whole_groups() {
            // SAFETY: `simd` is only set with AVX2, FMA and F16C present; `whole_groups` guarantees
            // every group is `group` columns, a multiple of the kernels' 8-wide step.
            unsafe { self.matvec_rows_avx2(x, out) };
            return;
        }
        let mut r = 0;
        while r + 4 <= self.rows {
            self.accumulate::<4>(r, [x[r], x[r + 1], x[r + 2], x[r + 3]], out);
            r += 4;
        }
        while r < self.rows {
            self.accumulate::<1>(r, [x[r]], out);
            r += 1;
        }
    }

    /// `true` when every group spans exactly `group` columns and the AVX2 kernels' 8-wide
    /// steps tile it (8-bit: `group % 8 == 0`; 4-bit: each half `group / 2`, so `group % 16`).
    #[cfg(target_arch = "x86_64")]
    fn whole_groups(&self) -> bool {
        let step = if self.bits == 8 { 8 } else { 16 };
        self.cols.is_multiple_of(self.group) && self.group.is_multiple_of(step)
    }

    /// Whole-row AVX2 pass: per block of four rows, each row's coefficients
    /// `x[r] * scale[r][g]` are decoded at once (F16C for `F16` scales), then the rows'
    /// integers are streamed group by group.
    ///
    /// # Safety
    /// AVX2, FMA and F16C must be available and [`Self::whole_groups`] must hold.
    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2,fma,f16c")]
    unsafe fn matvec_rows_avx2(&self, x: &[f32], out: &mut [f32]) {
        let row_bytes = if self.bits == 8 {
            self.cols
        } else {
            self.cols / 2
        };
        let ng = self.ngroups;
        let q = self.q.as_ptr();
        let mut coef = vec![0.0_f32; 4 * ng];
        let mut r = 0;
        while r < self.rows {
            let n = if r + 4 <= self.rows { 4 } else { 1 };
            let xs = &x[r..r + n];
            if xs.iter().all(|&v| v == 0.0) {
                r += n;
                continue;
            }
            for (k, &xk) in xs.iter().enumerate() {
                let src = &self.scales[(r + k) * ng * self.scale_dtype.byte_size()..];
                avx2::row_coefs(self.scale_dtype, src, xk, &mut coef[k * ng..(k + 1) * ng]);
            }
            let c = coef.as_ptr();
            if n == 4 {
                let rows = [0, 1, 2, 3].map(|k| q.add((r + k) * row_bytes));
                let cs = [0, 1, 2, 3].map(|k| c.add(k * ng));
                if self.bits == 8 {
                    avx2::rows_i8(cs, rows, ng, self.group, out);
                } else {
                    avx2::rows_q4(cs, rows, ng, self.group, out);
                }
            } else if self.bits == 8 {
                avx2::rows_i8([c], [q.add(r * row_bytes)], ng, self.group, out);
            } else {
                avx2::rows_q4([c], [q.add(r * row_bytes)], ng, self.group, out);
            }
            r += n;
        }
    }

    /// Adds rows `r0..r0 + N` (`N` is 1 or 4), weighted by `xs`, into `out`.
    #[inline(always)]
    fn accumulate<const N: usize>(&self, r0: usize, xs: [f32; N], out: &mut [f32]) {
        if xs.iter().all(|&v| v == 0.0) {
            return;
        }
        let row_bytes = if self.bits == 8 {
            self.cols
        } else {
            self.cols / 2
        };
        let rows: [&[u8]; N] =
            std::array::from_fn(|k| &self.q[(r0 + k) * row_bytes..(r0 + k + 1) * row_bytes]);
        for g in 0..self.ngroups {
            let a: [f32; N] =
                std::array::from_fn(|k| xs[k] * self.scale((r0 + k) * self.ngroups + g));
            let (c0, c1) = (g * self.group, ((g + 1) * self.group).min(self.cols));
            let dst = &mut out[c0..c1];
            if self.bits == 8 {
                let q: [&[u8]; N] = std::array::from_fn(|k| &rows[k][c0..c1]);
                axpy_i8(&a, &q, dst);
            } else {
                let half = (c1 - c0) / 2;
                let q: [&[u8]; N] = std::array::from_fn(|k| &rows[k][c0 / 2..c0 / 2 + half]);
                let (lo, hi) = dst.split_at_mut(half);
                axpy_q4(&a, &q, lo, hi);
            }
        }
    }

    /// The weights as `f32`, row-major (for tests and diagnostics).
    pub fn dequantize(&self) -> Vec<f32> {
        let mut w = vec![0.0; self.rows * self.cols];
        let mut onehot = vec![0.0; self.rows];
        for r in 0..self.rows {
            onehot[r] = 1.0;
            self.matvec(&onehot, &mut w[r * self.cols..(r + 1) * self.cols])
                .expect("shapes checked in new");
            onehot[r] = 0.0;
        }
        w
    }

    /// `true` when the integers and scales are read in place from `image`.
    pub fn is_view_of(&self, image: &crate::ahsq::FileImage) -> bool {
        self.q.is_view_of(image) && self.scales.is_view_of(image)
    }

    /// Bytes of integers and scales.
    pub fn bytes(&self) -> usize {
        self.q.len() + self.scales.len()
    }
}

/// `dst[i] += sum_k a[k] * (q[k][i] as i8)` for one or four rows (zipped iterators, so the
/// loop has no bounds checks and vectorizes).
#[inline(always)]
fn axpy_i8<const N: usize>(a: &[f32; N], q: &[&[u8]; N], dst: &mut [f32]) {
    let w = |b: u8| f32::from(b as i8);
    if N == 4 {
        let (a0, a1, a2, a3) = (a[0], a[1], a[2], a[3]);
        for ((((o, &b0), &b1), &b2), &b3) in dst.iter_mut().zip(q[0]).zip(q[1]).zip(q[2]).zip(q[3])
        {
            *o += a0 * w(b0) + a1 * w(b1) + a2 * w(b2) + a3 * w(b3);
        }
    } else {
        for k in 0..N {
            for (o, &b) in dst.iter_mut().zip(q[k]) {
                *o += a[k] * w(b);
            }
        }
    }
}

/// 4-bit counterpart of [`axpy_i8`]: byte `i` of row `k` adds `a[k] * (low - 8)` to `lo[i]` and
/// `a[k] * (high - 8)` to `hi[i]`.
#[inline(always)]
fn axpy_q4<const N: usize>(a: &[f32; N], q: &[&[u8]; N], lo: &mut [f32], hi: &mut [f32]) {
    // sum_k a_k (n_k - 8) = sum_k a_k n_k - 8 sum_k a_k
    let offset = -8.0 * a.iter().sum::<f32>();
    let l = |b: u8| f32::from(b & 0x0F);
    let h = |b: u8| f32::from(b >> 4);
    if N == 4 {
        let (a0, a1, a2, a3) = (a[0], a[1], a[2], a[3]);
        for (((((ol, oh), &b0), &b1), &b2), &b3) in lo
            .iter_mut()
            .zip(hi.iter_mut())
            .zip(q[0])
            .zip(q[1])
            .zip(q[2])
            .zip(q[3])
        {
            *ol += offset + a0 * l(b0) + a1 * l(b1) + a2 * l(b2) + a3 * l(b3);
            *oh += offset + a0 * h(b0) + a1 * h(b1) + a2 * h(b2) + a3 * h(b3);
        }
    } else {
        for k in 0..N {
            for ((ol, oh), &b) in lo.iter_mut().zip(hi.iter_mut()).zip(q[k]) {
                *ol += a[k] * (l(b) - 8.0);
                *oh += a[k] * (h(b) - 8.0);
            }
        }
    }
}

/// AVX2 + FMA + F16C kernels: 8 weights per step, integers widened with
/// `vpmovsxbd`/`vpmovzxbd`, the rows' products summed as a tree.
#[cfg(target_arch = "x86_64")]
mod avx2 {
    use crate::TensorDType;
    use std::arch::x86_64::*;

    /// `true` when the CPU has AVX2, FMA and F16C.
    pub(super) fn available() -> bool {
        std::arch::is_x86_feature_detected!("avx2")
            && std::arch::is_x86_feature_detected!("fma")
            && std::arch::is_x86_feature_detected!("f16c")
    }

    /// `out[g] = x * scale[g]` for one row of `out.len()` scales stored as `dtype` at `src`.
    ///
    /// # Safety
    /// AVX2 and F16C must be available; `src` holds at least `out.len()` scales.
    #[target_feature(enable = "avx2,f16c")]
    pub(super) unsafe fn row_coefs(dtype: TensorDType, src: &[u8], x: f32, out: &mut [f32]) {
        let n = out.len();
        let xv = _mm256_set1_ps(x);
        let mut g = 0;
        if dtype == TensorDType::F16 {
            debug_assert!(src.len() >= 2 * n);
            while g + 8 <= n {
                let h = _mm_loadu_si128(src.as_ptr().add(2 * g) as *const __m128i);
                _mm256_storeu_ps(
                    out.as_mut_ptr().add(g),
                    _mm256_mul_ps(_mm256_cvtph_ps(h), xv),
                );
                g += 8;
            }
            for (i, o) in out.iter_mut().enumerate().skip(g) {
                *o = x * super::f16_finite_to_f32(u16::from_le_bytes([src[2 * i], src[2 * i + 1]]));
            }
        } else {
            debug_assert!(src.len() >= 4 * n);
            for (i, o) in out.iter_mut().enumerate() {
                let b = [src[4 * i], src[4 * i + 1], src[4 * i + 2], src[4 * i + 3]];
                *o = x * f32::from_le_bytes(b);
            }
        }
    }

    /// Sum of 1 or 4 vectors, pairwise.
    #[inline(always)]
    unsafe fn tree_sum<const N: usize>(p: &[__m256; N]) -> __m256 {
        if N == 4 {
            _mm256_add_ps(_mm256_add_ps(p[0], p[1]), _mm256_add_ps(p[2], p[3]))
        } else {
            let mut s = p[0];
            for v in &p[1..] {
                s = _mm256_add_ps(s, *v);
            }
            s
        }
    }

    /// Adds `N` rows of 8-bit weights into `out`: group `g` of row `k` (bytes
    /// `rows[k] + g * group ..`) is scaled by `coef[k][g]`.
    ///
    /// # Safety
    /// AVX2 and FMA must be available; `out.len() == ngroups * group`, `group % 8 == 0`,
    /// each `rows[k]` points to `out.len()` readable bytes and each `coef[k]` to `ngroups`
    /// floats.
    #[target_feature(enable = "avx2,fma")]
    pub(super) unsafe fn rows_i8<const N: usize>(
        coef: [*const f32; N],
        rows: [*const u8; N],
        ngroups: usize,
        group: usize,
        out: &mut [f32],
    ) {
        debug_assert!(out.len() == ngroups * group && group.is_multiple_of(8));
        let o = out.as_mut_ptr();
        for g in 0..ngroups {
            let mut av = [_mm256_setzero_ps(); N];
            for k in 0..N {
                av[k] = _mm256_set1_ps(*coef[k].add(g));
            }
            let base = g * group;
            let mut i = 0;
            while i < group {
                let mut p = [_mm256_setzero_ps(); N];
                for k in 0..N {
                    let b = _mm_loadl_epi64(rows[k].add(base + i) as *const __m128i);
                    p[k] = _mm256_mul_ps(av[k], _mm256_cvtepi32_ps(_mm256_cvtepi8_epi32(b)));
                }
                let acc = _mm256_add_ps(_mm256_loadu_ps(o.add(base + i)), tree_sum(&p));
                _mm256_storeu_ps(o.add(base + i), acc);
                i += 8;
            }
        }
    }

    /// 4-bit counterpart of [`rows_i8`]: group `g` of row `k` is `group / 2` bytes at
    /// `rows[k] + g * group / 2`, byte `i` holding columns `i` (low nibble) and
    /// `group / 2 + i` (high nibble) of the group, each as `q + 8`.
    ///
    /// # Safety
    /// AVX2 and FMA must be available; `out.len() == ngroups * group`, `group % 16 == 0`,
    /// each `rows[k]` points to `out.len() / 2` readable bytes and each `coef[k]` to
    /// `ngroups` floats.
    #[target_feature(enable = "avx2,fma")]
    pub(super) unsafe fn rows_q4<const N: usize>(
        coef: [*const f32; N],
        rows: [*const u8; N],
        ngroups: usize,
        group: usize,
        out: &mut [f32],
    ) {
        debug_assert!(out.len() == ngroups * group && group.is_multiple_of(16));
        let half = group / 2;
        let mask = _mm_set1_epi8(0x0F);
        let o = out.as_mut_ptr();
        for g in 0..ngroups {
            let mut av = [_mm256_setzero_ps(); N];
            let mut sum = 0.0_f32;
            for k in 0..N {
                let c = *coef[k].add(g);
                av[k] = _mm256_set1_ps(c);
                sum += c;
            }
            // sum_k a_k (n_k - 8) = sum_k a_k n_k - 8 sum_k a_k
            let offset = _mm256_set1_ps(-8.0 * sum);
            let (lo, hi, qb) = (o.add(g * group), o.add(g * group + half), g * half);
            let mut i = 0;
            while i < half {
                let (mut pl, mut ph) = ([_mm256_setzero_ps(); N], [_mm256_setzero_ps(); N]);
                for k in 0..N {
                    let b = _mm_loadl_epi64(rows[k].add(qb + i) as *const __m128i);
                    let l = _mm_and_si128(b, mask);
                    let h = _mm_and_si128(_mm_srli_epi16(b, 4), mask);
                    pl[k] = _mm256_mul_ps(av[k], _mm256_cvtepi32_ps(_mm256_cvtepu8_epi32(l)));
                    ph[k] = _mm256_mul_ps(av[k], _mm256_cvtepi32_ps(_mm256_cvtepu8_epi32(h)));
                }
                let acc_l = _mm256_add_ps(_mm256_loadu_ps(lo.add(i)), offset);
                let acc_h = _mm256_add_ps(_mm256_loadu_ps(hi.add(i)), offset);
                _mm256_storeu_ps(lo.add(i), _mm256_add_ps(acc_l, tree_sum(&pl)));
                _mm256_storeu_ps(hi.add(i), _mm256_add_ps(acc_h, tree_sum(&ph)));
                i += 8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn weights(rows: usize, cols: usize, seed: u64) -> Vec<f32> {
        let mut s = seed;
        (0..rows * cols)
            .map(|i| {
                s = s
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                let u = ((s >> 33) as f32 / (1u64 << 31) as f32) - 0.5;
                // A few large outliers, as in real weights.
                if i % 97 == 0 {
                    u * 0.4
                } else {
                    u * 0.05
                }
            })
            .collect()
    }

    fn rel_err(a: &[f32], b: &[f32]) -> f32 {
        let num: f32 = a.iter().zip(b).map(|(x, y)| (x - y) * (x - y)).sum();
        let den: f32 = a.iter().map(|x| x * x).sum();
        (num / den).sqrt()
    }

    fn mat(pair: &[AhsqPreservedTensor; 2], rows: usize, cols: usize) -> GroupIntMat {
        GroupIntMat::new(&pair[0], &pair[1], rows, cols).unwrap()
    }

    #[test]
    fn round_trip_error_and_size_per_width() {
        let (rows, cols) = (48, 96);
        let w = weights(rows, cols, 7);
        for (bits, group, max_err, stored_bytes) in [
            (8, 32, 0.01, rows * cols + rows * 3 * 2),
            (4, 32, 0.15, rows * cols / 2 + rows * 3 * 2),
            (4, 64, 0.2, rows * cols / 2 + rows * 2 * 2),
        ] {
            let pair = quantize_group_int("w", &w, rows, cols, bits, group).unwrap();
            assert_eq!(pair[1].name, format!("w.ahsare_q{bits}g{group}_scale"));
            assert_eq!(pair[1].dtype, TensorDType::F16);
            let m = mat(&pair, rows, cols);
            assert_eq!(m.bytes(), stored_bytes);
            let err = rel_err(&w, &m.dequantize());
            assert!(err < max_err, "{bits}-bit g{group}: relative error {err}");
        }
    }

    #[test]
    fn least_squares_q4_beats_plain_absmax() {
        let w = weights(64, 64, 11);
        let pair = quantize_group_int("w", &w, 64, 64, 4, 32).unwrap();
        let ls = rel_err(&w, &mat(&pair, 64, 64).dequantize());
        // Plain round-to-nearest with scale max / -8.
        let mut naive = Vec::with_capacity(w.len());
        for g in w.chunks(32) {
            let max = g
                .iter()
                .copied()
                .fold(0.0_f32, |m, x| if x.abs() > m.abs() { x } else { m });
            let d = max / -8.0;
            naive.extend(g.iter().map(|&x| (x / d).round().clamp(-8.0, 7.0) * d));
        }
        let plain = rel_err(&w, &naive);
        assert!(ls < plain, "least squares {ls} vs absmax {plain}");
    }

    #[test]
    fn matvec_matches_dequantized_weights_including_partial_groups() {
        for (rows, cols, bits, group) in
            [(5, 70, 8, 32), (5, 70, 4, 32), (3, 10, 4, 4), (4, 9, 8, 5)]
        {
            let w = weights(rows, cols, 3);
            let pair = quantize_group_int("w", &w, rows, cols, bits, group).unwrap();
            let m = mat(&pair, rows, cols);
            let deq = m.dequantize();
            // Partial last groups decode to the right columns.
            assert!(
                rel_err(&w, &deq) < 0.2,
                "{bits}-bit [{rows},{cols}] g{group}"
            );
            let x: Vec<f32> = (0..rows).map(|i| (i as f32 * 0.37).sin()).collect();
            let mut out = vec![0.0; cols];
            m.matvec(&x, &mut out).unwrap();
            for c in 0..cols {
                let want: f32 = (0..rows).map(|r| x[r] * deq[r * cols + c]).sum();
                assert!(
                    (out[c] - want).abs() < 1e-5,
                    "{bits}-bit [{rows},{cols}] col {c}"
                );
            }
            assert!(m.matvec(&x[1..], &mut out).is_err());
        }
    }

    #[test]
    fn edge_cases_and_bad_inputs() {
        // All-zero groups stay zero; tiny scales fall back to F32.
        let mut w = vec![0.0_f32; 4 * 8];
        w[9] = 1e-7;
        let pair = quantize_group_int("w", &w, 4, 8, 8, 4).unwrap();
        assert_eq!(pair[1].dtype, TensorDType::F32);
        let deq = mat(&pair, 4, 8).dequantize();
        assert!(
            (deq[9] - 1e-7).abs() < 1e-9
                && deq.iter().enumerate().all(|(i, &v)| i == 9 || v == 0.0)
        );
        // The extremes of a group are reproduced exactly by 8-bit.
        let w: Vec<f32> = (0..8).map(|i| i as f32 - 4.0).collect();
        let pair = quantize_group_int("w", &w, 1, 8, 8, 8).unwrap();
        assert!((mat(&pair, 1, 8).dequantize()[0] + 4.0).abs() < 1e-3);

        assert!(quantize_group_int("w", &[0.0; 6], 2, 3, 4, 2).is_err()); // odd cols
        assert!(quantize_group_int("w", &[0.0; 8], 2, 4, 4, 3).is_err()); // odd group
        assert!(quantize_group_int("w", &[0.0; 8], 2, 4, 6, 2).is_err());
        assert!(quantize_group_int("w", &[0.0; 8], 2, 4, 8, 0).is_err());
        assert!(quantize_group_int("w", &[0.0; 7], 2, 4, 8, 2).is_err());
        assert!(quantize_group_int("w", &[f32::NAN; 8], 2, 4, 8, 2).is_err());

        let pair = quantize_group_int("w", &weights(4, 8, 1), 4, 8, 4, 4).unwrap();
        assert!(GroupIntMat::new(&pair[0], &pair[1], 4, 10).is_err());
        assert!(GroupIntMat::new(&pair[0], &pair[1], 3, 8).is_err());
        let mut renamed = pair[1].clone();
        renamed.name = "v.ahsare_q4g4_scale".into();
        assert!(GroupIntMat::new(&pair[0], &renamed, 4, 8).is_err());
        let mut nan = pair[1].clone();
        nan.raw_bytes = vec![0xFF; nan.raw_bytes.len()].into();
        assert!(GroupIntMat::new(&pair[0], &nan, 4, 8).is_err());
    }

    #[test]
    fn portable_and_simd_kernels_agree() {
        for (rows, cols, bits, group) in [
            (9, 96, 4, 32),
            (9, 96, 8, 32),
            (6, 128, 4, 64),
            (5, 70, 4, 32),
            (7, 40, 8, 20),
        ] {
            let w = weights(rows, cols, 5);
            let pair = quantize_group_int("w", &w, rows, cols, bits, group).unwrap();
            let m = mat(&pair, rows, cols);
            let x: Vec<f32> = (0..rows).map(|i| (i as f32 * 0.91).cos()).collect();
            let mut portable = vec![0.0; cols];
            m.matvec_body(&x, &mut portable, false);
            let mut best = vec![0.0; cols];
            m.matvec(&x, &mut best).unwrap();
            for (p, b) in portable.iter().zip(&best) {
                assert!(
                    (p - b).abs() < 1e-5,
                    "{bits}-bit [{rows},{cols}] g{group}: {p} vs {b}"
                );
            }
        }
    }

    #[test]
    fn branchless_f16_decode_matches_the_exact_one_for_finite_values() {
        for h in 0..=u16::MAX {
            let exact = crate::f16_bits_to_f32(h);
            if exact.is_finite() {
                assert_eq!(f16_finite_to_f32(h).to_bits(), exact.to_bits(), "{h:#06x}");
            }
        }
    }

    #[test]
    fn scale_names_parse_only_when_well_formed() {
        assert_eq!(
            parse_group_scale_name("a.b.ahsare_q4g32_scale", "a.b"),
            Some((4, 32))
        );
        assert_eq!(
            parse_group_scale_name("a.ahsare_q8g7_scale", "a"),
            Some((8, 7))
        );
        for bad in [
            "a.ahsare_q5g32_scale",
            "a.ahsare_q4g0_scale",
            "a.ahsare_q4g+3_scale",
            "a.ahsare_q4_scale",
            "b.ahsare_q4g32_scale",
        ] {
            assert_eq!(parse_group_scale_name(bad, "a"), None, "{bad}");
        }
        assert!(is_group_scale_name(
            "model.layers.0.mlp.up_proj.weight.ahsare_q4g32_scale"
        ));
        assert!(!is_group_scale_name("model.layers.0.mlp.up_proj.weight"));
        assert_eq!(WeightBits::parse("4"), Some(WeightBits::Int4));
        assert_eq!(WeightBits::parse("1.58").unwrap().int_bits(), None);
        assert_eq!(WeightBits::parse("3"), None);
    }
}
