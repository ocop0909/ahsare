//! Baseline dense `f32` row-major matrix implementation.

use crate::error::MatrixError;
use crate::{checked_numel, next_prng_f32, validate_matmul_dims};

/// Dense row-major `f32` matrix of shape `[rows, cols]`.
#[derive(Debug, Clone, PartialEq)]
pub struct DenseMatF32 {
    /// Number of rows (`M`).
    pub rows: usize,
    /// Number of columns (`N`).
    pub cols: usize,
    /// Row-major `f32` storage of length `rows * cols`.
    pub data: Vec<f32>,
}

impl DenseMatF32 {
    /// Constructs a `DenseMatF32` after verifying `data.len() == rows * cols`.
    pub fn new(rows: usize, cols: usize, data: Vec<f32>) -> Result<Self, MatrixError> {
        let expected = checked_numel(rows, cols)?;
        if data.len() != expected {
            return Err(MatrixError::DimensionMismatch {
                expected: format!("{expected} ({rows}x{cols})"),
                found: data.len().to_string(),
            });
        }
        Ok(Self { rows, cols, data })
    }

    /// Deterministically initializes a `[rows, cols]` matrix from `seed` with values in `[-1.0, 1.0]`.
    pub fn deterministic_init(rows: usize, cols: usize, seed: u64) -> Self {
        let len = rows
            .checked_mul(cols)
            .expect("DenseMatF32::deterministic_init dimensions overflow usize");
        let mut state = seed ^ 0x9E37_79B9_7F4A_7C15;
        let mut data = Vec::with_capacity(len);
        for _ in 0..len {
            data.push(next_prng_f32(&mut state));
        }
        Self { rows, cols, data }
    }

    /// Fallible variant of [`DenseMatF32::deterministic_init`]: returns an error instead of
    /// panicking when `rows * cols` overflows or the buffer cannot be allocated.
    pub fn try_deterministic_init(
        rows: usize,
        cols: usize,
        seed: u64,
    ) -> Result<Self, MatrixError> {
        let len = checked_numel(rows, cols)?;
        let mut data: Vec<f32> = Vec::new();
        data.try_reserve_exact(len)
            .map_err(|_| MatrixError::DimensionMismatch {
                expected: "allocatable matrix buffer".to_string(),
                found: format!("{rows}x{cols}"),
            })?;
        let mut state = seed ^ 0x9E37_79B9_7F4A_7C15;
        for _ in 0..len {
            data.push(next_prng_f32(&mut state));
        }
        Ok(Self { rows, cols, data })
    }

    /// Returns the weight buffer size in bytes (`data.len() * 4`).
    pub fn memory_bytes(&self) -> usize {
        self.data.len() * std::mem::size_of::<f32>()
    }

    /// Computes `out[batch, cols] = x[batch, rows] * self[rows, cols]`.
    pub fn matmul(&self, x: &[f32], batch: usize, out: &mut [f32]) -> Result<(), MatrixError> {
        let expected = checked_numel(self.rows, self.cols)?;
        if self.data.len() != expected {
            return Err(MatrixError::DimensionMismatch {
                expected: format!("data.len() == {expected} ({}x{})", self.rows, self.cols),
                found: self.data.len().to_string(),
            });
        }
        validate_matmul_dims(batch, self.rows, self.cols, x.len(), out.len())?;
        out.fill(0.0);

        for b in 0..batch {
            let x_row = &x[b * self.rows..(b + 1) * self.rows];
            let out_row = &mut out[b * self.cols..(b + 1) * self.cols];
            for (k, &xv) in x_row.iter().enumerate() {
                if xv == 0.0 {
                    continue;
                }
                let w_row = &self.data[k * self.cols..(k + 1) * self.cols];
                for (o, &w) in out_row.iter_mut().zip(w_row.iter()) {
                    *o += xv * w;
                }
            }
        }
        Ok(())
    }
}
