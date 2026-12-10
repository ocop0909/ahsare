//! 1.58-bit Add-Only Ternary Matrix (`{-1, 0, +1}`), packed 4 weights per byte.

use crate::error::MatrixError;
use crate::{checked_numel, validate_matmul_dims};

const MASK_LUT: [[u32; 4]; 256] = build_mask_lut();
const SIGN_LUT: [[u32; 4]; 256] = build_sign_lut();
const CODE_MASK_LUT: [u32; 4] = [0, 0xFFFF_FFFF, 0xFFFF_FFFF, 0];
const CODE_SIGN_LUT: [u32; 4] = [0, 0, 0x8000_0000, 0];

const fn build_mask_lut() -> [[u32; 4]; 256] {
    let mut table = [[0u32; 4]; 256];
    let mut b = 0usize;
    while b < 256 {
        let mut k = 0usize;
        while k < 4 {
            let code = (b >> (k * 2)) & 0b11;
            table[b][k] = if code == 1 || code == 2 {
                0xFFFF_FFFF
            } else {
                0
            };
            k += 1;
        }
        b += 1;
    }
    table
}

const fn build_sign_lut() -> [[u32; 4]; 256] {
    let mut table = [[0u32; 4]; 256];
    let mut b = 0usize;
    while b < 256 {
        let mut k = 0usize;
        while k < 4 {
            let code = (b >> (k * 2)) & 0b11;
            table[b][k] = if code == 2 { 0x8000_0000 } else { 0 };
            k += 1;
        }
        b += 1;
    }
    table
}

/// 1.58-bit ternary matrix storing `{-1, 0, +1}` at 2 bits per weight (4 weights/byte).
///
/// Encoding per 2-bit slot: `00 = 0`, `01 = +1`, `10 = -1`.
/// Weights are packed row-major and byte-aligned per row (`row_bytes = cols.div_ceil(4)`),
/// enabling branchless, zero-multiplication SIMD-vectorized streaming across contiguous columns
/// with batch-block LUT amortization.
#[derive(Debug, Clone, PartialEq)]
pub struct BitMat158 {
    /// Number of rows (`M`).
    pub rows: usize,
    /// Number of columns (`N`).
    pub cols: usize,
    /// Dequantization scale factor (`absmean` gamma).
    pub scale: f32,
    /// Row-major packed 2-bit weights (`rows * cols.div_ceil(4)` bytes).
    pub packed: Vec<u8>,
}

impl BitMat158 {
    /// Quantizes row-major `f32` weights `[rows, cols]` via `absmean` into `{-1, 0, +1}`
    /// and packs 4 ternary weights per byte in row-major order.
    pub fn from_f32_absmean(weights: &[f32], rows: usize, cols: usize) -> Result<Self, MatrixError> {
        let total = checked_numel(rows, cols)?;
        if weights.len() != total {
            return Err(MatrixError::DimensionMismatch {
                expected: format!("{total} ({rows}x{cols})"),
                found: weights.len().to_string(),
            });
        }

        if total == 0 {
            return Ok(Self {
                rows,
                cols,
                scale: 0.0,
                packed: Vec::new(),
            });
        }

        let row_bytes = cols.div_ceil(4);
        let sum_abs: f64 = weights.iter().map(|&w| (w as f64).abs()).sum();
        let absmean = (sum_abs / total as f64) as f32;
        if absmean == 0.0 {
            return Ok(Self {
                rows,
                cols,
                scale: 0.0,
                packed: vec![0u8; rows * row_bytes],
            });
        }

        let inv_scale = 1.0 / absmean;
        let mut packed = vec![0u8; rows * row_bytes];
        for r in 0..rows {
            let row_offset = r * cols;
            let row_pack = &mut packed[r * row_bytes..(r + 1) * row_bytes];
            for c in 0..cols {
                let q = (weights[row_offset + c] * inv_scale)
                    .round()
                    .clamp(-1.0, 1.0) as i8;
                pack_weight(row_pack, c, q);
            }
        }

        Ok(Self {
            rows,
            cols,
            scale: absmean,
            packed,
        })
    }

