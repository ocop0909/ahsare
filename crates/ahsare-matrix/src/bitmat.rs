//! 1.58-bit Add-Only Ternary Matrix (`{-1, 0, +1}`), packed 4 weights per byte.

use crate::error::MatrixError;
use crate::{checked_numel, validate_matmul_dims};

/// 1.58-bit ternary matrix storing `{-1, 0, +1}` at 2 bits per weight (4 weights/byte).
///
/// Encoding per 2-bit slot: `00 = 0`, `01 = +1`, `10 = -1`.
/// Weights are packed column-major so column segments are sequential for add-only inner loops
/// and L1-tiled fused FFN execution.
#[derive(Debug, Clone, PartialEq)]
pub struct BitMat158 {
    /// Number of rows (`M`).
    pub rows: usize,
    /// Number of columns (`N`).
    pub cols: usize,
    /// Dequantization scale factor (`absmean` gamma).
    pub scale: f32,
    /// Packed 2-bit weights (4 weights per byte).
    pub packed: Vec<u8>,
}

impl BitMat158 {
    /// Quantizes row-major `f32` weights `[rows, cols]` via `absmean` into `{-1, 0, +1}`
    /// and packs 4 ternary weights per byte.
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

        let sum_abs: f64 = weights.iter().map(|&w| (w as f64).abs()).sum();
        let absmean = (sum_abs / total as f64) as f32;
        if absmean == 0.0 {
            return Ok(Self {
                rows,
                cols,
                scale: 0.0,
                packed: vec![0u8; total.div_ceil(4)],
            });
        }

        let inv_scale = 1.0 / absmean;
        let mut packed = vec![0u8; total.div_ceil(4)];
        for r in 0..rows {
            let row_offset = r * cols;
            for c in 0..cols {
                let q = (weights[row_offset + c] * inv_scale).round().clamp(-1.0, 1.0) as i8;
                pack_weight(&mut packed, c * rows + r, q);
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

        let mut packed = vec![0u8; total.div_ceil(4)];
        for r in 0..rows {
            let row_offset = r * cols;
            for c in 0..cols {
                let q = weights[row_offset + c].clamp(-1, 1);
                pack_weight(&mut packed, c * rows + r, q);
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
        let idx = col * self.rows + row;
        let code = (self.packed[idx >> 2] >> ((idx & 3) * 2)) & 0b11;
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
    /// floating-point multiplications in the inner loop (`acc += xv` / `acc -= xv`),
    /// multiplying by `self.scale` once per output element.
    pub fn matmul_add_only(
        &self,
        x: &[f32],
        batch: usize,
        out: &mut [f32],
    ) -> Result<(), MatrixError> {
        validate_matmul_dims(batch, self.rows, self.cols, x.len(), out.len())?;

        for b in 0..batch {
            let x_row = &x[b * self.rows..(b + 1) * self.rows];
            let out_row = &mut out[b * self.cols..(b + 1) * self.cols];
            for (c, out_elem) in out_row.iter_mut().enumerate() {
                let acc = self.dot_col_segment_unscaled(c, 0, x_row);
                *out_elem = acc * self.scale;
            }
        }
        Ok(())
    }

    /// Accumulates `sum_{i} x_slice[i] * q[row_start + i, col]` using only additions and
    /// subtractions (zero multiplications).
    #[inline]
    pub(crate) fn dot_col_segment_unscaled(
        &self,
        col: usize,
        row_start: usize,
        x_slice: &[f32],
    ) -> f32 {
        let len = x_slice.len();
        let mut idx = col * self.rows + row_start;
        let mut i = 0usize;
        let mut acc = 0.0_f32;

        // Unaligned prefix until `idx` is 4-weight (byte) aligned.
        while i < len && (idx & 3) != 0 {
            let code = (self.packed[idx >> 2] >> ((idx & 3) * 2)) & 0b11;
            if code == 1 {
                acc += x_slice[i];
            } else if code == 2 {
                acc -= x_slice[i];
            }
            idx += 1;
            i += 1;
        }

        // Byte-aligned 4-weights-at-a-time fast path.
        let mut byte_idx = idx >> 2;
        while i + 4 <= len {
            let byte = self.packed[byte_idx];
            if byte != 0 {
                let c0 = byte & 0b11;
                let c1 = (byte >> 2) & 0b11;
                let c2 = (byte >> 4) & 0b11;
                let c3 = (byte >> 6) & 0b11;
                if c0 == 1 {
                    acc += x_slice[i];
                } else if c0 == 2 {
                    acc -= x_slice[i];
                }
                if c1 == 1 {
                    acc += x_slice[i + 1];
                } else if c1 == 2 {
                    acc -= x_slice[i + 1];
                }
                if c2 == 1 {
                    acc += x_slice[i + 2];
                } else if c2 == 2 {
                    acc -= x_slice[i + 2];
                }
                if c3 == 1 {
                    acc += x_slice[i + 3];
                } else if c3 == 2 {
                    acc -= x_slice[i + 3];
                }
            }
            byte_idx += 1;
            i += 4;
            idx += 4;
        }

        // Remaining suffix (< 4 elements).
        while i < len {
            let code = (self.packed[idx >> 2] >> ((idx & 3) * 2)) & 0b11;
            if code == 1 {
                acc += x_slice[i];
            } else if code == 2 {
                acc -= x_slice[i];
            }
            idx += 1;
            i += 1;
        }

        acc
    }
}

#[inline]
fn pack_weight(packed: &mut [u8], idx: usize, q: i8) {
    let code: u8 = match q {
        1 => 0b01,
        -1 => 0b10,
        _ => 0b00,
    };
    if code != 0 {
        packed[idx >> 2] |= code << ((idx & 3) * 2);
    }
}
