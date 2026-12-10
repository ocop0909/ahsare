use crate::parser::{AiKernel, PipeOp, SymbolicShape};
use crate::AiDslError;

/// Compile-time symbolic shape verification certificate for an [`AiKernel`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShapeProof {
    /// Human-readable proof trace for each pipeline stage and final return check.
    pub steps: Vec<String>,
    /// True when all symbolic matrix dimensions and return shape match cleanly.
    pub verified: bool,
    /// Deterministic BLAKE3 digest binding the kernel hash to every verified proof step.
    pub proof_hash: [u8; 32],
}

/// Verifies symbolic tensor shapes across every stage of an [`AiKernel`] pipeline.
pub fn verify_shapes(kernel: &AiKernel) -> Result<ShapeProof, AiDslError> {
    if kernel.pipeline.is_empty() {
        return Err(AiDslError::ShapeMismatch {
            step: "pipeline".into(),
            expected: "non-empty pipeline".into(),
            found: "empty pipeline".into(),
        });
    }

    let mut steps = Vec::with_capacity(kernel.pipeline.len() + 1);
    let mut current: Option<SymbolicShape> = None;

    for (idx, op) in kernel.pipeline.iter().enumerate() {
        match op {
            PipeOp::RmsNorm(arg) => {
                let step_name = format!("stage[{idx}] rms({arg})");
                let param = lookup_param(kernel, arg, &step_name)?;
                ensure_2d(&param.shape, &step_name)?;
                steps.push(format!(
                    "rms({arg}): {} -> {} [norm invariant]",
                    param.shape, param.shape
                ));
                current = Some(param.shape.clone());
            }
            PipeOp::MatMul {
                weight,
                ternary_add_only,
            } => {
                let step_name = format!("stage[{idx}] matmul({weight})");
                let next = apply_matmul(
                    kernel,
                    current.as_ref(),
                    weight,
                    *ternary_add_only,
                    None,
                    &step_name,
                    &mut steps,
                )?;
                current = Some(next);
            }
            PipeOp::MatMulAct {
                weight,
                ternary_add_only,
                activation,
            } => {
                let act_label = activation.map_or("id", |a| a.as_str());
                let step_name = format!("stage[{idx}] ({weight} ⊕ {act_label})");
                let next = apply_matmul(
                    kernel,
                    current.as_ref(),
                    weight,
                    *ternary_add_only,
                    activation.map(|a| a.as_str()),
                    &step_name,
                    &mut steps,
                )?;
                current = Some(next);
            }
            PipeOp::Activation(act) => {
                let step_name = format!("stage[{idx}] {act}");
                let cur = current.as_ref().ok_or_else(|| AiDslError::ShapeMismatch {
                    step: step_name.clone(),
                    expected: "active tensor from prior stage".into(),
                    found: "no active tensor".into(),
                })?;
                steps.push(format!("{act}: {cur} -> {cur}"));
            }
        }
    }

    let final_shape = current.ok_or_else(|| AiDslError::ShapeMismatch {
        step: "return".into(),
        expected: kernel.return_shape.to_string(),
        found: "<none>".into(),
    })?;

    if final_shape != kernel.return_shape {
        return Err(AiDslError::ShapeMismatch {
            step: "return".into(),
            expected: kernel.return_shape.to_string(),
            found: final_shape.to_string(),
        });
    }

    steps.push(format!(
        "return: {} == {} [QED]",
        final_shape, kernel.return_shape
    ));

    let mut hasher = blake3::Hasher::new();
    hasher.update(&kernel.kernel_hash);
    for s in &steps {
        hasher.update(s.as_bytes());
        hasher.update(&[0]);
    }
    let proof_hash = *hasher.finalize().as_bytes();

    Ok(ShapeProof {
        steps,
        verified: true,
        proof_hash,
    })
}

fn lookup_param<'a>(
    kernel: &'a AiKernel,
    name: &str,
    step: &str,
) -> Result<&'a crate::parser::KernelParam, AiDslError> {
    kernel
        .params
        .iter()
        .find(|p| p.name == name)
        .ok_or_else(|| AiDslError::ShapeMismatch {
            step: step.to_string(),
            expected: format!("declared parameter `{name}`"),
            found: format!("undeclared identifier `{name}`"),
        })
}

fn ensure_2d(shape: &SymbolicShape, step: &str) -> Result<(), AiDslError> {
    if shape.dims.len() != 2 {
        return Err(AiDslError::ShapeMismatch {
            step: step.to_string(),
            expected: "2D symbolic shape [M,K]".into(),
            found: shape.to_string(),
        });
    }
    Ok(())
}

fn apply_matmul(
    kernel: &AiKernel,
    current: Option<&SymbolicShape>,
    weight: &str,
    ternary_add_only: bool,
    activation: Option<&str>,
    step_name: &str,
    steps: &mut Vec<String>,
) -> Result<SymbolicShape, AiDslError> {
    let cur = current.ok_or_else(|| AiDslError::ShapeMismatch {
        step: step_name.to_string(),
        expected: "active 2D tensor from prior stage".into(),
        found: "no active tensor".into(),
    })?;
    ensure_2d(cur, step_name)?;

    let w_param = lookup_param(kernel, weight, step_name)?;
    ensure_2d(&w_param.shape, step_name)?;

    let cur_rows = &cur.dims[0];
    let cur_cols = &cur.dims[1];
    let w_rows = &w_param.shape.dims[0];
    let w_cols = &w_param.shape.dims[1];

    if cur_cols != w_rows {
        return Err(AiDslError::ShapeMismatch {
            step: step_name.to_string(),
            expected: format!("[{cur_rows},{cur_cols}] @ [{cur_cols},?]"),
            found: format!("[{cur_rows},{cur_cols}] @ {}", w_param.shape),
        });
    }

    let out = SymbolicShape::new(vec![cur_rows.clone(), w_cols.clone()]);
    let mode = if ternary_add_only { "t158 add-only" } else { "dense" };
    match activation {
        Some(act) => steps.push(format!(
            "({weight} ⊕ {act}) [{mode}]: {cur} @ {} -> {out}",
            w_param.shape
        )),
        None => steps.push(format!(
            "{weight} [{mode}]: {cur} @ {} -> {out}",
            w_param.shape
        )),
    }
    Ok(out)
}
