//! Zero-DRAM L1-tiled fused FFN kernel (`RMSNorm -> BitMat158 -> SiLU -> BitMat158`).

use crate::bitmat::{
    quantize_chunk_with_inv_scale, quantize_row_to_kpair_luts, tmac_rows_supported, BitMat158,
};
use crate::error::MatrixError;
use crate::{checked_numel, validate_matmul_dims};

/// Epsilon used in RMSNorm denominator stability.
pub const RMS_NORM_EPS: f32 = 1e-5;

/// Stack K-pair buffer capacity for zero-heap-allocation `forward_tmac_simd`.
const STACK_X_PAIRS: usize = 1024;

/// Zero-DRAM L1-tiled fused FFN kernel: `RMSNorm(x) -> w1 -> SiLU -> w2`.
#[derive(Debug, Clone, PartialEq)]
pub struct FusedFfnKernel {
    /// Model embedding dimension (`D`).
    pub dim: usize,
    /// FFN hidden dimension (`H`).
    pub hidden: usize,
    /// L1 tile width along the `hidden` dimension.
    pub tile_size: usize,
    /// Up-projection ternary weights `[dim, hidden]`.
    pub w1: BitMat158,
    /// Down-projection ternary weights `[hidden, dim]`.
    pub w2: BitMat158,
}

impl FusedFfnKernel {
    /// Constructs a `FusedFfnKernel` after validating weight shapes and `tile_size > 0`.
    pub fn new(
        dim: usize,
        hidden: usize,
        tile_size: usize,
        w1: BitMat158,
        w2: BitMat158,
    ) -> Result<Self, MatrixError> {
        let kernel = Self {
            dim,
            hidden,
            tile_size,
            w1,
            w2,
        };
        kernel.validate_shapes()?;
        Ok(kernel)
    }

