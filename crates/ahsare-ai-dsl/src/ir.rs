use crate::parser::{Activation, AiKernel, MatrixDType, PipeOp, SymbolicShape};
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
        /// Declared element representation of the weight parameter.
        weight_dtype: MatrixDType,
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
    /// Symbol (or integer literal) that every backend binds to the concrete batch size.
    pub batch_symbol: String,
    /// Symbol (or integer literal) that every backend binds to the concrete input width `dim`.
    pub dim_symbol: String,
    /// Symbol (or integer literal) that every backend binds to the concrete projection width `hidden`.
    pub hidden_symbol: String,
}

impl TensorIr {
    /// Number of output columns produced for concrete `dim` / `hidden` sizes.
    ///
    /// One projection yields `[batch, hidden]`; two projections map back to `[batch, dim]`.
    pub fn output_cols(&self, dim: usize, hidden: usize) -> usize {
        if self.projection_count == 2 {
            dim
        } else {
            hidden
        }
    }

    /// Checks that concrete `(batch, dim, hidden)` sizes are consistent with the kernel's
    /// symbolic signature.
    ///
    /// Every backend binds exactly three sizes. When the signature reuses one symbol for two of
    /// those roles (for example `w1:t158[D,D]`), or spells a dimension as an integer literal
    /// (for example `x:f32[8,256]`), the concrete sizes must agree with it. Without this check a
    /// backend would happily compute a tensor whose shape contradicts the verified signature.
    pub fn check_concrete_dims(
        &self,
        batch: usize,
        dim: usize,
        hidden: usize,
    ) -> Result<(), AiDslError> {
        let roles = [
            ("batch", self.batch_symbol.as_str(), batch),
            ("dim", self.dim_symbol.as_str(), dim),
            ("hidden", self.hidden_symbol.as_str(), hidden),
        ];

        for (role, symbol, value) in roles {
            if value == 0 {
                return Err(AiDslError::ShapeMismatch {
                    step: "dimension binding".into(),
                    expected: format!("{role} >= 1"),
                    found: format!("{role} = 0"),
                });
            }
            if let Ok(literal) = symbol.parse::<usize>() {
                if literal != value {
                    return Err(AiDslError::ShapeMismatch {
                        step: "dimension binding".into(),
                        expected: format!("{role} = {literal} (literal dimension in signature)"),
                        found: format!("{role} = {value}"),
                    });
                }
            }
        }

        for (i, (role_a, sym_a, val_a)) in roles.iter().enumerate() {
            for (role_b, sym_b, val_b) in roles.iter().skip(i + 1) {
                if sym_a == sym_b && val_a != val_b {
                    return Err(AiDslError::ShapeMismatch {
                        step: "dimension binding".into(),
                        expected: format!(
                            "{role_a} == {role_b} (both are bound to dimension `{sym_a}`)"
                        ),
                        found: format!("{role_a} = {val_a}, {role_b} = {val_b}"),
                    });
                }
            }
        }

        Ok(())
    }
}

fn is_float_dtype(dtype: MatrixDType) -> bool {
    matches!(dtype, MatrixDType::F32 | MatrixDType::F16)
}