    /// Packs row-major ternary `i8` weights (`{-1, 0, +1}`) with an explicit `scale`.
    pub fn from_ternary_i8(
        weights: &[i8],
        rows: usize,
        cols: usize,
        scale: f32,
    ) -> Result<Self, MatrixError> {
        let total = checked_numel(rows, cols)?;
        if weights.len() != total {
            return Err(MatrixError::DimensionMismatch {
                expected: format!("{total} ({rows}x{cols})"),
                found: weights.len().to_string(),
            });
        }

        let row_bytes = cols.div_ceil(4);
        let mut packed = vec![0u8; rows * row_bytes];
        for r in 0..rows {
            let row_offset = r * cols;
            let row_pack = &mut packed[r * row_bytes..(r + 1) * row_bytes];
            for c in 0..cols {
                let q = weights[row_offset + c].clamp(-1, 1);
                pack_weight(row_pack, c, q);
            }
        }

        Ok(Self {
            rows,
            cols,
            scale,
            packed,
        })
    }

    /// Returns the unpacked ternary weight `{-1, 0, +1}` at `(row, col)`.
    #[inline]
    pub fn get(&self, row: usize, col: usize) -> i8 {
        debug_assert!(row < self.rows && col < self.cols);
        let row_bytes = self.cols.div_ceil(4);
        let byte_idx = row * row_bytes + (col >> 2);
        let code = (self.packed[byte_idx] >> ((col & 3) * 2)) & 0b11;
        match code {
            1 => 1,
            2 => -1,
            _ => 0,
        }
    }

    /// Returns total storage size in bytes (`packed.len() + 4` for `scale: f32`).
    pub fn memory_bytes(&self) -> usize {
        self.packed.len() + std::mem::size_of::<f32>()
    }

    /// Computes `out[batch, cols] = x[batch, rows] * self[rows, cols]` with **zero**
    /// floating-point multiplications and **zero** branches in the inner loop,
    /// streaming row-major weights across batch blocks of up to 8 rows and multiplying
    /// by `self.scale` once per output element.
    pub fn matmul_add_only(
        &self,
        x: &[f32],
        batch: usize,
        out: &mut [f32],
    ) -> Result<(), MatrixError> {
        validate_matmul_dims(batch, self.rows, self.cols, x.len(), out.len())?;
        out.fill(0.0);

        if batch == 0 || self.rows == 0 || self.cols == 0 {
            return Ok(());
        }

        const B_BLK: usize = 8;
        let mut b0 = 0usize;
        while b0 < batch {
            let b1 = (b0 + B_BLK).min(batch);
            let b_len = b1 - b0;
            let out_blk = &mut out[b0 * self.cols..b1 * self.cols];
            let mut out_rows: [&mut [f32]; B_BLK] =
                [&mut [], &mut [], &mut [], &mut [], &mut [], &mut [], &mut [], &mut []];
            for (slot, row) in out_rows[..b_len]
                .iter_mut()
                .zip(out_blk.chunks_exact_mut(self.cols))
            {
                *slot = row;
            }

            let mut xb = [0u32; B_BLK];
            for k in 0..self.rows {
                for (bi, slot) in xb[..b_len].iter_mut().enumerate() {
                    *slot = x[(b0 + bi) * self.rows + k].to_bits();
                }
                self.add_row_slice_block_unscaled(
                    k,
                    0,
                    self.cols,
                    &xb[..b_len],
                    &mut out_rows[..b_len],
                );
            }

            for row in out_rows[..b_len].iter_mut() {
                for v in row.iter_mut() {
                    *v *= self.scale;
                }
            }

            b0 = b1;
        }

        Ok(())
    }