    /// Executes fused `RMSNorm -> BitMat158(w1) -> SiLU -> BitMat158(w2)` using only
    /// `tile_scratch` (`len >= batch * dim + tile_size`) with zero heap allocations.
    pub fn forward(
        &self,
        x: &[f32],
        batch: usize,
        tile_scratch: &mut [f32],
        out: &mut [f32],
    ) -> Result<(), MatrixError> {
        self.validate_forward_inputs(x, batch, tile_scratch, out)?;

        out.fill(0.0);
        if batch == 0 || self.dim == 0 || self.hidden == 0 {
            return Ok(());
        }

        let norm_len = batch * self.dim;
        let (norm_buf, rest) = tile_scratch.split_at_mut(norm_len);
        let tile_buf = &mut rest[..self.tile_size];

        if self.tile_size <= 64 {
            const B_BLK: usize = 8;
            let mut tile_blk = [[0.0_f32; 64]; B_BLK];
            let mut b0 = 0usize;
            while b0 < batch {
                let b1 = (b0 + B_BLK).min(batch);
                let b_len = b1 - b0;

                for bi in 0..b_len {
                    let b = b0 + bi;
                    let x_row = &x[b * self.dim..(b + 1) * self.dim];
                    let x_norm = &mut norm_buf[b * self.dim..(b + 1) * self.dim];
                    rms_norm_row(x_row, x_norm);
                }

                let mut x_rows: [&[f32]; B_BLK] = [&[]; B_BLK];
                for (bi, slot) in x_rows[..b_len].iter_mut().enumerate() {
                    let start = (b0 + bi) * self.dim;
                    *slot = &norm_buf[start..start + self.dim];
                }

                let out_blk = &mut out[b0 * self.dim..b1 * self.dim];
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
                    .zip(out_blk.chunks_exact_mut(self.dim))
                {
                    *slot = row;
                }

                let mut k0 = 0usize;
                while k0 < self.hidden {
                    let k1 = (k0 + self.tile_size).min(self.hidden);
                    let t_len = k1 - k0;

                    let [t0, t1, t2, t3, t4, t5, t6, t7] = &mut tile_blk;
                    let mut tile_rows: [&mut [f32]; B_BLK] = [
                        &mut t0[..t_len],
                        &mut t1[..t_len],
                        &mut t2[..t_len],
                        &mut t3[..t_len],
                        &mut t4[..t_len],
                        &mut t5[..t_len],
                        &mut t6[..t_len],
                        &mut t7[..t_len],
                    ];
                    for row in tile_rows[..b_len].iter_mut() {
                        row.fill(0.0);
                    }

                    if self.w1.scale != 0.0 {
                        self.w1.add_block_range_unscaled(
                            0,
                            self.dim,
                            k0,
                            k1,
                            &x_rows[..b_len],
                            &mut tile_rows[..b_len],
                        );
                    }

                    for row in tile_rows[..b_len].iter_mut() {
                        for v in row.iter_mut() {
                            *v = silu(*v * self.w1.scale);
                        }
                    }

                    if self.w2.scale != 0.0 {
                        let mut h_rows: [&[f32]; B_BLK] = [&[]; B_BLK];
                        for bi in 0..b_len {
                            h_rows[bi] = &tile_rows[bi][..t_len];
                        }
                        self.w2.add_block_range_unscaled(
                            k0,
                            k1,
                            0,
                            self.dim,
                            &h_rows[..b_len],
                            &mut out_rows[..b_len],
                        );
                    }

                    k0 = k1;
                }

                for row in out_rows[..b_len].iter_mut() {
                    for out_elem in row.iter_mut() {
                        *out_elem *= self.w2.scale;
                    }
                }

                b0 = b1;
            }
        } else {
            for b in 0..batch {
                let x_row = &x[b * self.dim..(b + 1) * self.dim];
                let x_norm = &mut norm_buf[b * self.dim..(b + 1) * self.dim];
                rms_norm_row(x_row, x_norm);

                let out_row = &mut out[b * self.dim..(b + 1) * self.dim];
                let x_slice: [&[f32]; 1] = [x_norm];
                let mut k0 = 0usize;
                while k0 < self.hidden {
                    let k1 = (k0 + self.tile_size).min(self.hidden);
                    let t_len = k1 - k0;

                    tile_buf[..t_len].fill(0.0);
                    if self.w1.scale != 0.0 {
                        let mut tile_slice: [&mut [f32]; 1] = [&mut tile_buf[..t_len]];
                        self.w1.add_block_range_unscaled(
                            0,
                            self.dim,
                            k0,
                            k1,
                            &x_slice,
                            &mut tile_slice,
                        );
                    }

                    for v in tile_buf[..t_len].iter_mut() {
                        *v = silu(*v * self.w1.scale);
                    }

                    if self.w2.scale != 0.0 {
                        let h_slice: [&[f32]; 1] = [&tile_buf[..t_len]];
                        let mut out_slice: [&mut [f32]; 1] = [out_row];
                        self.w2.add_block_range_unscaled(
                            k0,
                            k1,
                            0,
                            self.dim,
                            &h_slice,
                            &mut out_slice,
                        );
                    }

                    k0 = k1;
                }

                for out_elem in out_row.iter_mut() {
                    *out_elem *= self.w2.scale;
                }
            }
        }

        Ok(())
    }

