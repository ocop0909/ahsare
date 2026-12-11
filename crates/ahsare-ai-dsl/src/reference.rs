use crate::ir::{IrOp, TensorIr};
use crate::parser::Activation;
use crate::AiDslError;

/// Comprehensive numerical error and stability metrics comparing an actual
/// tensor output against a floating-point reference output.
#[derive(Debug, Clone, PartialEq)]
pub struct NumericalErrorMetrics {
    /// Mean absolute error.
    pub mae: f64,
    /// Mean squared error.
    pub mse: f64,
    /// Root mean squared error.
    pub rmse: f64,
    /// Maximum pointwise absolute error.
    pub max_abs_err: f64,
    /// Relative L2 error (`||actual - reference||_2 / ||reference||_2`).
    pub rel_l2_err: f64,
    /// Cosine similarity between flattened `actual` and `reference` vectors.
    pub cosine_sim: f64,
    /// Number of `NaN` elements in `actual`.
    pub nan_count: usize,
    /// Number of infinite (`±inf`) elements in `actual`.
    pub inf_count: usize,
}

/// Computes full numerical error metrics between `actual` and `reference` slices.
///
/// # Panics
/// Panics if `actual.len() != reference.len()`.
pub fn compute_error_metrics(actual: &[f32], reference: &[f32]) -> NumericalErrorMetrics {
    assert_eq!(
        actual.len(),
        reference.len(),
        "actual ({}) and reference ({}) slices must have equal length",
        actual.len(),
        reference.len()
    );

    let n = actual.len();
    if n == 0 {
        return NumericalErrorMetrics {
            mae: 0.0,
            mse: 0.0,
            rmse: 0.0,
            max_abs_err: 0.0,
            rel_l2_err: 0.0,
            cosine_sim: 1.0,
            nan_count: 0,
            inf_count: 0,
        };
    }

    let mut sum_abs = 0.0_f64;
    let mut sum_sq = 0.0_f64;
    let mut max_abs_err = 0.0_f64;
    let mut ref_sq = 0.0_f64;
    let mut act_sq = 0.0_f64;
    let mut dot = 0.0_f64;
    let mut nan_count = 0usize;
    let mut inf_count = 0usize;

    for (&a_f32, &r_f32) in actual.iter().zip(reference.iter()) {
        if a_f32.is_nan() {
            nan_count += 1;
        } else if a_f32.is_infinite() {
            inf_count += 1;
        }
        let a = f64::from(a_f32);
        let r = f64::from(r_f32);
        let diff = a - r;
        let abs_err = diff.abs();
        sum_abs += abs_err;
        sum_sq += diff * diff;
        if abs_err.is_nan() || abs_err > max_abs_err {
            max_abs_err = abs_err;
        }
        ref_sq += r * r;
        act_sq += a * a;
        dot += a * r;
    }

    let nf = n as f64;
    let mae = sum_abs / nf;
    let mse = sum_sq / nf;
    let rmse = mse.sqrt();
    let rel_l2_err = if ref_sq == 0.0 {
        if sum_sq == 0.0 {
            0.0
        } else {
            f64::INFINITY
        }
    } else {
        (sum_sq / ref_sq).sqrt()
    };
    let cosine_sim = if act_sq == 0.0 && ref_sq == 0.0 {
        1.0
    } else if act_sq == 0.0 || ref_sq == 0.0 {
        0.0
    } else {
        dot / (act_sq.sqrt() * ref_sq.sqrt())
    };

    NumericalErrorMetrics {
        mae,
        mse,
        rmse,
        max_abs_err,
        rel_l2_err,
        cosine_sim,
        nan_count,
        inf_count,
    }
}

