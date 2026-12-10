//! Factorized low-rank (`U · V`) matrix engine with zero-allocation inference.

use crate::error::MatrixError;
use crate::{checked_numel, next_prng_f32, validate_matmul_dims};

/// Low-rank factorized matrix `W = U · V`, where `U` is `[rows, rank]` and `V` is `[rank, cols]`.
#[derive(Debug, Clone, PartialEq)]
pub struct LowRankMat {
    /// Number of rows (`M`).
    pub rows: usize,
    /// Number of columns (`N`).
    pub cols: usize,
    /// Factorization inner rank (`r`).
    pub rank: usize,
    /// Left factor `U` in row-major `[rows, rank]`.
    pub u: Vec<f32>,
    /// Right factor `V` in row-major `[rank, cols]`.
    pub v: Vec<f32>,
}

impl LowRankMat {
    /// Constructs a `LowRankMat` from explicit `u` (`[rows, rank]`) and `v` (`[rank, cols]`) buffers.
    pub fn new(
        rows: usize,
        cols: usize,
        rank: usize,
        u: Vec<f32>,
        v: Vec<f32>,
    ) -> Result<Self, MatrixError> {
        validate_rank(rows, cols, rank)?;
        let expected_u = checked_numel(rows, rank)?;
        if u.len() != expected_u {
            return Err(MatrixError::DimensionMismatch {
                expected: format!("{expected_u} (U: {rows}x{rank})"),
                found: u.len().to_string(),
            });
        }
        let expected_v = checked_numel(rank, cols)?;
        if v.len() != expected_v {
            return Err(MatrixError::DimensionMismatch {
                expected: format!("{expected_v} (V: {rank}x{cols})"),
                found: v.len().to_string(),
            });
        }
        Ok(Self {
            rows,
            cols,
            rank,
            u,
            v,
        })
    }

    /// Deterministically initializes `U[rows, rank]` and `V[rank, cols]` from `seed`.
    pub fn deterministic_init(
        rows: usize,
        cols: usize,
        rank: usize,
        seed: u64,
    ) -> Result<Self, MatrixError> {
        validate_rank(rows, cols, rank)?;
        let u_len = checked_numel(rows, rank)?;
        let v_len = checked_numel(rank, cols)?;

        let mut state = seed ^ 0xA24B_AED4_963E_E407;
        let scale = 1.0 / (rank as f32).sqrt();

        let mut u = Vec::with_capacity(u_len);
        for _ in 0..u_len {
            u.push(next_prng_f32(&mut state) * scale);
        }
        let mut v = Vec::with_capacity(v_len);
        for _ in 0..v_len {
            v.push(next_prng_f32(&mut state) * scale);
        }

        Ok(Self {
            rows,
            cols,
            rank,
            u,
            v,
        })
    }

    /// Returns factor storage footprint in bytes (`(u.len() + v.len()) * 4`).
    pub fn memory_bytes(&self) -> usize {
        (self.u.len() + self.v.len()) * std::mem::size_of::<f32>()
    }

    /// Computes `out[batch, cols] = (x[batch, rows] * U[rows, rank]) * V[rank, cols]`
    /// using caller-provided `scratch` (`len >= batch * rank`) with zero heap allocations.
    pub fn matmul_factorized(
        &self,
        x: &[f32],
        batch: usize,
        scratch: &mut [f32],
        out: &mut [f32],
    ) -> Result<(), MatrixError> {
        validate_matmul_dims(batch, self.rows, self.cols, x.len(), out.len())?;
        let needed_scratch = checked_numel(batch, self.rank)?;
        if scratch.len() < needed_scratch {
            return Err(MatrixError::DimensionMismatch {
                expected: format!("scratch.len() >= {needed_scratch} ({batch}x{})", self.rank),
                found: scratch.len().to_string(),
            });
        }

        let scr = &mut scratch[..needed_scratch];
        scr.fill(0.0);
        out.fill(0.0);

        for b in 0..batch {
            let x_row = &x[b * self.rows..(b + 1) * self.rows];
            let s_row = &mut scr[b * self.rank..(b + 1) * self.rank];
            for (k, &xv) in x_row.iter().enumerate() {
                if xv == 0.0 {
                    continue;
                }
                let u_row = &self.u[k * self.rank..(k + 1) * self.rank];
                for (s, &u_val) in s_row.iter_mut().zip(u_row.iter()) {
                    *s += xv * u_val;
                }
            }

            let out_row = &mut out[b * self.cols..(b + 1) * self.cols];
            for (r, &sv) in s_row.iter().enumerate() {
                if sv == 0.0 {
                    continue;
                }
                let v_row = &self.v[r * self.cols..(r + 1) * self.cols];
                for (o, &v_val) in out_row.iter_mut().zip(v_row.iter()) {
                    *o += sv * v_val;
                }
            }
        }
        Ok(())
    }
}

fn validate_rank(rows: usize, cols: usize, rank: usize) -> Result<(), MatrixError> {
    if rank == 0 || rank > rows.min(cols) {
        return Err(MatrixError::InvalidRank(rank));
    }
    Ok(())
}
