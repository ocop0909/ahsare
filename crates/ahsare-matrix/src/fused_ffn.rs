//! Zero-DRAM L1-tiled fused FFN kernel (`RMSNorm -> BitMat158 -> SiLU -> BitMat158`).

use crate::bitmat::BitMat158;
use crate::error::MatrixError;
use crate::{checked_numel, validate_matmul_dims};

/// Epsilon used in RMSNorm denominator stability.
pub const RMS_NORM_EPS: f32 = 1e-5;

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

        out.fill(0.0);
        if batch == 0 || self.dim == 0 || self.hidden == 0 {
            return Ok(());
        }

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

                    let mut xb = [0u32; B_BLK];
                    for d in 0..self.dim {
                        for (bi, slot) in xb[..b_len].iter_mut().enumerate() {
                            *slot = norm_buf[(b0 + bi) * self.dim + d].to_bits();
                        }
                        self.w1.add_row_slice_block_unscaled(
                            d,
                            k0,
                            k1,
                            &xb[..b_len],
                            &mut tile_rows[..b_len],
                        );
                    }

                    for row in tile_rows[..b_len].iter_mut() {
                        for v in row.iter_mut() {
                            *v = silu(*v * self.w1.scale);
                        }
                    }

                    let mut hb = [0u32; B_BLK];
                    for t in 0..t_len {
                        let h = k0 + t;
                        for (bi, slot) in hb[..b_len].iter_mut().enumerate() {
                            *slot = tile_rows[bi][t].to_bits();
                        }
                        self.w2.add_row_slice_block_unscaled(
                            h,
                            0,
                            self.dim,
                            &hb[..b_len],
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
                let mut k0 = 0usize;
                while k0 < self.hidden {
                    let k1 = (k0 + self.tile_size).min(self.hidden);
                    let t_len = k1 - k0;

                    tile_buf[..t_len].fill(0.0);
                    for (d, &xv) in x_norm.iter().enumerate() {
                        self.w1.add_row_slice_unscaled(
                            d,
                            k0,
                            k1,
                            xv.to_bits(),
                            &mut tile_buf[..t_len],
                        );
                    }

                    for v in tile_buf[..t_len].iter_mut() {
                        *v = silu(*v * self.w1.scale);
                    }

                    for (t, &hv) in tile_buf[..t_len].iter().enumerate() {
                        self.w2.add_row_slice_unscaled(
                            k0 + t,
                            0,
                            self.dim,
                            hv.to_bits(),
                            out_row,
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
                found: format!("{}x{}", self.w2.rows, self.dim),
            });
        }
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
    let sum_sq: f32 = x.iter().map(|&v| v * v).sum();
    let inv_rms = 1.0 / ((sum_sq / x.len() as f32) + RMS_NORM_EPS).sqrt();
    for (o, &v) in out.iter_mut().zip(x.iter()) {
        *o = v * inv_rms;
    }
}

/// Computes the SiLU activation `x * sigmoid(x) = x / (1 + exp(-x))`.
#[inline]
pub fn silu(x: f32) -> f32 {
    x / (1.0 + (-x).exp())
}