    /// Executes L1-tiled `RMSNorm -> BitMat158 T-MAC SIMD (w1) -> SiLU -> BitMat158 T-MAC SIMD (w2)`
    /// with **zero heap allocations**, using `tile_scratch` (`len >= batch * dim + tile_size`)
    /// and fixed-size stack L1 tile/LUT buffers.
    pub fn forward_tmac_simd(
        &self,
        x: &[f32],
        batch: usize,
        tile_scratch: &mut [f32],
        out: &mut [f32],
    ) -> Result<(), MatrixError> {
        self.validate_forward_inputs(x, batch, tile_scratch, out)?;

        out.fill(0.0);
        if batch == 0 || self.dim == 0 || self.hidden == 0 {
            return Ok(());
        }

        if self.w1.scale == 0.0 || self.w2.scale == 0.0 {
            return Ok(());
        }
        if !tmac_rows_supported(self.dim) {
            return Err(MatrixError::DimensionMismatch {
                expected: "dim within the i32 T-MAC accumulator bound".to_string(),
                found: self.dim.to_string(),
            });
        }

        let row_pairs_x = self.dim.div_ceil(2);
        let eff_tile = self.tile_size.min(64);
        let num_dim_blocks = self.dim.div_ceil(64);

        let mut x_luts = [[0i8; 16]; STACK_X_PAIRS];
        let mut tile_i32 = [0i32; 64];
        let mut tile_f32 = [0.0_f32; 64];
        let mut tile_luts = [[0i8; 16]; 33];
        let mut out_blk_i32 = [0i32; 64];

        for b in 0..batch {
            let x_row = &x[b * self.dim..(b + 1) * self.dim];
            let out_row = &mut out[b * self.dim..(b + 1) * self.dim];

            // NaN/Inf rows cannot go through the 7-bit activation quantizer (NaN would silently
            // become 0); run them through the exact f32 path so they propagate as in `forward`.
            if x_row.iter().any(|v| !v.is_finite()) {
                self.forward(
                    x_row,
                    1,
                    &mut tile_scratch[..self.dim + self.tile_size],
                    out_row,
                )?;
                continue;
            }

            let x_norm = &mut tile_scratch[b * self.dim..(b + 1) * self.dim];
            rms_norm_row(x_row, x_norm);

            let absmax = x_norm.iter().fold(0.0_f32, |m, &v| m.max(v.abs()));
            let x_scale = absmax / 63.0;
            if absmax == 0.0 || x_scale == 0.0 {
                continue;
            }
            let inv_x_scale = 1.0 / x_scale;

            if row_pairs_x <= STACK_X_PAIRS {
                quantize_chunk_with_inv_scale(
                    x_norm,
                    0,
                    self.dim,
                    x_scale,
                    inv_x_scale,
                    &mut x_luts[..row_pairs_x],
                );
            }

            let w1_dequant = x_scale * self.w1.scale;

            let mut k0 = 0usize;
            while k0 < self.hidden {
                let k1 = (k0 + eff_tile).min(self.hidden);
                let t_len = k1 - k0;

                if row_pairs_x <= STACK_X_PAIRS {
                    self.w1.tmac_col_range_full_rows(
                        &x_luts[..row_pairs_x],
                        k0,
                        k1,
                        &mut tile_i32[..t_len],
                    );
                } else {
                    tile_i32[..t_len].fill(0);
                    let mut g0 = 0usize;
                    while g0 < row_pairs_x {
                        let g1 = (g0 + STACK_X_PAIRS).min(row_pairs_x);
                        let g_len = g1 - g0;
                        let r0 = g0 * 2;
                        let r1 = (g1 * 2).min(self.dim);
                        quantize_chunk_with_inv_scale(
                            x_norm,
                            r0,
                            r1,
                            x_scale,
                            inv_x_scale,
                            &mut x_luts[..g_len],
                        );

                        let blk_start = k0 >> 6;
                        let blk_end = k1.div_ceil(64);
                        for blk in blk_start..blk_end {
                            let blk_col_start = blk * 64;
                            let blk_cols = (self.hidden - blk_col_start).min(64);
                            let mut blk_tmp = [0i32; 64];
                            self.w1.tmac_pair_range_block(
                                g0,
                                &x_luts[..g_len],
                                blk,
                                &mut blk_tmp[..blk_cols],
                            );
                            let c_lo = k0.max(blk_col_start) - blk_col_start;
                            let c_hi = k1.min(blk_col_start + blk_cols) - blk_col_start;
                            let out_off = (blk_col_start + c_lo) - k0;
                            for (idx, c) in (c_lo..c_hi).enumerate() {
                                tile_i32[out_off + idx] += blk_tmp[c];
                            }
                        }

                        g0 = g1;
                    }
                }

                for t in 0..t_len {
                    tile_f32[t] = silu((tile_i32[t] as f32) * w1_dequant);
                }

                let g_start = k0 >> 1;
                let g_end = k1.div_ceil(2);
                let g_len = g_end - g_start;
                let tile_scale =
                    quantize_row_to_kpair_luts(&tile_f32[..t_len], k0, k1, &mut tile_luts[..g_len]);

                if tile_scale != 0.0 {
                    let w2_dequant = tile_scale * self.w2.scale;
                    for blk in 0..num_dim_blocks {
                        let col_start = blk * 64;
                        let blk_cols = (self.dim - col_start).min(64);
                        self.w2.tmac_pair_range_block(
                            g_start,
                            &tile_luts[..g_len],
                            blk,
                            &mut out_blk_i32[..blk_cols],
                        );
                        let dst = &mut out_row[col_start..col_start + blk_cols];
                        for (d, &acc) in dst.iter_mut().zip(out_blk_i32[..blk_cols].iter()) {
                            *d += (acc as f32) * w2_dequant;
                        }
                    }
                }

                k0 = k1;
            }
        }

        Ok(())
    }

