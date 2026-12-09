//! 2D tensor operations and reverse-mode automatic differentiation.

use crate::MlirError;

/// Row-major 2D floating-point tensor (`rows x cols`).
#[derive(Clone, PartialEq, Debug)]
pub struct Tensor2D {
    /// Number of rows.
    pub rows: usize,
    /// Number of columns.
    pub cols: usize,
    /// Row-major element storage of length `rows * cols`.
    pub data: Vec<f64>,
}

impl Tensor2D {
    /// Constructs a validated `rows x cols` tensor from row-major `data`.
    pub fn new(rows: usize, cols: usize, data: Vec<f64>) -> Result<Self, MlirError> {
        let expected_len = rows.checked_mul(cols).ok_or_else(|| MlirError::ShapeMismatch {
            expected: "non-overflowing tensor dimensions".to_string(),
            found: format!("{rows}x{cols}"),
        })?;

        if data.len() != expected_len {
            return Err(MlirError::ShapeMismatch {
                expected: format!("{rows}x{cols} ({expected_len} elements)"),
                found: format!("{} elements", data.len()),
            });
        }

        Ok(Self { rows, cols, data })
    }

    /// Creates a `rows x cols` tensor filled with `0.0`.
    pub fn zeros(rows: usize, cols: usize) -> Self {
        Self {
            rows,
            cols,
            data: vec![0.0; rows * cols],
        }
    }

    /// Computes matrix multiplication `self @ rhs` for `(M x K) @ (K x N) -> (M x N)`.
    pub fn matmul(&self, rhs: &Tensor2D) -> Result<Tensor2D, MlirError> {
        if self.cols != rhs.rows {
            return Err(MlirError::ShapeMismatch {
                expected: format!("rhs rows == {} (for lhs {}x{})", self.cols, self.rows, self.cols),
                found: format!("rhs {}x{}", rhs.rows, rhs.cols),
            });
        }

        let mut out = vec![0.0; self.rows * rhs.cols];
        for i in 0..self.rows {
            let lhs_row = i * self.cols;
            let out_row = i * rhs.cols;
            for k in 0..self.cols {
                let a = self.data[lhs_row + k];
                let rhs_row = k * rhs.cols;
                for j in 0..rhs.cols {
                    out[out_row + j] += a * rhs.data[rhs_row + j];
                }
            }
        }

        Ok(Tensor2D {
            rows: self.rows,
            cols: rhs.cols,
            data: out,
        })
    }

    /// Applies element-wise ReLU (`max(0.0, x)`).
    pub fn relu(&self) -> Tensor2D {
        let data = self
            .data
            .iter()
            .map(|&x| if x > 0.0 { x } else { 0.0 })
            .collect();
        Tensor2D {
            rows: self.rows,
            cols: self.cols,
            data,
        }
    }

    fn transpose(&self) -> Tensor2D {
        let mut out = vec![0.0; self.rows * self.cols];
        for i in 0..self.rows {
            for j in 0..self.cols {
                out[j * self.rows + i] = self.data[i * self.cols + j];
            }
        }
        Tensor2D {
            rows: self.cols,
            cols: self.rows,
            data: out,
        }
    }
}

/// Output of reverse-mode automatic differentiation for a linear-ReLU MSE layer.
#[derive(Clone, PartialEq, Debug)]
pub struct AutodiffResult {
    /// Mean squared error scalar loss.
    pub loss: f64,
    /// Analytical gradient `dL/dW` with the same shape as `weights`.
    pub grad_weights: Tensor2D,
}

/// Computes forward pass and exact reverse-mode analytical gradient `dL/dW` for:
/// `z = inputs @ weights`, `pred = relu(z)`, `loss = mean((pred - targets)^2)`.
pub fn autodiff_mse_linear(
    inputs: &Tensor2D,
    weights: &Tensor2D,
    targets: &Tensor2D,
) -> Result<AutodiffResult, MlirError> {
    let z = inputs.matmul(weights)?;
    if targets.rows != z.rows || targets.cols != z.cols {
        return Err(MlirError::ShapeMismatch {
            expected: format!("targets {}x{}", z.rows, z.cols),
            found: format!("targets {}x{}", targets.rows, targets.cols),
        });
    }

    let n_elems = z.data.len();
    if n_elems == 0 {
        return Err(MlirError::ShapeMismatch {
            expected: "non-empty tensor".to_string(),
            found: format!("{}x{} (0 elements)", z.rows, z.cols),
        });
    }

    let pred = z.relu();
    let inv_n = 1.0 / (n_elems as f64);
    let scale = 2.0 * inv_n;

    let mut sq_err_sum = 0.0;
    let mut dl_dz_data = Vec::with_capacity(n_elems);
    for ((&p, &t), &z_val) in pred.data.iter().zip(targets.data.iter()).zip(z.data.iter()) {
        let diff = p - t;
        sq_err_sum += diff * diff;
        let relu_deriv = if z_val > 0.0 { 1.0 } else { 0.0 };
        dl_dz_data.push(scale * diff * relu_deriv);
    }

    let loss = sq_err_sum * inv_n;
    let dl_dz = Tensor2D::new(z.rows, z.cols, dl_dz_data)?;
    let grad_weights = inputs.transpose().matmul(&dl_dz)?;

    Ok(AutodiffResult { loss, grad_weights })
}
