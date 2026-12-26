//! Dense products for interpreter lists. The standard library retains the
//! general arithmetic path for integers, mixed rows and nonnumeric values.
use crate::list::{Items, List, ListView};
use crate::{LangError, Value};
use std::sync::OnceLock;

type Product = dyn Fn(&[f32], &[f32], [usize; 3]) -> Result<Vec<f32>, String> + Send + Sync;
static ACCELERATOR: OnceLock<Box<Product>> = OnceLock::new();

/// Select an explicit f32 backend for every interpreter matrix product in
/// this process. Intended for single-program hosts such as the CLI. This
/// includes interpreter worker threads. A second installation is refused.
pub fn install_f32_matmul(
    product: impl Fn(&[f32], &[f32], [usize; 3]) -> Result<Vec<f32>, String> + Send + Sync + 'static,
) -> bool {
    ACCELERATOR.set(Box::new(product)).is_ok()
}

pub(crate) fn accelerator_installed() -> bool {
    ACCELERATOR.get().is_some()
}

fn rows(v: &Value) -> Option<&[Value]> {
    if let Value::List(list) = v {
        if let ListView::Any(values) = list.view() {
            return Some(values);
        }
    }
    None
}

fn floats(v: &Value) -> Option<&[f64]> {
    if let Value::List(row) = v {
        if let ListView::Float(values) = row.view() {
            return Some(values);
        }
    }
    None
}

fn packed(row: Vec<f64>) -> Value {
    Value::List(List::from_items(Items::Float(row)))
}

fn as_f32(matrix: &[Value], width: usize) -> Result<Vec<f32>, LangError> {
    let invalid = || LangError::RuntimeError("E_GPU_INPUT expected finite numeric matrix".into());
    let mut buffer = Vec::new();
    for row in matrix {
        let Value::List(row) = row else {
            return Err(invalid());
        };
        if row.len() != width {
            return Err(LangError::RuntimeError(
                "E_GPU_SHAPE incompatible rows".into(),
            ));
        }
        let number = |x: i64| {
            if x.unsigned_abs() <= 1 << 24 {
                Ok(x as f32)
            } else {
                Err(invalid())
            }
        };
        match row.view() {
            ListView::Float(xs) => buffer.extend(xs.iter().map(|&x| x as f32)),
            ListView::Int(xs) => {
                for &x in xs {
                    buffer.push(number(x)?);
                }
            }
            ListView::Any(xs) => {
                for x in xs {
                    buffer.push(match x {
                        Value::Float(x) => *x as f32,
                        Value::Int(x) => number(*x)?,
                        _ => return Err(invalid()),
                    });
                }
            }
            ListView::Bool(_) => return Err(invalid()),
        }
    }
    if !buffer.iter().all(|v| v.is_finite()) {
        return Err(invalid());
    }
    Ok(buffer)
}

pub(crate) fn product(a: &Value, b: &Value) -> Result<Option<Value>, LangError> {
    let (Some(left), Some(right)) = (rows(a), rows(b)) else {
        return Ok(None);
    };
    let Some(Value::List(first)) = right.first() else {
        return Ok(None);
    };
    let (m, k, n) = (left.len(), right.len(), first.len());
    if m == 0 || n == 0 {
        return Ok(None);
    }
    crate::stdlib::check_len(m.saturating_mul(n), "matmul")?;
    if let Some(dispatch) = ACCELERATOR.get() {
        crate::stdlib::check_len(m.saturating_mul(k), "matmul")?;
        crate::stdlib::check_len(k.saturating_mul(n), "matmul")?;
        let values = dispatch(&as_f32(left, k)?, &as_f32(right, n)?, [m, k, n])
            .map_err(LangError::RuntimeError)?;
        if values.len() != m * n || values.iter().any(|v| !v.is_finite()) {
            return Err(LangError::RuntimeError("E_GPU_OUTPUT".into()));
        }
        let rows = values
            .chunks_exact(n)
            .map(|row| packed(row.iter().copied().map(f64::from).collect()))
            .collect();
        return Ok(Some(Value::list(rows)));
    }

    // Row-contiguous updates retain the exact order of each dot product.
    // In particular, do not add an extra initial zero or use fused mul-add.
    let Some(lhs) = left.iter().map(floats).collect::<Option<Vec<_>>>() else {
        return Ok(None);
    };
    let Some(rhs) = right.iter().map(floats).collect::<Option<Vec<_>>>() else {
        return Ok(None);
    };
    if lhs.iter().any(|r| r.len() != k) || rhs.iter().any(|r| r.len() != n) {
        return Ok(None);
    }
    let mut output = Vec::with_capacity(m);
    for row in lhs {
        let mut out: Vec<_> = rhs[0].iter().map(|y| row[0] * y).collect();
        for (&x, y) in row.iter().zip(&rhs).skip(1) {
            for (dest, v) in out.iter_mut().zip(*y) {
                *dest += x * v;
            }
        }
        output.push(packed(out));
    }
    Ok(Some(Value::list(output)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rectangular_f64_and_scalar_fallback() {
        let a = Value::list(vec![packed(vec![1.0, 2.0, 3.0])]);
        let b = Value::list(vec![
            packed(vec![1.0, 4.0]),
            packed(vec![2.0, 5.0]),
            packed(vec![3.0, 6.0]),
        ]);
        assert_eq!(
            product(&a, &b).unwrap(),
            Some(Value::list(vec![packed(vec![14.0, 32.0])]))
        );
        assert!(product(&a, &a).unwrap().is_none());
        let ints = Value::list(vec![Value::list(vec![Value::Int(3)])]);
        assert!(product(&ints, &ints).unwrap().is_none());
        assert!(as_f32(&[packed(vec![f64::MAX])], 1).is_err());
        assert!(as_f32(&[packed(vec![1.0])], 2).is_err());
    }
}