    fn validate_forward_inputs(
        &self,
        x: &[f32],
        batch: usize,
        tile_scratch: &[f32],
        out: &[f32],
    ) -> Result<(), MatrixError> {
        self.validate_shapes()?;
        validate_matmul_dims(batch, self.dim, self.dim, x.len(), out.len())?;

        let norm_len = checked_numel(batch, self.dim)?;
        let required_scratch =
            norm_len
                .checked_add(self.tile_size)
                .ok_or_else(|| MatrixError::DimensionMismatch {
                    expected: "non-overflowing tile_scratch size".to_string(),
                    found: format!("{norm_len} + {}", self.tile_size),
                })?;

        if tile_scratch.len() < required_scratch {
            return Err(MatrixError::DimensionMismatch {
                expected: format!(
                    "tile_scratch.len() >= {required_scratch} ({batch}*{} + {})",
                    self.dim, self.tile_size
                ),
                found: tile_scratch.len().to_string(),
            });
        }
        Ok(())
    }

    fn validate_shapes(&self) -> Result<(), MatrixError> {
        if self.tile_size == 0 {
            return Err(MatrixError::DimensionMismatch {
                expected: "tile_size > 0".to_string(),
                found: "0".to_string(),
            });
        }
        if self.w1.rows != self.dim || self.w1.cols != self.hidden {
            return Err(MatrixError::DimensionMismatch {
                expected: format!("w1 shape {}x{}", self.dim, self.hidden),
                found: format!("{}x{}", self.w1.rows, self.w1.cols),
            });
        }
        if self.w2.rows != self.hidden || self.w2.cols != self.dim {
            return Err(MatrixError::DimensionMismatch {
                expected: format!("w2 shape {}x{}", self.hidden, self.dim),
                found: format!("{}x{}", self.w2.rows, self.w2.cols),
            });
        }
        self.w1.validate()?;
        self.w2.validate()?;
        Ok(())
    }
}

/// Computes `RMSNorm` on a single vector `x` into `out` with `RMS_NORM_EPS`.
#[inline]
pub fn rms_norm_row(x: &[f32], out: &mut [f32]) {
    debug_assert_eq!(x.len(), out.len());
    if x.is_empty() {
        return;
    }
    // Accumulate in f64: squares of large f32 values overflow f32 (-> inv_rms == 0, output 0).
    let sum_sq: f64 = x.iter().map(|&v| (v as f64) * (v as f64)).sum();
    let inv_rms = (1.0 / ((sum_sq / x.len() as f64) + RMS_NORM_EPS as f64).sqrt()) as f32;
    for (o, &v) in out.iter_mut().zip(x.iter()) {
        *o = v * inv_rms;
    }
}

/// Computes the SiLU activation `x * sigmoid(x) = x / (1 + exp(-x))`.
#[inline]
pub fn silu(x: f32) -> f32 {
    x / (1.0 + (-x).exp())
}
