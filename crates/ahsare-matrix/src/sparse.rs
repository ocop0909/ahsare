//! Zero-skipping CSR structured sparse (`2:4` and thresholded) matrix engine.

use crate::error::MatrixError;
use crate::{checked_numel, validate_matmul_dims};

/// Compressed Sparse Row (CSR) matrix supporting 2:4 structured sparsity and activation zero-skipping.
#[derive(Debug, Clone, PartialEq)]
pub struct SparseZeroSkipMat {
    /// Number of rows (`M`).
    pub rows: usize,
    /// Number of columns (`N`).
    pub cols: usize,
    /// CSR row pointer array of length `rows + 1`.
    pub row_ptr: Vec<usize>,
    /// Column indices of non-zero entries.
    pub col_idx: Vec<u16>,
    /// Non-zero `f32` values aligned with `col_idx`.
    pub values: Vec<f32>,
}

impl SparseZeroSkipMat {
    /// Builds a 2:4 structured sparse matrix from row-major `weights[rows, cols]`.
    ///
    /// In every 4-element chunk along each row, retains only the top-2 magnitudes (and drops any
    /// exact zeros), guaranteeing `>= 50%` sparsity when `cols` is a multiple of 4.
    pub fn from_2_4_structured(
        weights: &[f32],
        rows: usize,
        cols: usize,
    ) -> Result<Self, MatrixError> {
        validate_sparse_inputs(weights, rows, cols)?;

        let mut row_ptr = Vec::with_capacity(rows + 1);
        let mut col_idx = Vec::with_capacity((rows * cols) / 2);
        let mut values = Vec::with_capacity((rows * cols) / 2);
        row_ptr.push(0);

        for r in 0..rows {
            let row = &weights[r * cols..(r + 1) * cols];
            let mut c0 = 0;
            while c0 < cols {
                let c1 = (c0 + 4).min(cols);
                let chunk = &row[c0..c1];
                let chunk_len = chunk.len();

                let mut ranked = [(0.0_f32, 0usize); 4];
                for (i, &w) in chunk.iter().enumerate() {
                    ranked[i] = (w.abs(), i);
                }
                ranked[..chunk_len].sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));

                let mut keep = [false; 4];
                let keep_count = chunk_len.min(2);
                for &(abs_v, idx) in &ranked[..keep_count] {
                    if abs_v != 0.0 {
                        keep[idx] = true;
                    }
                }

                for (i, &w) in chunk.iter().enumerate() {
                    if keep[i] {
                        col_idx.push((c0 + i) as u16);
                        values.push(w);
                    }
                }
                c0 += 4;
            }
            row_ptr.push(values.len());
        }

        Ok(Self {
            rows,
            cols,
            row_ptr,
            col_idx,
            values,
        })
    }

    /// Builds a CSR sparse matrix by pruning entries with `|w| <= eps` (and exact zeros).
    pub fn from_threshold(
        weights: &[f32],
        rows: usize,
        cols: usize,
        eps: f32,
    ) -> Result<Self, MatrixError> {
        validate_sparse_inputs(weights, rows, cols)?;

        let mut row_ptr = Vec::with_capacity(rows + 1);
        let mut col_idx = Vec::new();
        let mut values = Vec::new();
        row_ptr.push(0);

        for r in 0..rows {
            let row = &weights[r * cols..(r + 1) * cols];
            for (c, &w) in row.iter().enumerate() {
                // A NaN weight is kept (and propagates), consistent with the 2:4 builder.
                if w != 0.0 && (w.is_nan() || w.abs() > eps) {
                    col_idx.push(c as u16);
                    values.push(w);
                }
            }
            row_ptr.push(values.len());
        }

        Ok(Self {
            rows,
            cols,
            row_ptr,
            col_idx,
            values,
        })
    }

    /// Returns total CSR storage footprint in bytes (`row_ptr + col_idx + values`).
    pub fn memory_bytes(&self) -> usize {
        self.row_ptr.len() * std::mem::size_of::<usize>()
            + self.col_idx.len() * std::mem::size_of::<u16>()
            + self.values.len() * std::mem::size_of::<f32>()
    }

    /// Returns the fraction of pruned/zero entries in `[0.0, 1.0]`.
    pub fn sparsity_ratio(&self) -> f32 {
        let total = self.rows.saturating_mul(self.cols);
        if total == 0 {
            return 0.0;
        }
        total.saturating_sub(self.values.len()) as f32 / total as f32
    }

    /// Computes `out[batch, cols] = x[batch, rows] * self[rows, cols]`, skipping both zero
    /// weights (via CSR) and `x == 0.0` activations.
    pub fn matmul_zero_skip(
        &self,
        x: &[f32],
        batch: usize,
        out: &mut [f32],
    ) -> Result<(), MatrixError> {
        self.validate_structure()?;
        validate_matmul_dims(batch, self.rows, self.cols, x.len(), out.len())?;
        out.fill(0.0);

        for b in 0..batch {
            let x_row = &x[b * self.rows..(b + 1) * self.rows];
            let out_row = &mut out[b * self.cols..(b + 1) * self.cols];
            for (r, &xv) in x_row.iter().enumerate() {
                if xv == 0.0 {
                    continue;
                }
                let start = self.row_ptr[r];
                let end = self.row_ptr[r + 1];
                for idx in start..end {
                    let c = self.col_idx[idx] as usize;
                    out_row[c] += xv * self.values[idx];
                }
            }
        }
        Ok(())
    }
}

impl SparseZeroSkipMat {
    /// Verifies the CSR invariants of the public fields (`row_ptr` shape and monotonicity,
    /// `col_idx`/`values` lengths, every column index `< cols`).
    fn validate_structure(&self) -> Result<(), MatrixError> {
        let bad = |what: String| MatrixError::DimensionMismatch {
            expected: format!("valid CSR for {}x{}", self.rows, self.cols),
            found: what,
        };
        if self.row_ptr.len() != self.rows.saturating_add(1) {
            return Err(bad(format!("row_ptr.len() == {}", self.row_ptr.len())));
        }
        if self.col_idx.len() != self.values.len() {
            return Err(bad(format!(
                "col_idx.len() == {} but values.len() == {}",
                self.col_idx.len(),
                self.values.len()
            )));
        }
        if self.row_ptr[0] != 0
            || self.row_ptr.windows(2).any(|w| w[0] > w[1])
            || self.row_ptr[self.rows] != self.values.len()
        {
            return Err(bad(
                "row_ptr not monotone from 0 to values.len()".to_string()
            ));
        }
        if let Some(&c) = self.col_idx.iter().find(|&&c| c as usize >= self.cols) {
            return Err(bad(format!("column index {c}")));
        }
        Ok(())
    }
}

fn validate_sparse_inputs(weights: &[f32], rows: usize, cols: usize) -> Result<(), MatrixError> {
    let total = checked_numel(rows, cols)?;
    if weights.len() != total {
        return Err(MatrixError::DimensionMismatch {
            expected: format!("{total} ({rows}x{cols})"),
            found: weights.len().to_string(),
        });
    }
    if cols > u16::MAX as usize + 1 {
        return Err(MatrixError::DimensionMismatch {
            expected: format!("cols <= {}", u16::MAX as usize + 1),
            found: cols.to_string(),
        });
    }
    Ok(())
}