/// Lowers a parsed [`AiKernel`] into a shape-verified, sequential [`TensorIr`].
///
/// Validates symbolic shapes via [`verify_shapes`], enforces `@tile` size membership
/// in `[16, 32, 64, 128, 256]`, preserves exact pipeline operation ordering with no
/// implicit activations, and requires `1` or `2` matrix projections.
///
/// Beyond shapes it rejects everything the backends cannot represent faithfully instead of
/// approximating it: a non-floating-point input or return dtype, a weight that is reused or
/// that doubles as the input tensor, and a second projection that does not map back to the
/// input width (the backends bind exactly `batch`, `dim`, and `hidden`).
pub fn lower_to_ir(kernel: &AiKernel) -> Result<TensorIr, AiDslError> {
    verify_shapes(kernel)?;

    if !SUPPORTED_TILE_SIZES.contains(&kernel.tile_size) {
        return Err(AiDslError::UnsupportedTileSize(kernel.tile_size));
    }

    let mut ops = Vec::with_capacity(kernel.pipeline.len() * 2);
    let mut input_shape: Option<SymbolicShape> = None;
    let mut input_name: Option<&str> = None;
    let mut used_weights: Vec<&str> = Vec::with_capacity(2);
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
                if !is_float_dtype(param.dtype) {
                    return Err(AiDslError::UnsupportedOperation(format!(
                        "rms() input `{arg}` has dtype {}; only f32 and f16 activations are supported",
                        param.dtype
                    )));
                }
                input_name = Some(arg.as_str());
                input_shape = Some(param.shape.clone());
                ops.push(IrOp::RmsNorm {
                    eps: DEFAULT_RMS_EPS,
                });
            }
            PipeOp::MatMul {
                weight,
                ternary_add_only,
            } => {
                let (weight_dtype, in_dim, out_dim) = lookup_weight(kernel, weight)?;
                if input_name == Some(weight.as_str()) {
                    return Err(AiDslError::UnsupportedOperation(format!(
                        "`{weight}` is the rms() input and cannot also be used as a weight"
                    )));
                }
                if used_weights.contains(&weight.as_str()) {
                    return Err(AiDslError::UnsupportedOperation(format!(
                        "weight `{weight}` is used by more than one projection"
                    )));
                }
                used_weights.push(weight.as_str());
                let weight_index = projection_count;
                projection_count += 1;
                ops.push(IrOp::MatMul {
                    weight_index,
                    weight_name: weight.clone(),
                    ternary: *ternary_add_only,
                    weight_dtype,
                    in_dim,
                    out_dim,
                });
            }
            PipeOp::MatMulAct {
                weight,
                ternary_add_only,
                activation,
            } => {
                let (weight_dtype, in_dim, out_dim) = lookup_weight(kernel, weight)?;
                if input_name == Some(weight.as_str()) {
                    return Err(AiDslError::UnsupportedOperation(format!(
                        "`{weight}` is the rms() input and cannot also be used as a weight"
                    )));
                }
                if used_weights.contains(&weight.as_str()) {
                    return Err(AiDslError::UnsupportedOperation(format!(
                        "weight `{weight}` is used by more than one projection"
                    )));
                }
                used_weights.push(weight.as_str());
                let weight_index = projection_count;
                projection_count += 1;
                ops.push(IrOp::MatMul {
                    weight_index,
                    weight_name: weight.clone(),
                    ternary: *ternary_add_only,
                    weight_dtype,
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

    if !is_float_dtype(kernel.return_dtype) {
        return Err(AiDslError::UnsupportedOperation(format!(
            "return dtype {} is not supported; kernels return f32 or f16 activations",
            kernel.return_dtype
        )));
    }

    // `verify_shapes` guarantees a 2D input and chained projections, so these lookups hold.
    let batch_symbol = resolved_input_shape.dims[0].clone();
    let dim_symbol = resolved_input_shape.dims[1].clone();
    let mut hidden_symbol = String::new();
    for op in &ops {
        if let IrOp::MatMul {
            weight_index,
            weight_name,
            out_dim,
            ..
        } = op
        {
            if *weight_index == 0 {
                hidden_symbol = out_dim.clone();
            } else if *out_dim != dim_symbol {
                return Err(AiDslError::UnsupportedOperation(format!(
                    "second projection `{weight_name}` must map back to the input dimension `{dim_symbol}` (found `{out_dim}`); backends bind exactly batch, dim, and hidden"
                )));
            }
        }
    }

    Ok(TensorIr {
        name: kernel.name.clone(),
        tile_size: kernel.tile_size,
        bare: kernel.bare,
        noalloc: kernel.noalloc,
        input_shape: resolved_input_shape,
        output_shape: kernel.return_shape.clone(),
        ops,
        projection_count,
        batch_symbol,
        dim_symbol,
        hidden_symbol,
    })
}

fn lookup_weight(
    kernel: &AiKernel,
    weight: &str,
) -> Result<(MatrixDType, String, String), AiDslError> {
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
    Ok((
        param.dtype,
        param.shape.dims[0].clone(),
        param.shape.dims[1].clone(),
    ))
}
