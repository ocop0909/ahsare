use crate::parser::{Activation, AiKernel, PipeOp, SymbolicShape};
use crate::proof::verify_shapes;
use crate::AiDslError;

/// Supported L1 cache tile sizes enforced by [`lower_to_ir`] and C99 codegen.
pub const SUPPORTED_TILE_SIZES: [usize; 5] = [16, 32, 64, 128, 256];

/// Default epsilon for RMSNorm lowering when no explicit value is specified.
pub const DEFAULT_RMS_EPS: f32 = 1e-6;

/// A single lowered tensor operation in exact sequential execution order.
#[derive(Debug, Clone, PartialEq)]
pub enum IrOp {
    /// Root-mean-square layer normalization with epsilon `eps`.
    RmsNorm {
        /// Numerical stability epsilon added to the mean square.
        eps: f32,
    },
    /// Matrix multiplication against a weight parameter.
    MatMul {
        /// Deterministic zero-based projection index (`0` for first weight, `1` for second).
        weight_index: usize,
        /// Weight parameter identifier from the kernel signature.
        weight_name: String,
        /// Whether the weight uses add-only `t158` ternary arithmetic.
        ternary: bool,
        /// Symbolic input column dimension.
        in_dim: String,
        /// Symbolic output column dimension.
        out_dim: String,
    },
    /// Elementwise or row-wise activation function.
    Activate(Activation),
}

/// Verified, sequential intermediate representation for an [`AiKernel`].
#[derive(Debug, Clone, PartialEq)]
pub struct TensorIr {
    /// Kernel function name.
    pub name: String,
    /// Enforced L1 cache tile size (one of `16`, `32`, `64`, `128`, `256`).
    pub tile_size: usize,
    /// Whether `@bare` (no runtime/OS dependency) is enabled.
    pub bare: bool,
    /// Whether `@noalloc` (zero heap allocation) is enabled.
    pub noalloc: bool,
    /// Symbolic shape of the primary input tensor.
    pub input_shape: SymbolicShape,
    /// Symbolic shape of the kernel return tensor.
    pub output_shape: SymbolicShape,
    /// Exact sequential tensor operations.
    pub ops: Vec<IrOp>,
    /// Number of matrix projections (`1` or `2`).
    pub projection_count: usize,
}

/// Lowers a parsed [`AiKernel`] into a shape-verified, sequential [`TensorIr`].
///
/// Validates symbolic shapes via [`verify_shapes`], enforces `@tile` size membership
/// in `[16, 32, 64, 128, 256]`, preserves exact pipeline operation ordering with no
/// implicit activations, and requires `1` or `2` matrix projections.
pub fn lower_to_ir(kernel: &AiKernel) -> Result<TensorIr, AiDslError> {
    verify_shapes(kernel)?;

    if !SUPPORTED_TILE_SIZES.contains(&kernel.tile_size) {
        return Err(AiDslError::UnsupportedTileSize(kernel.tile_size));
    }

    let mut ops = Vec::with_capacity(kernel.pipeline.len() * 2);
    let mut input_shape: Option<SymbolicShape> = None;
    let mut projection_count = 0usize;

    for stage in &kernel.pipeline {
        match stage {
            PipeOp::RmsNorm(arg) => {
                if !ops.is_empty() {
                    return Err(AiDslError::UnsupportedOperation(
                        "rms() is only supported as the initial pipeline stage".into(),
                    ));
                }
                let param = kernel
                    .params
                    .iter()
                    .find(|p| p.name == *arg)
                    .ok_or_else(|| {
                        AiDslError::UnsupportedOperation(format!("missing rms parameter `{arg}`"))
                    })?;
                input_shape = Some(param.shape.clone());
                ops.push(IrOp::RmsNorm {
                    eps: DEFAULT_RMS_EPS,
                });
            }
            PipeOp::MatMul {
                weight,
                ternary_add_only,
            } => {
                let (in_dim, out_dim) = lookup_weight_dims(kernel, weight)?;
                let weight_index = projection_count;
                projection_count += 1;
                ops.push(IrOp::MatMul {
                    weight_index,
                    weight_name: weight.clone(),
                    ternary: *ternary_add_only,
                    in_dim,
                    out_dim,
                });
            }
            PipeOp::MatMulAct {
                weight,
                ternary_add_only,
                activation,
            } => {
                let (in_dim, out_dim) = lookup_weight_dims(kernel, weight)?;
                let weight_index = projection_count;
                projection_count += 1;
                ops.push(IrOp::MatMul {
                    weight_index,
                    weight_name: weight.clone(),
                    ternary: *ternary_add_only,
                    in_dim,
                    out_dim,
                });
                if let Some(act) = activation {
                    ops.push(IrOp::Activate(*act));
                }
            }
            PipeOp::Activation(act) => {
                ops.push(IrOp::Activate(*act));
            }
        }
    }

    if projection_count == 0 || projection_count > 2 {
        return Err(AiDslError::UnsupportedOperation(format!(
            "expected 1 or 2 matrix projections, found {projection_count}"
        )));
    }

    let resolved_input_shape = input_shape.ok_or_else(|| {
        AiDslError::UnsupportedOperation("pipeline must begin with rms(input)".into())
    })?;

    Ok(TensorIr {
        name: kernel.name.clone(),
        tile_size: kernel.tile_size,
        bare: kernel.bare,
        noalloc: kernel.noalloc,
        input_shape: resolved_input_shape,
        output_shape: kernel.return_shape.clone(),
        ops,
        projection_count,
    })
}

fn lookup_weight_dims(kernel: &AiKernel, weight: &str) -> Result<(String, String), AiDslError> {
    let param = kernel
        .params
        .iter()
        .find(|p| p.name == weight)
        .ok_or_else(|| {
            AiDslError::UnsupportedOperation(format!("missing weight parameter `{weight}`"))
        })?;
    if param.shape.dims.len() != 2 {
        return Err(AiDslError::UnsupportedOperation(format!(
            "weight `{weight}` must be 2D, found {}",
            param.shape
        )));
    }
    Ok((param.shape.dims[0].clone(), param.shape.dims[1].clone()))
}
