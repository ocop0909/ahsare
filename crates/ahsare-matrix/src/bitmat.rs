//! 1.58-bit Add-Only & T-MAC SIMD Ternary Matrix (`{-1, 0, +1}`), packed 4 weights per byte
//! in a 64-column-blocked K-pair nibble layout.

use crate::error::MatrixError;
use crate::{checked_numel, validate_matmul_dims};

/// Number of K-pairs (2 rows per pair) accumulated in `i16` before flushing to `i32`.
/// Since each K-pair LUT entry is in `[-126, +126]`, `128 * 126 = 16,128 < 32,767` (zero `i16` overflow).
#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
const TMAC_I16_FLUSH_PAIRS: usize = 128;

/// Stack LUT buffer capacity (in K-pairs) for zero-heap-allocation T-MAC execution.
const STACK_PAIR_CAP: usize = 1024;

/// Returns the active SIMD backend name used by [`BitMat158::matmul_tmac_simd`].
pub fn active_simd_backend() -> &'static str {
    #[cfg(target_arch = "x86_64")]
    {
        if std::arch::is_x86_feature_detected!("avx2") {
            return "AVX2 (vpshufb)";
        }
    }
    #[cfg(target_arch = "aarch64")]
    {
        return "NEON (vqtbl1q)";
    }
    #[allow(unreachable_code)]
    "Portable LUT"
}

/// 1.58-bit ternary matrix storing `{-1, 0, +1}` at 2 bits per weight (4 weights/byte).
///
/// Encoding per 2-bit slot: `00 = 0`, `01 = +1`, `10 = -1`.
///
/// ## 64-Col-Blocked K-Pair Nibble Layout
/// - `row_pairs = rows.div_ceil(2)`. Each pair `g` encodes rows `(2*g, 2*g + 1)`
///   (if `rows` is odd, row `2*g + 1` is padded as `00` = `0`).
/// - Columns are partitioned into 64-column blocks (`blk = 0..cols.div_ceil(64)`).
///   For block `blk`, `blk_cols = (cols - blk * 64).min(64)` and `blk_bytes = blk_cols.div_ceil(2)`.
///   Block `blk` starts at byte offset `(blk * 32) * row_pairs` and has length `row_pairs * blk_bytes`.
/// - Inside block `blk` at pair `g`, byte `i` (`0..blk_bytes`) holds:
///   - Low nibble (`bits 0..3`): column `blk * 64 + i` (`bits 0..1` = row `2*g`, `bits 2..3` = row `2*g + 1`).
///   - High nibble (`bits 4..7`): column `blk * 64 + blk_bytes + i` (or `0` if `>= cols`).
///
/// The packed bytes may be any byte container (`P: Deref<Target = [u8]>`): an owned `Vec<u8>`
/// (the default), or a view into a larger buffer such as a whole model file, so a loaded
/// model can multiply directly from its file image without copying the weights.
#[derive(Debug, Clone, PartialEq)]
pub struct BitMat158<P = Vec<u8>> {
    /// Number of rows (`M`).
    pub rows: usize,
    /// Number of columns (`N`).
    pub cols: usize,
    /// Dequantization scale factor (`absmean` gamma).
    pub scale: f32,
    /// Packed 2-bit weights in 64-column-blocked K-pair nibble order.
    pub packed: P,
}

impl BitMat158 {
    /// Quantizes row-major `f32` weights `[rows, cols]` via `absmean` into `{-1, 0, +1}`
    /// and packs 4 ternary weights per byte in the 64-col-blocked K-pair nibble layout.
    pub fn from_f32_absmean(
        weights: &[f32],
        rows: usize,
        cols: usize,
    ) -> Result<Self, MatrixError> {
        let total = checked_numel(rows, cols)?;
        if weights.len() != total {
            return Err(MatrixError::DimensionMismatch {
                expected: format!("{total} ({rows}x{cols})"),
                found: weights.len().to_string(),
            });
        }

        if let Some(bad) = weights.iter().find(|w| !w.is_finite()) {
            return Err(MatrixError::NonFinite(format!(
                "weight {bad} in from_f32_absmean"
            )));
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
                packed: vec![0u8; packed_byte_len(rows, cols)],
            });
        }

        // For subnormal `absmean` the reciprocal overflows to infinity (turning every non-zero
        // weight into +-1), so fall back to a true division in that case.
        let inv_scale = 1.0 / absmean;
        let packed = pack_blocked_kpair(rows, cols, |r, c| {
            let w = weights[r * cols + c];
            let ratio = if inv_scale.is_finite() {
                w * inv_scale
            } else {
                w / absmean
            };
            ratio.round().clamp(-1.0, 1.0) as i8
        });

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
        if !scale.is_finite() {
            return Err(MatrixError::NonFinite(format!(
                "scale {scale} in from_ternary_i8"
            )));
        }

        let packed = if total == 0 {
            Vec::new()
        } else {
            pack_blocked_kpair(rows, cols, |r, c| weights[r * cols + c].clamp(-1, 1))
        };

        Ok(Self {
            rows,
            cols,
            scale,
            packed,
        })
    }
}

impl<P: std::ops::Deref<Target = [u8]>> BitMat158<P> {
    /// Verifies that the public fields are mutually consistent
    /// (`rows * cols` does not overflow and `packed.len()` matches the blocked layout).
    ///
    /// Every matmul entry point calls this first, so a hand-built or corrupted `BitMat158`
    /// yields an error instead of a panic or an out-of-bounds SIMD read.
    pub fn validate(&self) -> Result<(), MatrixError> {
        checked_numel(self.rows, self.cols)?;
        let expected = packed_byte_len(self.rows, self.cols);
        if self.packed.len() != expected {
            return Err(MatrixError::DimensionMismatch {
                expected: format!("packed.len() == {expected} ({}x{})", self.rows, self.cols),
                found: self.packed.len().to_string(),
            });
        }
        Ok(())
    }

