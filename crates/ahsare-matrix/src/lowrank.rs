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

    /// Factorizes an existing dense matrix `W[rows, cols]` (row-major) into its best
    /// rank-`rank` approximation `U · V` in the Frobenius norm.
    ///
    /// Uses a randomized range finder (oversampled by up to 8 directions, two power iterations
    /// with re-orthonormalization) followed by an exact eigen-decomposition of the small
    /// projected Gram matrix, all in `f64`. `seed` makes the sketch deterministic. For matrices
    /// whose singular values decay slowly (for example i.i.d. random weights) even the optimal
    /// truncation loses most of the energy; use [`Self::reconstruction_rel_error`] to see how much.
    pub fn from_dense_truncated(
        data: &[f32],
        rows: usize,
        cols: usize,
        rank: usize,
        seed: u64,
    ) -> Result<Self, MatrixError> {
        validate_rank(rows, cols, rank)?;
        let numel = checked_numel(rows, cols)?;
        if data.len() != numel {
            return Err(MatrixError::DimensionMismatch {
                expected: format!("{numel} ({rows}x{cols})"),
                found: data.len().to_string(),
            });
        }
        if let Some(idx) = data.iter().position(|v| !v.is_finite()) {
            return Err(MatrixError::NonFinite(format!(
                "dense weight at index {idx} is {}",
                data[idx]
            )));
        }

        let w: Vec<f64> = data.iter().map(|&v| f64::from(v)).collect();
        let sketch = (rank + 8).min(rows.min(cols));

        // Y = W * Omega, Omega[cols, sketch] with deterministic entries in [-1, 1).
        let mut state = seed ^ 0x5851_F42D_4C95_7F2D;
        let omega: Vec<f64> = (0..cols * sketch)
            .map(|_| f64::from(next_prng_f32(&mut state)))
            .collect();
        let mut q = mat_mul(&w, rows, cols, &omega, sketch);
        orthonormalize_columns(&mut q, rows, sketch);
        for _ in 0..2 {
            // Z = W^T * Q, then Q = orth(W * Z): sharpens the captured subspace.
            let mut z = mat_t_mul(&w, rows, cols, &q, sketch);
            orthonormalize_columns(&mut z, cols, sketch);
            q = mat_mul(&w, rows, cols, &z, sketch);
            orthonormalize_columns(&mut q, rows, sketch);
        }

        // B = Q^T * W is [sketch, cols]; its top `rank` left singular vectors come from the
        // eigenvectors of the small symmetric Gram matrix G = B * B^T.
        let b = mat_t_mul_left(&q, rows, sketch, &w, cols);
        let mut gram = vec![0.0_f64; sketch * sketch];
        for i in 0..sketch {
            for j in i..sketch {
                let dot: f64 = b[i * cols..(i + 1) * cols]
                    .iter()
                    .zip(&b[j * cols..(j + 1) * cols])
                    .map(|(x, y)| x * y)
                    .sum();
                gram[i * sketch + j] = dot;
                gram[j * sketch + i] = dot;
            }
        }
        let (eigenvalues, eigenvectors) = symmetric_eigen_jacobi(&mut gram, sketch);
        let mut order: Vec<usize> = (0..sketch).collect();
        order.sort_by(|&a, &b| eigenvalues[b].total_cmp(&eigenvalues[a]));

        // U = Q * E_r  ([rows, rank]),  V = E_r^T * B  ([rank, cols]).
        let mut u = vec![0.0_f32; rows * rank];
        let mut v = vec![0.0_f32; rank * cols];
        for (k, &col) in order.iter().take(rank).enumerate() {
            for r in 0..rows {
                let mut acc = 0.0_f64;
                for i in 0..sketch {
                    acc += q[r * sketch + i] * eigenvectors[i * sketch + col];
                }
                u[r * rank + k] = acc as f32;
            }
            for c in 0..cols {
                let mut acc = 0.0_f64;
                for i in 0..sketch {
                    acc += eigenvectors[i * sketch + col] * b[i * cols + c];
                }
                v[k * cols + c] = acc as f32;
            }
        }

        Ok(Self {
            rows,
            cols,
            rank,
            u,
            v,
        })
    }

    /// Relative Frobenius reconstruction error `||W - U·V||_F / ||W||_F` against the dense
    /// matrix `data[rows, cols]` this factorization is meant to approximate (`0.0` when both
    /// the matrix and the residual are zero).
    pub fn reconstruction_rel_error(&self, data: &[f32]) -> Result<f64, MatrixError> {
        let numel = checked_numel(self.rows, self.cols)?;
        if data.len() != numel {
            return Err(MatrixError::DimensionMismatch {
                expected: format!("{numel} ({}x{})", self.rows, self.cols),
                found: data.len().to_string(),
            });
        }
        let expected_u = checked_numel(self.rows, self.rank)?;
        let expected_v = checked_numel(self.rank, self.cols)?;
        if self.u.len() != expected_u || self.v.len() != expected_v {
            return Err(MatrixError::DimensionMismatch {
                expected: format!("u.len() == {expected_u} and v.len() == {expected_v}"),
                found: format!("u.len() == {}, v.len() == {}", self.u.len(), self.v.len()),
            });
        }

        let mut residual_sq = 0.0_f64;
        let mut reference_sq = 0.0_f64;
        let mut row_buf = vec![0.0_f64; self.cols];
        for r in 0..self.rows {
            row_buf.fill(0.0);
            for k in 0..self.rank {
                let u_val = f64::from(self.u[r * self.rank + k]);
                if u_val == 0.0 {
                    continue;
                }
                let v_row = &self.v[k * self.cols..(k + 1) * self.cols];
                for (acc, &v_val) in row_buf.iter_mut().zip(v_row) {
                    *acc += u_val * f64::from(v_val);
                }
            }
            let w_row = &data[r * self.cols..(r + 1) * self.cols];
            for (&approx, &exact) in row_buf.iter().zip(w_row) {
                let exact = f64::from(exact);
                residual_sq += (exact - approx) * (exact - approx);
                reference_sq += exact * exact;
            }
        }
        if reference_sq == 0.0 {
            return Ok(if residual_sq == 0.0 {
                0.0
            } else {
                f64::INFINITY
            });
        }
        Ok((residual_sq / reference_sq).sqrt())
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
        let expected_u = checked_numel(self.rows, self.rank)?;
        let expected_v = checked_numel(self.rank, self.cols)?;
        if self.u.len() != expected_u || self.v.len() != expected_v {
            return Err(MatrixError::DimensionMismatch {
                expected: format!(
                    "u.len() == {expected_u} and v.len() == {expected_v} (rank {})",
                    self.rank
                ),
                found: format!("u.len() == {}, v.len() == {}", self.u.len(), self.v.len()),
            });
        }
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

/// `out[rows, k] = w[rows, cols] * m[cols, k]` (all row-major).
fn mat_mul(w: &[f64], rows: usize, cols: usize, m: &[f64], k: usize) -> Vec<f64> {
    let mut out = vec![0.0_f64; rows * k];
    for r in 0..rows {
        let out_row = &mut out[r * k..(r + 1) * k];
        for (c, &w_val) in w[r * cols..(r + 1) * cols].iter().enumerate() {
            if w_val == 0.0 {
                continue;
            }
            for (o, &m_val) in out_row.iter_mut().zip(&m[c * k..(c + 1) * k]) {
                *o += w_val * m_val;
            }
        }
    }
    out
}

/// `out[cols, k] = w[rows, cols]^T * m[rows, k]` (all row-major).
fn mat_t_mul(w: &[f64], rows: usize, cols: usize, m: &[f64], k: usize) -> Vec<f64> {
    let mut out = vec![0.0_f64; cols * k];
    for r in 0..rows {
        let m_row = &m[r * k..(r + 1) * k];
        for (c, &w_val) in w[r * cols..(r + 1) * cols].iter().enumerate() {
            if w_val == 0.0 {
                continue;
            }
            for (o, &m_val) in out[c * k..(c + 1) * k].iter_mut().zip(m_row) {
                *o += w_val * m_val;
            }
        }
    }
    out
}

/// `out[k, cols] = q[rows, k]^T * w[rows, cols]` (all row-major).
fn mat_t_mul_left(q: &[f64], rows: usize, k: usize, w: &[f64], cols: usize) -> Vec<f64> {
    let mut out = vec![0.0_f64; k * cols];
    for r in 0..rows {
        let w_row = &w[r * cols..(r + 1) * cols];
        for (i, &q_val) in q[r * k..(r + 1) * k].iter().enumerate() {
            if q_val == 0.0 {
                continue;
            }
            for (o, &w_val) in out[i * cols..(i + 1) * cols].iter_mut().zip(w_row) {
                *o += q_val * w_val;
            }
        }
    }
    out
}

/// Orthonormalizes the `k` columns of `m[n, k]` in place (modified Gram-Schmidt, applied twice
/// for numerical orthogonality). A column that is linearly dependent on the previous ones is
/// zeroed, so `m * m^T` stays an orthogonal projector for rank-deficient input.
fn orthonormalize_columns(m: &mut [f64], n: usize, k: usize) {
    let scale = m.iter().fold(0.0_f64, |acc, v| acc.max(v.abs()));
    let tolerance = scale * (n as f64).sqrt() * 1e-12;
    for j in 0..k {
        for _ in 0..2 {
            for prev in 0..j {
                let mut dot = 0.0_f64;
                for r in 0..n {
                    dot += m[r * k + j] * m[r * k + prev];
                }
                for r in 0..n {
                    m[r * k + j] -= dot * m[r * k + prev];
                }
            }
        }
        let mut norm_sq = 0.0_f64;
        for r in 0..n {
            norm_sq += m[r * k + j] * m[r * k + j];
        }
        let norm = norm_sq.sqrt();
        if norm <= tolerance || norm == 0.0 {
            for r in 0..n {
                m[r * k + j] = 0.0;
            }
        } else {
            for r in 0..n {
                m[r * k + j] /= norm;
            }
        }
    }
}

/// Cyclic Jacobi eigen-decomposition of the symmetric matrix `a[n, n]` (overwritten).
/// Returns `(eigenvalues, eigenvectors)` with eigenvector `i` stored in column `i`.
fn symmetric_eigen_jacobi(a: &mut [f64], n: usize) -> (Vec<f64>, Vec<f64>) {
    let mut vecs = vec![0.0_f64; n * n];
    for i in 0..n {
        vecs[i * n + i] = 1.0;
    }
    let total: f64 = a.iter().map(|v| v * v).sum();
    let threshold = total * 1e-30;

    for _sweep in 0..64 {
        let mut off_diagonal = 0.0_f64;
        for p in 0..n {
            for q in (p + 1)..n {
                off_diagonal += a[p * n + q] * a[p * n + q];
            }
        }
        if off_diagonal <= threshold {
            break;
        }
        for p in 0..n {
            for q in (p + 1)..n {
                let apq = a[p * n + q];
                if apq == 0.0 {
                    continue;
                }
                let theta = (a[q * n + q] - a[p * n + p]) / (2.0 * apq);
                let t = theta.signum() / (theta.abs() + (theta * theta + 1.0).sqrt());
                let t = if theta == 0.0 { 1.0 } else { t };
                let c = 1.0 / (t * t + 1.0).sqrt();
                let s = t * c;
                for k in 0..n {
                    let akp = a[k * n + p];
                    let akq = a[k * n + q];
                    a[k * n + p] = c * akp - s * akq;
                    a[k * n + q] = s * akp + c * akq;
                }
                for k in 0..n {
                    let apk = a[p * n + k];
                    let aqk = a[q * n + k];
                    a[p * n + k] = c * apk - s * aqk;
                    a[q * n + k] = s * apk + c * aqk;
                }
                for k in 0..n {
                    let vkp = vecs[k * n + p];
                    let vkq = vecs[k * n + q];
                    vecs[k * n + p] = c * vkp - s * vkq;
                    vecs[k * n + q] = s * vkp + c * vkq;
                }
            }
        }
    }

    let eigenvalues = (0..n).map(|i| a[i * n + i]).collect();
    (eigenvalues, vecs)
}