/// Evaluates every [`IrOp`] in a [`TensorIr`] sequentially in exact IEEE floating-point math.
///
/// Supports both 1-projection (`[batch, hidden]`) and 2-projection (`[batch, dim]`) pipelines.
/// Weight matrices are expected in row-major layout: `w1` is `[dim, hidden]` and `w2` is `[hidden, dim]`.
pub fn eval_ir_reference(
    ir: &TensorIr,
    x: &[f32],
    batch: usize,
    dim: usize,
    hidden: usize,
    w1: &[f32],
    w2: Option<&[f32]>,
) -> Result<Vec<f32>, AiDslError> {
    if batch == 0 || dim == 0 || hidden == 0 {
        return Err(AiDslError::UnsupportedOperation(
            "batch, dim, and hidden must all be >= 1".into(),
        ));
    }
    ir.check_concrete_dims(batch, dim, hidden)?;
    let overflow =
        || AiDslError::UnsupportedOperation("tensor element count overflows usize".into());
    let x_len = batch.checked_mul(dim).ok_or_else(overflow)?;
    let w_len = dim.checked_mul(hidden).ok_or_else(overflow)?;
    batch.checked_mul(hidden).ok_or_else(overflow)?;
    if x.len() != x_len {
        return Err(AiDslError::ShapeMismatch {
            step: "reference input x".into(),
            expected: format!("[{batch},{dim}] ({} elements)", batch * dim),
            found: format!("{} elements", x.len()),
        });
    }
    if w1.len() != w_len {
        return Err(AiDslError::ShapeMismatch {
            step: "reference weight w1".into(),
            expected: format!("[{dim},{hidden}] ({} elements)", dim * hidden),
            found: format!("{} elements", w1.len()),
        });
    }
    if let Some(w2_slice) = w2 {
        if w2_slice.len() != w_len {
            return Err(AiDslError::ShapeMismatch {
                step: "reference weight w2".into(),
                expected: format!("[{hidden},{dim}] ({} elements)", hidden * dim),
                found: format!("{} elements", w2_slice.len()),
            });
        }
    }

    let mut current_cols = dim;
    let mut buf = x.to_vec();

    for op in &ir.ops {
        match op {
            IrOp::RmsNorm { eps } => {
                let eps64 = f64::from(*eps);
                for b in 0..batch {
                    let row = &mut buf[b * current_cols..(b + 1) * current_cols];
                    let mean_sq = row
                        .iter()
                        .map(|&v| {
                            let vf = f64::from(v);
                            vf * vf
                        })
                        .sum::<f64>()
                        / (current_cols as f64);
                    let inv_rms = 1.0 / (mean_sq + eps64).sqrt();
                    for v in row.iter_mut() {
                        *v = (f64::from(*v) * inv_rms) as f32;
                    }
                }
            }
            IrOp::MatMul { weight_index, .. } => {
                let (in_cols, out_cols, weights): (usize, usize, &[f32]) = match *weight_index {
                    0 => (dim, hidden, w1),
                    1 => {
                        let w2_slice = w2.ok_or_else(|| {
                            AiDslError::UnsupportedOperation(
                                "second projection requires w2 weight tensor".into(),
                            )
                        })?;
                        (hidden, dim, w2_slice)
                    }
                    other => {
                        return Err(AiDslError::UnsupportedOperation(format!(
                            "unsupported weight index {other}"
                        )));
                    }
                };
                if current_cols != in_cols {
                    return Err(AiDslError::ShapeMismatch {
                        step: format!("reference matmul[{weight_index}]"),
                        expected: format!("[{batch},{in_cols}]"),
                        found: format!("[{batch},{current_cols}]"),
                    });
                }

                let mut next = vec![0.0_f32; batch * out_cols];
                for b in 0..batch {
                    let x_row = &buf[b * in_cols..(b + 1) * in_cols];
                    let out_row = &mut next[b * out_cols..(b + 1) * out_cols];
                    for (c, out_val) in out_row.iter_mut().enumerate() {
                        let mut acc = 0.0_f64;
                        for (k, &xv) in x_row.iter().enumerate() {
                            acc += f64::from(xv) * f64::from(weights[k * out_cols + c]);
                        }
                        *out_val = acc as f32;
                    }
                }
                buf = next;
                current_cols = out_cols;
            }
            IrOp::Activate(act) => match act {
                Activation::Identity => {}
                Activation::Relu => {
                    for v in &mut buf {
                        *v = v.max(0.0);
                    }
                }
                Activation::Silu => {
                    for v in &mut buf {
                        let x = f64::from(*v);
                        *v = (x / (1.0 + (-x).exp())) as f32;
                    }
                }
                Activation::Gelu => {
                    for v in &mut buf {
                        let x = f64::from(*v);
                        let inner = 0.7978845608028654_f64 * (x + 0.044715_f64 * x * x * x);
                        *v = (0.5 * x * (1.0 + inner.tanh())) as f32;
                    }
                }
                Activation::Tanh => {
                    for v in &mut buf {
                        *v = f64::from(*v).tanh() as f32;
                    }
                }
                Activation::Sigmoid => {
                    for v in &mut buf {
                        let x = f64::from(*v);
                        *v = (1.0 / (1.0 + (-x).exp())) as f32;
                    }
                }
                Activation::Softmax => {
                    for b in 0..batch {
                        let row = &mut buf[b * current_cols..(b + 1) * current_cols];
                        let max_val = row.iter().copied().fold(f32::NEG_INFINITY, f32::max);
                        let max_f64 = f64::from(max_val);
                        let mut exp_vals = Vec::with_capacity(current_cols);
                        let mut sum = 0.0_f64;
                        for &v in row.iter() {
                            let e = (f64::from(v) - max_f64).exp();
                            sum += e;
                            exp_vals.push(e);
                        }
                        for (dst, e) in row.iter_mut().zip(exp_vals) {
                            *dst = (e / sum) as f32;
                        }
                    }
                }
            },
        }
    }

    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::lower_to_ir;
    use crate::parser::parse_ai_kernel;

    #[test]
    fn compute_error_metrics_handles_exact_and_non_finite_inputs() {
        let ref_vals = [1.0_f32, -2.0, 3.0, 4.0];
        let exact = compute_error_metrics(&ref_vals, &ref_vals);
        assert_eq!(exact.mae, 0.0);
        assert_eq!(exact.mse, 0.0);
        assert_eq!(exact.rmse, 0.0);
        assert_eq!(exact.max_abs_err, 0.0);
        assert_eq!(exact.rel_l2_err, 0.0);
        assert!((exact.cosine_sim - 1.0).abs() < 1e-12);
        assert_eq!(exact.nan_count, 0);
        assert_eq!(exact.inf_count, 0);

        let noisy = [1.5_f32, f32::NAN, f32::INFINITY, 4.0];
        let metrics = compute_error_metrics(&noisy, &ref_vals);
        assert_eq!(metrics.nan_count, 1);
        assert_eq!(metrics.inf_count, 1);

        let empty = compute_error_metrics(&[], &[]);
        assert_eq!(empty.cosine_sim, 1.0);
        assert_eq!(empty.mae, 0.0);
    }

    #[test]
    fn eval_ir_reference_supports_all_activations() {
        for act in [
            "identity", "silu", "relu", "gelu", "tanh", "sigmoid", "softmax",
        ] {
            let src = format!(
                "@bare @noalloc @tile(64)\n\
                 fn k[B,D,H](x:f32[B,D], w1:t158[D,H]) -> f32[B,H]:\n\
                     rms(x) |> (w1 ⊕ {act})"
            );
            let kernel = parse_ai_kernel(&src).unwrap();
            let ir = lower_to_ir(&kernel).unwrap();
            let x = [0.5_f32, -1.0, 2.0, -0.5, 1.5, 0.0, -2.0, 1.0];
            let w1 = [0.5_f32; 4 * 6];
            let out = eval_ir_reference(&ir, &x, 2, 4, 6, &w1, None).unwrap();
            assert_eq!(out.len(), 2 * 6);
            assert!(out.iter().all(|v| v.is_finite()));
            if act == "softmax" {
                for row in out.as_chunks::<6>().0 {
                    let sum: f32 = row.iter().sum();
                    assert!((sum - 1.0).abs() < 1e-6);
                }
            }
        }
    }
}