    /// Returns the unpacked ternary weight `{-1, 0, +1}` at `(row, col)` in O(1) time.
    #[inline]
    pub fn get(&self, row: usize, col: usize) -> i8 {
        debug_assert!(row < self.rows && col < self.cols);
        let row_pairs = self.rows.div_ceil(2);
        let g = row >> 1;
        let in_pair = row & 1;
        let blk = col >> 6;
        let local_col = col & 63;
        let blk_cols = (self.cols - (blk << 6)).min(64);
        let blk_bytes = blk_cols.div_ceil(2);
        let (byte_in_pair, nibble_shift) = if local_col >= blk_bytes {
            (local_col - blk_bytes, 4)
        } else {
            (local_col, 0)
        };
        let byte_idx = (blk * 32) * row_pairs + g * blk_bytes + byte_in_pair;
        let code = (self.packed[byte_idx] >> (nibble_shift + in_pair * 2)) & 0b11;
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
    /// using K-pair LUT accumulation across batch blocks of up to 8 rows and multiplying
    /// by `self.scale` once per output element.
    pub fn matmul_add_only(
        &self,
        x: &[f32],
        batch: usize,
        out: &mut [f32],
    ) -> Result<(), MatrixError> {
        self.validate()?;
        validate_matmul_dims(batch, self.rows, self.cols, x.len(), out.len())?;
        out.fill(0.0);

        if batch == 0 || self.rows == 0 || self.cols == 0 || self.scale == 0.0 {
            return Ok(());
        }

        const B_BLK: usize = 8;
        let mut b0 = 0usize;
        while b0 < batch {
            let b1 = (b0 + B_BLK).min(batch);
            let b_len = b1 - b0;
            let mut x_rows: [&[f32]; B_BLK] = [&[]; B_BLK];
            for (bi, slot) in x_rows[..b_len].iter_mut().enumerate() {
                let r_start = (b0 + bi) * self.rows;
                *slot = &x[r_start..r_start + self.rows];
            }

            let out_blk = &mut out[b0 * self.cols..b1 * self.cols];
            let mut out_rows: [&mut [f32]; B_BLK] = [
                &mut [],
                &mut [],
                &mut [],
                &mut [],
                &mut [],
                &mut [],
                &mut [],
                &mut [],
            ];
            for (slot, row) in out_rows[..b_len]
                .iter_mut()
                .zip(out_blk.chunks_exact_mut(self.cols))
            {
                *slot = row;
            }

            self.add_block_range_unscaled(
                0,
                self.rows,
                0,
                self.cols,
                &x_rows[..b_len],
                &mut out_rows[..b_len],
            );

            for row in out_rows[..b_len].iter_mut() {
                for v in row.iter_mut() {
                    *v *= self.scale;
                }
            }

            b0 = b1;
        }

        Ok(())
    }

    /// Computes `out[batch, cols] = x[batch, rows] * self[rows, cols]` using T-MAC
    /// 1.58-bit SIMD table lookups (`AVX2 vpshufb` / `ARM NEON vqtbl1q` / portable LUT).
    ///
    /// Dynamically quantizes each activation row to signed 7-bit integers `[-63, +63]`,
    /// precomputes 16-byte K-pair LUTs once per row (`[-126, +126]`, zero `i8` overflow),
    /// executes integer-only SIMD table lookups with `i16` -> `i32` flushing every 128 pairs,
    /// and dequantizes once per output element by `x_scale * self.scale`.
    pub fn matmul_tmac_simd(
        &self,
        x: &[f32],
        batch: usize,
        out: &mut [f32],
    ) -> Result<(), MatrixError> {
        self.validate()?;
        validate_matmul_dims(batch, self.rows, self.cols, x.len(), out.len())?;
        if !tmac_rows_supported(self.rows) {
            return Err(MatrixError::DimensionMismatch {
                expected: format!("rows <= {TMAC_MAX_ROWS} (i32 accumulator bound)"),
                found: self.rows.to_string(),
            });
        }

        if batch == 0 || self.rows == 0 || self.cols == 0 || self.scale == 0.0 {
            out.fill(0.0);
            return Ok(());
        }

        let row_pairs = self.rows.div_ceil(2);
        let mut stack_luts0 = [[0i8; 16]; STACK_PAIR_CAP];
        let mut stack_luts1 = [[0i8; 16]; STACK_PAIR_CAP];
        let mut heap_luts0 = Vec::new();
        let mut heap_luts1 = Vec::new();

        let (luts0, luts1): (&mut [[i8; 16]], &mut [[i8; 16]]) = if row_pairs <= STACK_PAIR_CAP {
            (&mut stack_luts0[..row_pairs], &mut stack_luts1[..row_pairs])
        } else {
            heap_luts0.resize(row_pairs, [0i8; 16]);
            heap_luts1.resize(row_pairs, [0i8; 16]);
            (&mut heap_luts0, &mut heap_luts1)
        };

        let mut b = 0usize;
        while b + 1 < batch {
            let x_row0 = &x[b * self.rows..(b + 1) * self.rows];
            let x_row1 = &x[(b + 1) * self.rows..(b + 2) * self.rows];
            let (out_row0, out_row1) = {
                let slice = &mut out[b * self.cols..(b + 2) * self.cols];
                slice.split_at_mut(self.cols)
            };

            if !(all_finite(x_row0) && all_finite(x_row1)) {
                self.tmac_one_row(x_row0, luts0, out_row0);
                self.tmac_one_row(x_row1, luts1, out_row1);
                b += 2;
                continue;
            }

            let x_scale0 = quantize_row_to_kpair_luts(x_row0, 0, self.rows, luts0);
            let x_scale1 = quantize_row_to_kpair_luts(x_row1, 0, self.rows, luts1);

            if x_scale0 == 0.0 && x_scale1 == 0.0 {
                out_row0.fill(0.0);
                out_row1.fill(0.0);
            } else if x_scale0 == 0.0 {
                out_row0.fill(0.0);
                self.tmac_full_row_from_luts(luts1, x_scale1 * self.scale, out_row1);
            } else if x_scale1 == 0.0 {
                self.tmac_full_row_from_luts(luts0, x_scale0 * self.scale, out_row0);
                out_row1.fill(0.0);
            } else {
                self.tmac_full_two_rows_from_luts(
                    luts0,
                    luts1,
                    x_scale0 * self.scale,
                    x_scale1 * self.scale,
                    out_row0,
                    out_row1,
                );
            }
            b += 2;
        }

        if b < batch {
            let x_row = &x[b * self.rows..(b + 1) * self.rows];
            let out_row = &mut out[b * self.cols..(b + 1) * self.cols];
            self.tmac_one_row(x_row, luts0, out_row);
        }

        Ok(())
    }

    /// Single-row T-MAC. Rows containing NaN/Inf cannot be represented by the 7-bit activation
    /// quantizer (NaN would silently become 0), so they use the exact `f32` add-only kernel,
    /// which propagates non-finite values exactly like the reference.
    fn tmac_one_row(&self, x_row: &[f32], luts: &mut [[i8; 16]], out_row: &mut [f32]) {
        if !all_finite(x_row) {
            out_row.fill(0.0);
            self.add_block_range_unscaled(
                0,
                self.rows,
                0,
                self.cols,
                &[x_row],
                &mut [&mut *out_row],
            );
            for v in out_row.iter_mut() {
                *v *= self.scale;
            }
            return;
        }
        let x_scale = quantize_row_to_kpair_luts(x_row, 0, self.rows, luts);
        if x_scale == 0.0 {
            out_row.fill(0.0);
        } else {
            self.tmac_full_row_from_luts(luts, x_scale * self.scale, out_row);
        }
    }

    /// Exact `f32` add-only accumulation over `self[row_start..row_end, col_start..col_end]`
    /// into `acc_rows[bi][0..(col_end - col_start)]` using 16-entry `f32` K-pair LUTs
    /// with zero floating-point multiplications.
    pub(crate) fn add_block_range_unscaled(
        &self,
        row_start: usize,
        row_end: usize,
        col_start: usize,
        col_end: usize,
        x_rows: &[&[f32]],
        acc_rows: &mut [&mut [f32]],
    ) {
        let r_len = row_end - row_start;
        let c_len = col_end - col_start;
        if r_len == 0 || c_len == 0 || x_rows.is_empty() {
            return;
        }
        debug_assert!(row_end <= self.rows && col_end <= self.cols);
        debug_assert_eq!(x_rows.len(), acc_rows.len());

        let row_pairs = self.rows.div_ceil(2);
        let g_start = row_start >> 1;
        let g_end = row_end.div_ceil(2);
        let blk_start = col_start >> 6;
        let blk_end = col_end.div_ceil(64);
        let b_len = x_rows.len();

        for blk in blk_start..blk_end {
            let blk_col_start = blk * 64;
            let blk_cols = (self.cols - blk_col_start).min(64);
            let blk_bytes = blk_cols.div_ceil(2);
            let blk_off = (blk * 32) * row_pairs;

            let c_lo = col_start.max(blk_col_start) - blk_col_start;
            let c_hi = col_end.min(blk_col_start + blk_cols) - blk_col_start;

            if c_lo == 0 && c_hi == blk_cols {
                let out_off = blk_col_start - col_start;
                for g in g_start..g_end {
                    let r0 = g * 2;
                    let r1 = r0 + 1;
                    let w_slice =
                        &self.packed[blk_off + g * blk_bytes..blk_off + (g + 1) * blk_bytes];

                    let mut luts = [[0.0_f32; 16]; 8];
                    for bi in 0..b_len {
                        let x0 = if r0 >= row_start && r0 < row_end {
                            x_rows[bi][r0 - row_start]
                        } else {
                            0.0
                        };
                        let x1 = if r1 >= row_start && r1 < row_end {
                            x_rows[bi][r1 - row_start]
                        } else {
                            0.0
                        };
                        build_f32_kpair_lut(x0, x1, &mut luts[bi]);
                    }

                    let pairs_both = blk_cols - blk_bytes;
                    for (bi, acc_row) in acc_rows.iter_mut().enumerate() {
                        let lut = &luts[bi];
                        let (lo_dst, rest) =
                            acc_row[out_off..out_off + blk_cols].split_at_mut(blk_bytes);
                        for i in 0..pairs_both {
                            let byte = w_slice[i];
                            lo_dst[i] += lut[(byte & 0x0F) as usize];
                            rest[i] += lut[(byte >> 4) as usize];
                        }
                        if pairs_both < blk_bytes {
                            let byte = w_slice[blk_bytes - 1];
                            lo_dst[blk_bytes - 1] += lut[(byte & 0x0F) as usize];
                        }
                    }
                }
            } else {
                for g in g_start..g_end {
                    let r0 = g * 2;
                    let r1 = r0 + 1;
                    let w_slice =
                        &self.packed[blk_off + g * blk_bytes..blk_off + (g + 1) * blk_bytes];

                    let mut luts = [[0.0_f32; 16]; 8];
                    for bi in 0..b_len {
                        let x0 = if r0 >= row_start && r0 < row_end {
                            x_rows[bi][r0 - row_start]
                        } else {
                            0.0
                        };
                        let x1 = if r1 >= row_start && r1 < row_end {
                            x_rows[bi][r1 - row_start]
                        } else {
                            0.0
                        };
                        build_f32_kpair_lut(x0, x1, &mut luts[bi]);
                    }

                    for local_c in c_lo..c_hi {
                        let (byte_i, shift) = if local_c >= blk_bytes {
                            (local_c - blk_bytes, 4)
                        } else {
                            (local_c, 0)
                        };
                        let nib = ((w_slice[byte_i] >> shift) & 0x0F) as usize;
                        let out_idx = (blk_col_start + local_c) - col_start;
                        for (bi, acc_row) in acc_rows.iter_mut().enumerate() {
                            acc_row[out_idx] += luts[bi][nib];
                        }
                    }
                }
            }
        }
    }

    /// Executes T-MAC SIMD on a single row across all columns using precomputed K-pair LUTs.
    #[inline]
    pub(crate) fn tmac_full_row_from_luts(
        &self,
        luts: &[[i8; 16]],
        dequant: f32,
        out_row: &mut [f32],
    ) {
        let row_pairs = self.rows.div_ceil(2);
        debug_assert_eq!(luts.len(), row_pairs);
        debug_assert_eq!(out_row.len(), self.cols);

        let num_blocks = self.cols.div_ceil(64);
        for blk in 0..num_blocks {
            let col_start = blk * 64;
            let blk_cols = (self.cols - col_start).min(64);
            let blk_bytes = blk_cols.div_ceil(2);
            let blk_off = (blk * 32) * row_pairs;
            let blk_packed = &self.packed[blk_off..blk_off + row_pairs * blk_bytes];

            let mut acc = [0i32; 64];
            if blk_cols == 64 {
                tmac_block64_dispatch(luts, blk_packed, &mut acc);
            } else {
                tmac_block_scalar(luts, blk_packed, blk_cols, blk_bytes, &mut acc[..blk_cols]);
            }

            let dst = &mut out_row[col_start..col_start + blk_cols];
            for (d, &a) in dst.iter_mut().zip(acc[..blk_cols].iter()) {
                *d = (a as f32) * dequant;
            }
        }
    }

    /// Executes T-MAC SIMD on two rows simultaneously across all columns to amortize weight loads.
    #[inline]
    fn tmac_full_two_rows_from_luts(
        &self,
        luts0: &[[i8; 16]],
        luts1: &[[i8; 16]],
        dequant0: f32,
        dequant1: f32,
        out_row0: &mut [f32],
        out_row1: &mut [f32],
    ) {
        let row_pairs = self.rows.div_ceil(2);
        debug_assert_eq!(luts0.len(), row_pairs);
        debug_assert_eq!(luts1.len(), row_pairs);

        let num_blocks = self.cols.div_ceil(64);
        for blk in 0..num_blocks {
            let col_start = blk * 64;
            let blk_cols = (self.cols - col_start).min(64);
            let blk_bytes = blk_cols.div_ceil(2);
            let blk_off = (blk * 32) * row_pairs;
            let blk_packed = &self.packed[blk_off..blk_off + row_pairs * blk_bytes];

            let mut acc0 = [0i32; 64];
            let mut acc1 = [0i32; 64];
            if blk_cols == 64 {
                tmac_block64_two_dispatch(luts0, luts1, blk_packed, &mut acc0, &mut acc1);
            } else {
                tmac_block_scalar(
                    luts0,
                    blk_packed,
                    blk_cols,
                    blk_bytes,
                    &mut acc0[..blk_cols],
                );
                tmac_block_scalar(
                    luts1,
                    blk_packed,
                    blk_cols,
                    blk_bytes,
                    &mut acc1[..blk_cols],
                );
            }

            let dst0 = &mut out_row0[col_start..col_start + blk_cols];
            let dst1 = &mut out_row1[col_start..col_start + blk_cols];
            for i in 0..blk_cols {
                dst0[i] = (acc0[i] as f32) * dequant0;
                dst1[i] = (acc1[i] as f32) * dequant1;
            }
        }
    }

    /// Executes T-MAC SIMD on a sub-range of pairs `g_start..g_end` for a single column block `blk`
    /// (zero-heap-alloc building block for [`crate::FusedFfnKernel::forward_tmac_simd`]).
    #[inline]
    pub(crate) fn tmac_pair_range_block(
        &self,
        g_start: usize,
        luts: &[[i8; 16]],
        blk: usize,
        acc_out: &mut [i32],
    ) {
        let row_pairs = self.rows.div_ceil(2);
        let blk_cols = (self.cols - blk * 64).min(64);
        let blk_bytes = blk_cols.div_ceil(2);
        let blk_off = (blk * 32) * row_pairs;
        let g_len = luts.len();
        debug_assert!(g_start + g_len <= row_pairs);
        debug_assert!(acc_out.len() >= blk_cols);

        let blk_packed =
            &self.packed[blk_off + g_start * blk_bytes..blk_off + (g_start + g_len) * blk_bytes];
        if blk_cols == 64 {
            let acc_arr: &mut [i32; 64] = (&mut acc_out[..64]).try_into().unwrap();
            tmac_block64_dispatch(luts, blk_packed, acc_arr);
        } else {
            tmac_block_scalar(
                luts,
                blk_packed,
                blk_cols,
                blk_bytes,
                &mut acc_out[..blk_cols],
            );
        }
    }

    /// Executes T-MAC SIMD on `self[0..self.rows, col_start..col_end]` for a single batch row
    /// whose full `0..self.rows` K-pair LUTs are in `luts`.
    #[inline]
    pub(crate) fn tmac_col_range_full_rows(
        &self,
        luts: &[[i8; 16]],
        col_start: usize,
        col_end: usize,
        acc_out: &mut [i32],
    ) {
        let row_pairs = self.rows.div_ceil(2);
        let c_len = col_end - col_start;
        debug_assert_eq!(luts.len(), row_pairs);
        debug_assert!(acc_out.len() >= c_len);

        let blk_start = col_start >> 6;
        let blk_end = col_end.div_ceil(64);

        for blk in blk_start..blk_end {
            let blk_col_start = blk * 64;
            let blk_cols = (self.cols - blk_col_start).min(64);
            let blk_bytes = blk_cols.div_ceil(2);
            let blk_off = (blk * 32) * row_pairs;
            let blk_packed = &self.packed[blk_off..blk_off + row_pairs * blk_bytes];

            let c_lo = col_start.max(blk_col_start) - blk_col_start;
            let c_hi = col_end.min(blk_col_start + blk_cols) - blk_col_start;
            let out_off = (blk_col_start + c_lo) - col_start;

            if c_lo == 0 && c_hi == 64 && blk_cols == 64 {
                let acc_arr: &mut [i32; 64] =
                    (&mut acc_out[out_off..out_off + 64]).try_into().unwrap();
                tmac_block64_dispatch(luts, blk_packed, acc_arr);
            } else if c_lo == 0 && c_hi == blk_cols {
                tmac_block_scalar(
                    luts,
                    blk_packed,
                    blk_cols,
                    blk_bytes,
                    &mut acc_out[out_off..out_off + blk_cols],
                );
            } else {
                tmac_block_partial_scalar(
                    luts,
                    blk_packed,
                    blk_bytes,
                    c_lo,
                    c_hi,
                    &mut acc_out[out_off..out_off + (c_hi - c_lo)],
                );
            }
        }
    }
}

/// Largest row count the T-MAC kernels accept: every K-pair LUT entry is at most 126 in
/// magnitude and the per-column `i32` accumulator must hold `row_pairs * 126`.
pub(crate) const TMAC_MAX_ROWS: usize = 2 * (i32::MAX as usize / 126);

/// Returns `true` if `rows` cannot overflow the `i32` T-MAC accumulators.
#[inline]
pub(crate) fn tmac_rows_supported(rows: usize) -> bool {
    rows <= TMAC_MAX_ROWS
}

#[inline]
fn all_finite(v: &[f32]) -> bool {
    v.iter().all(|x| x.is_finite())
}

/// Computes packed byte length for the 64-col-blocked K-pair nibble layout.
#[inline]
pub(crate) fn packed_byte_len(rows: usize, cols: usize) -> usize {
    if rows == 0 || cols == 0 {
        return 0;
    }
    let row_pairs = rows.div_ceil(2);
    let num_blocks = cols.div_ceil(64);
    let last_blk_cols = cols - (num_blocks - 1) * 64;
    let last_blk_bytes = last_blk_cols.div_ceil(2);
    ((num_blocks - 1) * 32 + last_blk_bytes) * row_pairs
}

#[inline]
fn encode_ternary(q: i8) -> u8 {
    match q {
        1 => 0b01,
        -1 => 0b10,
        _ => 0b00,
    }
}

fn pack_blocked_kpair<F: Fn(usize, usize) -> i8>(rows: usize, cols: usize, get_q: F) -> Vec<u8> {
    let row_pairs = rows.div_ceil(2);
    let num_blocks = cols.div_ceil(64);
    let mut packed = vec![0u8; packed_byte_len(rows, cols)];

    for blk in 0..num_blocks {
        let blk_col_start = blk * 64;
        let blk_cols = (cols - blk_col_start).min(64);
        let blk_bytes = blk_cols.div_ceil(2);
        let blk_off = (blk * 32) * row_pairs;

        for g in 0..row_pairs {
            let r0 = g * 2;
            let r1 = r0 + 1;
            let pair_off = blk_off + g * blk_bytes;

            for i in 0..blk_bytes {
                let c0 = blk_col_start + i;
                let q00 = encode_ternary(get_q(r0, c0));
                let q10 = if r1 < rows {
                    encode_ternary(get_q(r1, c0))
                } else {
                    0
                };
                let lo = q00 | (q10 << 2);

                let c1 = blk_col_start + blk_bytes + i;
                let hi = if c1 < cols {
                    let q01 = encode_ternary(get_q(r0, c1));
                    let q11 = if r1 < rows {
                        encode_ternary(get_q(r1, c1))
                    } else {
                        0
                    };
                    q01 | (q11 << 2)
                } else {
                    0
                };

                packed[pair_off + i] = lo | (hi << 4);
            }
        }
    }

    packed
}

#[inline]
fn build_f32_kpair_lut(x0: f32, x1: f32, lut: &mut [f32; 16]) {
    let neg_x0 = f32::from_bits(x0.to_bits() ^ 0x8000_0000);
    let neg_x1 = f32::from_bits(x1.to_bits() ^ 0x8000_0000);
    let sum = x0 + x1;
    let diff = x0 + neg_x1;
    let neg_diff = neg_x0 + x1;
    let neg_sum = neg_x0 + neg_x1;

    *lut = [
        0.0, x0, neg_x0, 0.0, x1, sum, neg_diff, 0.0, neg_x1, diff, neg_sum, 0.0, 0.0, 0.0, 0.0,
        0.0,
    ];
}

#[inline]
fn fill_i8_kpair_lut(x0: i8, x1: i8, lut: &mut [i8; 16]) {
    let p = x0 + x1;
    let m = x0 - x1;
    *lut = [0, x0, -x0, 0, x1, p, -m, 0, -x1, m, -p, 0, 0, 0, 0, 0];
}

/// Dynamically quantizes an activation slice `x_vals` representing rows
/// `row_start..(row_start + x_vals.len())` to signed 7-bit `[-63, +63]` and fills
/// 16-byte K-pair LUTs `luts[0..(row_end.div_ceil(2) - row_start/2)]`.
///
/// Returns `x_scale = absmax / 63.0` (`0.0` if `absmax == 0.0`).
#[inline]
pub(crate) fn quantize_row_to_kpair_luts(
    x_vals: &[f32],
    row_start: usize,
    row_end: usize,
    luts: &mut [[i8; 16]],
) -> f32 {
    debug_assert_eq!(x_vals.len(), row_end - row_start);
    let g_start = row_start >> 1;
    let g_end = row_end.div_ceil(2);
    debug_assert_eq!(luts.len(), g_end - g_start);

    let absmax = x_vals.iter().fold(0.0_f32, |m, &v| m.max(v.abs()));
    let x_scale = absmax / 63.0;
    if absmax == 0.0 || x_scale == 0.0 {
        for lut in luts.iter_mut() {
            *lut = [0i8; 16];
        }
        return 0.0;
    }

    let inv_scale = 1.0 / x_scale;
    for (idx, g) in (g_start..g_end).enumerate() {
        let r0 = g * 2;
        let r1 = r0 + 1;
        let q0 = if r0 >= row_start && r0 < row_end {
            quantize_act(x_vals[r0 - row_start], x_scale, inv_scale)
        } else {
            0
        };
        let q1 = if r1 >= row_start && r1 < row_end {
            quantize_act(x_vals[r1 - row_start], x_scale, inv_scale)
        } else {
            0
        };
        fill_i8_kpair_lut(q0, q1, &mut luts[idx]);
    }

    x_scale
}

/// Quantizes one activation to `[-63, 63]`; uses a true division when `1 / x_scale` overflows
/// (subnormal `x_scale`), where multiplying by the infinite reciprocal would saturate everything.
#[inline]
pub(crate) fn quantize_act(v: f32, x_scale: f32, inv_scale: f32) -> i8 {
    let q = if inv_scale.is_finite() {
        v * inv_scale
    } else {
        v / x_scale
    };
    q.round().clamp(-63.0, 63.0) as i8
}

/// Builds K-pair LUTs for a sub-chunk `chunk_row_start..chunk_row_end` using a known `inv_scale`.
#[inline]
pub(crate) fn quantize_chunk_with_inv_scale(
    x_full: &[f32],
    chunk_row_start: usize,
    chunk_row_end: usize,
    x_scale: f32,
    inv_scale: f32,
    luts: &mut [[i8; 16]],
) {
    let g_start = chunk_row_start >> 1;
    let g_end = chunk_row_end.div_ceil(2);
    debug_assert_eq!(luts.len(), g_end - g_start);

    for (idx, g) in (g_start..g_end).enumerate() {
        let r0 = g * 2;
        let r1 = r0 + 1;
        let q0 = if r0 >= chunk_row_start && r0 < chunk_row_end {
            quantize_act(x_full[r0], x_scale, inv_scale)
        } else {
            0
        };
        let q1 = if r1 >= chunk_row_start && r1 < chunk_row_end {
            quantize_act(x_full[r1], x_scale, inv_scale)
        } else {
            0
        };
        fill_i8_kpair_lut(q0, q1, &mut luts[idx]);
    }
}

#[inline]
fn tmac_block64_dispatch(luts: &[[i8; 16]], blk_packed: &[u8], acc_out: &mut [i32; 64]) {
    // Hard (release-mode) precondition of the unsafe SIMD kernels: 32 packed bytes per K-pair.
    assert_eq!(blk_packed.len(), luts.len() * 32);
    #[cfg(target_arch = "x86_64")]
    {
        if std::arch::is_x86_feature_detected!("avx2") {
            // SAFETY: `avx2` runtime feature check just succeeded and slice lengths are validated.
            unsafe {
                tmac_block64_avx2(luts, blk_packed, acc_out);
            }
            return;
        }
    }
    #[cfg(target_arch = "aarch64")]
    {
        // SAFETY: NEON is mandatory on aarch64 and slice lengths are validated.
        unsafe {
            tmac_block64_neon(luts, blk_packed, acc_out);
        }
        return;
    }
    #[allow(unreachable_code)]
    tmac_block_scalar(luts, blk_packed, 64, 32, acc_out);
}

#[inline]
fn tmac_block64_two_dispatch(
    luts0: &[[i8; 16]],
    luts1: &[[i8; 16]],
    blk_packed: &[u8],
    acc_out0: &mut [i32; 64],
    acc_out1: &mut [i32; 64],
) {
    // Hard (release-mode) preconditions of the unsafe SIMD kernel.
    assert_eq!(luts0.len(), luts1.len());
    assert_eq!(blk_packed.len(), luts0.len() * 32);
    #[cfg(target_arch = "x86_64")]
    {
        if std::arch::is_x86_feature_detected!("avx2") {
            // SAFETY: `avx2` runtime feature check just succeeded and slice lengths are validated.
            unsafe {
                tmac_block64_avx2_x2(luts0, luts1, blk_packed, acc_out0, acc_out1);
            }
            return;
        }
    }
    tmac_block64_dispatch(luts0, blk_packed, acc_out0);
    tmac_block64_dispatch(luts1, blk_packed, acc_out1);
}

/// Portable scalar T-MAC LUT kernel for full or tail blocks (`blk_cols <= 64`).
#[inline]
fn tmac_block_scalar(
    luts: &[[i8; 16]],
    blk_packed: &[u8],
    blk_cols: usize,
    blk_bytes: usize,
    acc_out: &mut [i32],
) {
    debug_assert_eq!(blk_packed.len(), luts.len() * blk_bytes);
    debug_assert_eq!(acc_out.len(), blk_cols);

    acc_out.fill(0);
    let pairs_both = blk_cols - blk_bytes;
    let (acc_lo, acc_hi) = acc_out.split_at_mut(blk_bytes);
    for (g, lut) in luts.iter().enumerate() {
        let w_row = &blk_packed[g * blk_bytes..(g + 1) * blk_bytes];
        for i in 0..pairs_both {
            let byte = w_row[i];
            acc_lo[i] += lut[(byte & 0x0F) as usize] as i32;
            acc_hi[i] += lut[(byte >> 4) as usize] as i32;
        }
        if pairs_both < blk_bytes {
            let byte = w_row[blk_bytes - 1];
            acc_lo[blk_bytes - 1] += lut[(byte & 0x0F) as usize] as i32;
        }
    }
}

/// Portable scalar T-MAC LUT kernel for an arbitrary column slice `c_lo..c_hi` within a block.
#[inline]
fn tmac_block_partial_scalar(
    luts: &[[i8; 16]],
    blk_packed: &[u8],
    blk_bytes: usize,
    c_lo: usize,
    c_hi: usize,
    acc_out: &mut [i32],
) {
    debug_assert_eq!(blk_packed.len(), luts.len() * blk_bytes);
    debug_assert_eq!(acc_out.len(), c_hi - c_lo);

    acc_out.fill(0);
    for (g, lut) in luts.iter().enumerate() {
        let w_row = &blk_packed[g * blk_bytes..(g + 1) * blk_bytes];
        for local_c in c_lo..c_hi {
            let (byte_i, shift) = if local_c >= blk_bytes {
                (local_c - blk_bytes, 4)
            } else {
                (local_c, 0)
            };
            let nib = ((w_row[byte_i] >> shift) & 0x0F) as usize;
            acc_out[local_c - c_lo] += lut[nib] as i32;
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn tmac_block64_avx2(luts: &[[i8; 16]], blk_packed: &[u8], acc_out: &mut [i32; 64]) {
    use std::arch::x86_64::*;

    debug_assert_eq!(blk_packed.len(), luts.len() * 32);

    let mask_0f = _mm256_set1_epi8(0x0F);
    let mut sum0 = _mm256_setzero_si256();
    let mut sum1 = _mm256_setzero_si256();
    let mut sum2 = _mm256_setzero_si256();
    let mut sum3 = _mm256_setzero_si256();
    let mut sum4 = _mm256_setzero_si256();
    let mut sum5 = _mm256_setzero_si256();
    let mut sum6 = _mm256_setzero_si256();
    let mut sum7 = _mm256_setzero_si256();

    let total = luts.len();
    let mut offset = 0usize;
    while offset < total {
        let chunk_len = (total - offset).min(TMAC_I16_FLUSH_PAIRS);
        let mut acc_lo0 = _mm256_setzero_si256();
        let mut acc_lo1 = _mm256_setzero_si256();
        let mut acc_hi0 = _mm256_setzero_si256();
        let mut acc_hi1 = _mm256_setzero_si256();

        let lut_ptr = luts.as_ptr().add(offset);
        let w_ptr = blk_packed.as_ptr().add(offset * 32);

        for k in 0..chunk_len {
            let lut_128 = _mm_loadu_si128(lut_ptr.add(k) as *const __m128i);
            let lut_256 = _mm256_broadcastsi128_si256(lut_128);
            let w = _mm256_loadu_si256(w_ptr.add(k * 32) as *const __m256i);

            let lo = _mm256_and_si256(w, mask_0f);
            let hi = _mm256_and_si256(_mm256_srli_epi16(w, 4), mask_0f);

            let p_lo = _mm256_shuffle_epi8(lut_256, lo);
            let p_hi = _mm256_shuffle_epi8(lut_256, hi);

            acc_lo0 = _mm256_add_epi16(acc_lo0, _mm256_cvtepi8_epi16(_mm256_castsi256_si128(p_lo)));
            acc_lo1 = _mm256_add_epi16(
                acc_lo1,
                _mm256_cvtepi8_epi16(_mm256_extracti128_si256(p_lo, 1)),
            );
            acc_hi0 = _mm256_add_epi16(acc_hi0, _mm256_cvtepi8_epi16(_mm256_castsi256_si128(p_hi)));
            acc_hi1 = _mm256_add_epi16(
                acc_hi1,
                _mm256_cvtepi8_epi16(_mm256_extracti128_si256(p_hi, 1)),
            );
        }

        sum0 = _mm256_add_epi32(sum0, _mm256_cvtepi16_epi32(_mm256_castsi256_si128(acc_lo0)));
        sum1 = _mm256_add_epi32(
            sum1,
            _mm256_cvtepi16_epi32(_mm256_extracti128_si256(acc_lo0, 1)),
        );
        sum2 = _mm256_add_epi32(sum2, _mm256_cvtepi16_epi32(_mm256_castsi256_si128(acc_lo1)));
        sum3 = _mm256_add_epi32(
            sum3,
            _mm256_cvtepi16_epi32(_mm256_extracti128_si256(acc_lo1, 1)),
        );
        sum4 = _mm256_add_epi32(sum4, _mm256_cvtepi16_epi32(_mm256_castsi256_si128(acc_hi0)));
        sum5 = _mm256_add_epi32(
            sum5,
            _mm256_cvtepi16_epi32(_mm256_extracti128_si256(acc_hi0, 1)),
        );
        sum6 = _mm256_add_epi32(sum6, _mm256_cvtepi16_epi32(_mm256_castsi256_si128(acc_hi1)));
        sum7 = _mm256_add_epi32(
            sum7,
            _mm256_cvtepi16_epi32(_mm256_extracti128_si256(acc_hi1, 1)),
        );

        offset += chunk_len;
    }

    let out_ptr = acc_out.as_mut_ptr();
    _mm256_storeu_si256(out_ptr.add(0) as *mut __m256i, sum0);
    _mm256_storeu_si256(out_ptr.add(8) as *mut __m256i, sum1);
    _mm256_storeu_si256(out_ptr.add(16) as *mut __m256i, sum2);
    _mm256_storeu_si256(out_ptr.add(24) as *mut __m256i, sum3);
    _mm256_storeu_si256(out_ptr.add(32) as *mut __m256i, sum4);
    _mm256_storeu_si256(out_ptr.add(40) as *mut __m256i, sum5);
    _mm256_storeu_si256(out_ptr.add(48) as *mut __m256i, sum6);
    _mm256_storeu_si256(out_ptr.add(56) as *mut __m256i, sum7);
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn tmac_block64_avx2_x2(
    luts0: &[[i8; 16]],
    luts1: &[[i8; 16]],
    blk_packed: &[u8],
    acc_out0: &mut [i32; 64],
    acc_out1: &mut [i32; 64],
) {
    use std::arch::x86_64::*;

    debug_assert_eq!(luts0.len(), luts1.len());
    debug_assert_eq!(blk_packed.len(), luts0.len() * 32);

    let mask_0f = _mm256_set1_epi8(0x0F);
    acc_out0.fill(0);
    acc_out1.fill(0);
    let total = luts0.len();
    let mut offset = 0usize;

    while offset < total {
        let chunk_len = (total - offset).min(TMAC_I16_FLUSH_PAIRS);
        let mut a0_lo0 = _mm256_setzero_si256();
        let mut a0_lo1 = _mm256_setzero_si256();
        let mut a0_hi0 = _mm256_setzero_si256();
        let mut a0_hi1 = _mm256_setzero_si256();

        let mut a1_lo0 = _mm256_setzero_si256();
        let mut a1_lo1 = _mm256_setzero_si256();
        let mut a1_hi0 = _mm256_setzero_si256();
        let mut a1_hi1 = _mm256_setzero_si256();

        let lut0_ptr = luts0.as_ptr().add(offset);
        let lut1_ptr = luts1.as_ptr().add(offset);
        let w_ptr = blk_packed.as_ptr().add(offset * 32);

        for k in 0..chunk_len {
            let w = _mm256_loadu_si256(w_ptr.add(k * 32) as *const __m256i);
            let lo = _mm256_and_si256(w, mask_0f);
            let hi = _mm256_and_si256(_mm256_srli_epi16(w, 4), mask_0f);

            let lut0_256 =
                _mm256_broadcastsi128_si256(_mm_loadu_si128(lut0_ptr.add(k) as *const __m128i));
            let p0_lo = _mm256_shuffle_epi8(lut0_256, lo);
            let p0_hi = _mm256_shuffle_epi8(lut0_256, hi);
            a0_lo0 = _mm256_add_epi16(a0_lo0, _mm256_cvtepi8_epi16(_mm256_castsi256_si128(p0_lo)));
            a0_lo1 = _mm256_add_epi16(
                a0_lo1,
                _mm256_cvtepi8_epi16(_mm256_extracti128_si256(p0_lo, 1)),
            );
            a0_hi0 = _mm256_add_epi16(a0_hi0, _mm256_cvtepi8_epi16(_mm256_castsi256_si128(p0_hi)));
            a0_hi1 = _mm256_add_epi16(
                a0_hi1,
                _mm256_cvtepi8_epi16(_mm256_extracti128_si256(p0_hi, 1)),
            );

            let lut1_256 =
                _mm256_broadcastsi128_si256(_mm_loadu_si128(lut1_ptr.add(k) as *const __m128i));
            let p1_lo = _mm256_shuffle_epi8(lut1_256, lo);
            let p1_hi = _mm256_shuffle_epi8(lut1_256, hi);
            a1_lo0 = _mm256_add_epi16(a1_lo0, _mm256_cvtepi8_epi16(_mm256_castsi256_si128(p1_lo)));
            a1_lo1 = _mm256_add_epi16(
                a1_lo1,
                _mm256_cvtepi8_epi16(_mm256_extracti128_si256(p1_lo, 1)),
            );
            a1_hi0 = _mm256_add_epi16(a1_hi0, _mm256_cvtepi8_epi16(_mm256_castsi256_si128(p1_hi)));
            a1_hi1 = _mm256_add_epi16(
                a1_hi1,
                _mm256_cvtepi8_epi16(_mm256_extracti128_si256(p1_hi, 1)),
            );
        }

        flush_i16x4_to_i32_mem(acc_out0, a0_lo0, a0_lo1, a0_hi0, a0_hi1);
        flush_i16x4_to_i32_mem(acc_out1, a1_lo0, a1_lo1, a1_hi0, a1_hi1);

        offset += chunk_len;
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
#[inline]
unsafe fn flush_i16x4_to_i32_mem(
    acc_out: &mut [i32; 64],
    lo0: std::arch::x86_64::__m256i,
    lo1: std::arch::x86_64::__m256i,
    hi0: std::arch::x86_64::__m256i,
    hi1: std::arch::x86_64::__m256i,
) {
    use std::arch::x86_64::*;
    let ptr = acc_out.as_mut_ptr();

    let s0 = _mm256_add_epi32(
        _mm256_loadu_si256(ptr.add(0) as *const __m256i),
        _mm256_cvtepi16_epi32(_mm256_castsi256_si128(lo0)),
    );
    let s1 = _mm256_add_epi32(
        _mm256_loadu_si256(ptr.add(8) as *const __m256i),
        _mm256_cvtepi16_epi32(_mm256_extracti128_si256(lo0, 1)),
    );
    let s2 = _mm256_add_epi32(
        _mm256_loadu_si256(ptr.add(16) as *const __m256i),
        _mm256_cvtepi16_epi32(_mm256_castsi256_si128(lo1)),
    );
    let s3 = _mm256_add_epi32(
        _mm256_loadu_si256(ptr.add(24) as *const __m256i),
        _mm256_cvtepi16_epi32(_mm256_extracti128_si256(lo1, 1)),
    );
    let s4 = _mm256_add_epi32(
        _mm256_loadu_si256(ptr.add(32) as *const __m256i),
        _mm256_cvtepi16_epi32(_mm256_castsi256_si128(hi0)),
    );
    let s5 = _mm256_add_epi32(
        _mm256_loadu_si256(ptr.add(40) as *const __m256i),
        _mm256_cvtepi16_epi32(_mm256_extracti128_si256(hi0, 1)),
    );
    let s6 = _mm256_add_epi32(
        _mm256_loadu_si256(ptr.add(48) as *const __m256i),
        _mm256_cvtepi16_epi32(_mm256_castsi256_si128(hi1)),
    );
    let s7 = _mm256_add_epi32(
        _mm256_loadu_si256(ptr.add(56) as *const __m256i),
        _mm256_cvtepi16_epi32(_mm256_extracti128_si256(hi1, 1)),
    );

    _mm256_storeu_si256(ptr.add(0) as *mut __m256i, s0);
    _mm256_storeu_si256(ptr.add(8) as *mut __m256i, s1);
    _mm256_storeu_si256(ptr.add(16) as *mut __m256i, s2);
    _mm256_storeu_si256(ptr.add(24) as *mut __m256i, s3);
    _mm256_storeu_si256(ptr.add(32) as *mut __m256i, s4);
    _mm256_storeu_si256(ptr.add(40) as *mut __m256i, s5);
    _mm256_storeu_si256(ptr.add(48) as *mut __m256i, s6);
    _mm256_storeu_si256(ptr.add(56) as *mut __m256i, s7);
}

#[cfg(target_arch = "aarch64")]
unsafe fn tmac_block64_neon(luts: &[[i8; 16]], blk_packed: &[u8], acc_out: &mut [i32; 64]) {
    use std::arch::aarch64::*;

    debug_assert_eq!(blk_packed.len(), luts.len() * 32);

    let mask_0f = vdupq_n_u8(0x0F);
    let mut sum = [vdupq_n_s32(0); 16];

    let total = luts.len();
    let mut offset = 0usize;
    while offset < total {
        let chunk_len = (total - offset).min(TMAC_I16_FLUSH_PAIRS);
        let mut acc = [vdupq_n_s16(0); 8];

        let lut_ptr = luts.as_ptr().add(offset);
        let w_ptr = blk_packed.as_ptr().add(offset * 32);

        for k in 0..chunk_len {
            let lut_vec = vld1q_s8(lut_ptr.add(k) as *const i8);
            let w0 = vld1q_u8(w_ptr.add(k * 32));
            let w1 = vld1q_u8(w_ptr.add(k * 32 + 16));

            let lo0 = vandq_u8(w0, mask_0f);
            let lo1 = vandq_u8(w1, mask_0f);
            let hi0 = vshrq_n_u8(w0, 4);
            let hi1 = vshrq_n_u8(w1, 4);

            let p0 = vqtbl1q_s8(lut_vec, lo0);
            let p1 = vqtbl1q_s8(lut_vec, lo1);
            let p2 = vqtbl1q_s8(lut_vec, hi0);
            let p3 = vqtbl1q_s8(lut_vec, hi1);

            acc[0] = vaddw_s8(acc[0], vget_low_s8(p0));
            acc[1] = vaddw_high_s8(acc[1], p0);
            acc[2] = vaddw_s8(acc[2], vget_low_s8(p1));
            acc[3] = vaddw_high_s8(acc[3], p1);
            acc[4] = vaddw_s8(acc[4], vget_low_s8(p2));
            acc[5] = vaddw_high_s8(acc[5], p2);
            acc[6] = vaddw_s8(acc[6], vget_low_s8(p3));
            acc[7] = vaddw_high_s8(acc[7], p3);
        }

        for j in 0..8 {
            sum[j * 2] = vaddw_s16(sum[j * 2], vget_low_s16(acc[j]));
            sum[j * 2 + 1] = vaddw_high_s16(sum[j * 2 + 1], acc[j]);
        }

        offset += chunk_len;
    }

    let out_ptr = acc_out.as_mut_ptr();
    for j in 0..16 {
        vst1q_s32(out_ptr.add(j * 4), sum[j]);
    }
}