    /// Streams `self[row, col_start..col_end]` sequentially once and accumulates
    /// branchless add-only contributions into `acc[0..(col_end - col_start)]`
    /// for a single activation scalar `x_bits = x_val.to_bits()`.
    #[inline]
    pub(crate) fn add_row_slice_unscaled(
        &self,
        row: usize,
        col_start: usize,
        col_end: usize,
        x_bits: u32,
        acc: &mut [f32],
    ) {
        let len = col_end - col_start;
        if len == 0 {
            return;
        }
        debug_assert!(row < self.rows && col_end <= self.cols && acc.len() >= len);

        let row_bytes = self.cols.div_ceil(4);
        let w_row = &self.packed[row * row_bytes..(row + 1) * row_bytes];
        let mut c = col_start;
        let mut off = 0usize;

        while c < col_end && (c & 3) != 0 {
            let code = ((w_row[c >> 2] >> ((c & 3) * 2)) & 0b11) as usize;
            acc[off] += f32::from_bits((x_bits & CODE_MASK_LUT[code]) ^ CODE_SIGN_LUT[code]);
            c += 1;
            off += 1;
        }

        let full_bytes = (col_end - c) >> 2;
        if full_bytes > 0 {
            let cb_start = c >> 2;
            let acc_aligned = &mut acc[off..off + full_bytes * 4];
            let w_aligned = &w_row[cb_start..cb_start + full_bytes];
            for (dst, &byte) in acc_aligned.chunks_exact_mut(4).zip(w_aligned.iter()) {
                let m = MASK_LUT[byte as usize];
                let s = SIGN_LUT[byte as usize];
                dst[0] += f32::from_bits((x_bits & m[0]) ^ s[0]);
                dst[1] += f32::from_bits((x_bits & m[1]) ^ s[1]);
                dst[2] += f32::from_bits((x_bits & m[2]) ^ s[2]);
                dst[3] += f32::from_bits((x_bits & m[3]) ^ s[3]);
            }
            let consumed = full_bytes * 4;
            c += consumed;
            off += consumed;
        }

        while c < col_end {
            let code = ((w_row[c >> 2] >> ((c & 3) * 2)) & 0b11) as usize;
            acc[off] += f32::from_bits((x_bits & CODE_MASK_LUT[code]) ^ CODE_SIGN_LUT[code]);
            c += 1;
            off += 1;
        }
    }

    /// Streams `self[row, col_start..col_end]` sequentially once and amortizes each
    /// packed byte and LUT lookup across all `x_bits.len()` batch rows in `acc_rows`.
    #[inline]
    pub(crate) fn add_row_slice_block_unscaled(
        &self,
        row: usize,
        col_start: usize,
        col_end: usize,
        x_bits: &[u32],
        acc_rows: &mut [&mut [f32]],
    ) {
        let len = col_end - col_start;
        if len == 0 || x_bits.is_empty() {
            return;
        }
        debug_assert!(row < self.rows && col_end <= self.cols);
        debug_assert_eq!(x_bits.len(), acc_rows.len());

        let row_bytes = self.cols.div_ceil(4);
        let w_row = &self.packed[row * row_bytes..(row + 1) * row_bytes];
        let mut c = col_start;
        let mut off = 0usize;

        while c < col_end && (c & 3) != 0 {
            let code = ((w_row[c >> 2] >> ((c & 3) * 2)) & 0b11) as usize;
            let cm = CODE_MASK_LUT[code];
            let cs = CODE_SIGN_LUT[code];
            for (acc_row, &xb) in acc_rows.iter_mut().zip(x_bits.iter()) {
                acc_row[off] += f32::from_bits((xb & cm) ^ cs);
            }
            c += 1;
            off += 1;
        }

        let full_bytes = (col_end - c) >> 2;
        if full_bytes > 0 {
            let cb_start = c >> 2;
            let w_aligned = &w_row[cb_start..cb_start + full_bytes];
            for (w_idx, &byte) in w_aligned.iter().enumerate() {
                let m = MASK_LUT[byte as usize];
                let s = SIGN_LUT[byte as usize];
                let col_off = off + w_idx * 4;
                for (acc_row, &xb) in acc_rows.iter_mut().zip(x_bits.iter()) {
                    let dst = &mut acc_row[col_off..col_off + 4];
                    dst[0] += f32::from_bits((xb & m[0]) ^ s[0]);
                    dst[1] += f32::from_bits((xb & m[1]) ^ s[1]);
                    dst[2] += f32::from_bits((xb & m[2]) ^ s[2]);
                    dst[3] += f32::from_bits((xb & m[3]) ^ s[3]);
                }
            }
            let consumed = full_bytes * 4;
            c += consumed;
            off += consumed;
        }

        while c < col_end {
            let code = ((w_row[c >> 2] >> ((c & 3) * 2)) & 0b11) as usize;
            let cm = CODE_MASK_LUT[code];
            let cs = CODE_SIGN_LUT[code];
            for (acc_row, &xb) in acc_rows.iter_mut().zip(x_bits.iter()) {
                acc_row[off] += f32::from_bits((xb & cm) ^ cs);
            }
            c += 1;
            off += 1;
        }
    }
}

#[inline]
fn pack_weight(row_packed: &mut [u8], col: usize, q: i8) {
    let code: u8 = match q {
        1 => 0b01,
        -1 => 0b10,
        _ => 0b00,
    };
    if code != 0 {
        row_packed[col >> 2] |= code << ((col & 3) * 2);
    }
}
