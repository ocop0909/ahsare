//! WebGPU Shading Language (WGSL) compute shader emitter and IR pipeline inspector.

use std::fmt::Write as _;

use ahsare_ai_dsl::ir::DEFAULT_RMS_EPS;
use ahsare_ai_dsl::{lower_to_ir, Activation, AiKernel, IrOp, TensorIr};

use crate::GpuError;

/// Lowered GPU execution plan extracted sequentially from [`TensorIr`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PipelinePlan {
    pub has_rms: bool,
    pub rms_eps: f32,
    pub act1: Activation,
    pub act2: Activation,
    pub projection_count: usize,
}

/// Lowers an [`AiKernel`] to [`TensorIr`] and extracts the exact GPU execution plan.
pub(crate) fn inspect_kernel_pipeline(
    kernel: &AiKernel,
) -> Result<(TensorIr, PipelinePlan), GpuError> {
    let ir = lower_to_ir(kernel).map_err(|e| GpuError::UnsupportedPipeline(e.to_string()))?;
    let plan = inspect_pipeline_ir(&ir)?;
    Ok((ir, plan))
}

/// Inspects a lowered [`TensorIr`] and extracts `(has_rms, rms_eps, act1, act2, projection_count)`
/// with zero implicit activations (`Activation::Identity` when omitted).
pub(crate) fn inspect_pipeline_ir(ir: &TensorIr) -> Result<PipelinePlan, GpuError> {
    if ir.projection_count == 0 || ir.projection_count > 2 {
        return Err(GpuError::UnsupportedPipeline(format!(
            "GPU codegen supports 1 or 2 matrix projections, found {}",
            ir.projection_count
        )));
    }

    let mut has_rms = false;
    let mut rms_eps = DEFAULT_RMS_EPS;
    let mut act1: Option<Activation> = None;
    let mut act2: Option<Activation> = None;
    let mut proj_seen = 0usize;

    for op in &ir.ops {
        match op {
            IrOp::RmsNorm { eps } => {
                if proj_seen != 0 || has_rms {
                    return Err(GpuError::UnsupportedPipeline(
                        "GPU pipeline supports only a single leading rms() stage".into(),
                    ));
                }
                has_rms = true;
                rms_eps = *eps;
            }
            IrOp::MatMul {
                weight_index,
                ternary,
                ..
            } => {
                if *weight_index != proj_seen {
                    return Err(GpuError::UnsupportedPipeline(format!(
                        "non-sequential weight_index {weight_index} at projection {proj_seen}"
                    )));
                }
                if !*ternary {
                    return Err(GpuError::UnsupportedPipeline(
                        "GPU pipeline requires 1.58-bit ternary (t158) weights".into(),
                    ));
                }
                proj_seen += 1;
            }
            IrOp::Activate(act) => match proj_seen {
                1 => {
                    if act1.is_some() {
                        return Err(GpuError::UnsupportedPipeline(
                            "multiple activations after first projection are not supported on GPU"
                                .into(),
                        ));
                    }
                    act1 = Some(*act);
                }
                2 => {
                    if act2.is_some() {
                        return Err(GpuError::UnsupportedPipeline(
                            "multiple activations after second projection are not supported on GPU"
                                .into(),
                        ));
                    }
                    act2 = Some(*act);
                }
                _ => {
                    return Err(GpuError::UnsupportedPipeline(format!(
                        "activation `{act}` before first projection is not supported on GPU"
                    )));
                }
            },
        }
    }

    if proj_seen != ir.projection_count {
        return Err(GpuError::UnsupportedPipeline(format!(
            "IR projection count mismatch: expected {}, found {proj_seen}",
            ir.projection_count
        )));
    }

    Ok(PipelinePlan {
        has_rms,
        rms_eps,
        act1: act1.unwrap_or(Activation::Identity),
        act2: act2.unwrap_or(Activation::Identity),
        projection_count: proj_seen,
    })
}

/// Number of workgroups an entry point must be dispatched with (`workgroup_size` is 64).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WorkgroupCount {
    /// `ceil(batch / 64)`: one invocation per batch row.
    BatchRows,
    /// `ceil(batch * hidden / 64)`: one invocation per hidden activation.
    BatchTimesHidden,
    /// `ceil(batch * dim / 64)`: one invocation per output element.
    BatchTimesDim,
    /// `batch`: one whole workgroup cooperates on each batch row.
    OnePerBatchRow,
}

impl WorkgroupCount {
    pub(crate) fn describe(self) -> &'static str {
        match self {
            Self::BatchRows => "ceil(batch / 64)",
            Self::BatchTimesHidden => "ceil(batch * hidden / 64)",
            Self::BatchTimesDim => "ceil(batch * dim / 64)",
            Self::OnePerBatchRow => "batch",
        }
    }

    /// Resolves the count for concrete sizes, or `None` on arithmetic overflow.
    pub(crate) fn resolve(self, batch: usize, dim: usize, hidden: usize) -> Option<usize> {
        match self {
            Self::BatchRows => Some(batch.div_ceil(64)),
            Self::BatchTimesHidden => batch.checked_mul(hidden).map(|n| n.div_ceil(64)),
            Self::BatchTimesDim => batch.checked_mul(dim).map(|n| n.div_ceil(64)),
            Self::OnePerBatchRow => Some(batch),
        }
    }
}

/// One compute pass of the emitted shader: its entry point and dispatch size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DispatchStep {
    pub entry_point: &'static str,
    pub workgroups: WorkgroupCount,
}

/// Ordered list of compute passes for `plan`. The emitted shader header documents exactly this
/// list and the runner executes exactly this list, so the two cannot drift apart.
pub(crate) fn wgsl_dispatch_plan(plan: &PipelinePlan) -> Vec<DispatchStep> {
    let mut steps = Vec::with_capacity(5);
    if plan.has_rms {
        steps.push(DispatchStep {
            entry_point: "pass0_rms",
            workgroups: WorkgroupCount::BatchRows,
        });
    }
    steps.push(DispatchStep {
        entry_point: "pass1_w1",
        workgroups: WorkgroupCount::BatchTimesHidden,
    });
    if plan.act1 == Activation::Softmax {
        steps.push(DispatchStep {
            entry_point: "pass1_softmax",
            workgroups: WorkgroupCount::OnePerBatchRow,
        });
    }
    if plan.projection_count == 2 {
        steps.push(DispatchStep {
            entry_point: "pass2_w2",
            workgroups: WorkgroupCount::BatchTimesDim,
        });
        if plan.act2 == Activation::Softmax {
            steps.push(DispatchStep {
                entry_point: "pass2_softmax",
                workgroups: WorkgroupCount::OnePerBatchRow,
            });
        }
    }
    steps
}

fn wgsl_activation_helper(act: Activation) -> Option<(&'static str, &'static str)> {
    match act {
        Activation::Identity => Some(("identity", "    return v;")),
        Activation::Relu => Some(("relu", "    return max(v, 0.0);")),
        Activation::Silu => Some(("silu", "    return v / (1.0 + exp(-v));")),
        Activation::Gelu => Some((
            "gelu",
            "    let c = 0.7978845608;\n    let inner = clamp(c * (v + 0.044715 * v * v * v), -20.0, 20.0);\n    return 0.5 * v * (1.0 + tanh(inner));",
        )),
        Activation::Tanh => Some(("tanh", "    return tanh(clamp(v, -20.0, 20.0));")),
        Activation::Sigmoid => Some(("sigmoid", "    return 1.0 / (1.0 + exp(-v));")),
        Activation::Softmax => None,
    }
}

fn wgsl_apply_expr(act: Activation, expr: &str) -> String {
    match wgsl_activation_helper(act) {
        Some((name, _)) => format!("apply_{name}({expr})"),
        None => expr.to_string(),
    }
}

fn emit_wgsl_softmax_pass(out: &mut String, fn_name: &str, buf_name: &str, len_expr: &str) {
    let _ = writeln!(
        out,
        r#"@compute @workgroup_size(64)
fn {fn_name}(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_id) lid: vec3<u32>) {{
    let b = wid.x;
    let tid = lid.x;
    let row_len = {len_expr};
    let base = b * row_len;
    let valid = b < params.batch;

    var local_max: f32 = -3.40282347e+38;
    if (valid) {{
        for (var i: u32 = tid; i < row_len; i = i + 64u) {{
            local_max = max(local_max, {buf_name}[base + i]);
        }}
    }}
    smem[tid] = local_max;
    workgroupBarrier();
    for (var s: u32 = 32u; s > 0u; s = s >> 1u) {{
        if (tid < s) {{
            smem[tid] = max(smem[tid], smem[tid + s]);
        }}
        workgroupBarrier();
    }}
    let row_max = smem[0];
    workgroupBarrier();

    var local_sum: f32 = 0.0;
    if (valid) {{
        for (var i: u32 = tid; i < row_len; i = i + 64u) {{
            let e = exp({buf_name}[base + i] - row_max);
            {buf_name}[base + i] = e;
            local_sum = local_sum + e;
        }}
    }}
    smem[tid] = local_sum;
    workgroupBarrier();
    for (var s: u32 = 32u; s > 0u; s = s >> 1u) {{
        if (tid < s) {{
            smem[tid] = smem[tid] + smem[tid + s];
        }}
        workgroupBarrier();
    }}
    let sum_exp = smem[0];
    workgroupBarrier();

    if (valid && sum_exp > 0.0) {{
        let inv_sum = 1.0 / sum_exp;
        for (var i: u32 = tid; i < row_len; i = i + 64u) {{
            {buf_name}[base + i] = {buf_name}[base + i] * inv_sum;
        }}
    }}
}}
"#
    );
}

/// Emits a standalone WebGPU WGSL compute shader (`@compute @workgroup_size(64)`)
/// lowered from the [`AiKernel`]'s [`TensorIr`] with zero heap allocation,
/// `O(2 * B * D * H)` multi-pass execution via `@binding(4) hidden_buf`,
/// a single per-row RMSNorm reduction cached in `@binding(6) row_scale`,
/// 2-bit ternary unpacking, and exact sequential activations.
///
/// The shader header lists the compute passes in dispatch order together with the workgroup
/// count each one needs; softmax passes use one workgroup per batch row.
pub fn emit_wgsl_shader(kernel: &AiKernel) -> Result<String, GpuError> {
    let (ir, plan) = inspect_kernel_pipeline(kernel)?;

    let dim_note = if ir.dim_symbol == ir.hidden_symbol {
        " (signature requires dim == hidden)"
    } else {
        ""
    };
    let mut dispatch_plan = String::new();
    for step in wgsl_dispatch_plan(&plan) {
        let _ = writeln!(
            dispatch_plan,
            "//   {} -> dispatchWorkgroups({})",
            step.entry_point,
            step.workgroups.describe()
        );
    }

    let mut shader = String::with_capacity(4096);
    let _ = writeln!(
        shader,
        "// Ahsare WebGPU WGSL Compute Shader\n\
         // kernel: {name} | tile_size: {tile_size} | bare: {bare} | noalloc: {noalloc}\n\
         // projections: {projs} | act1: {act1} | act2: {act2}\n\
         // dims: params.batch={batch_sym} params.dim={dim_sym} params.hidden={hidden_sym}{dim_note}\n\
         // output: out[batch * {out_cols}] | f16 tensors are computed in f32 | @tile only affects the C99/CUDA backends\n\
         // dispatch order (one compute pass each):\n\
         {dispatch_plan}\
         \n\
         struct Params {{\n\
         \x20   batch: u32,\n\
         \x20   dim: u32,\n\
         \x20   hidden: u32,\n\
         \x20   w1_scale: f32,\n\
         \x20   w2_scale: f32,\n\
         \x20   eps: f32,\n\
         }}\n\
         \n\
         @group(0) @binding(0) var<storage, read> x: array<f32>;\n\
         @group(0) @binding(1) var<storage, read> w1_packed: array<u32>;\n\
         @group(0) @binding(2) var<storage, read> w2_packed: array<u32>;\n\
         @group(0) @binding(3) var<storage, read_write> out: array<f32>;\n\
         @group(0) @binding(4) var<storage, read_write> hidden_buf: array<f32>;\n\
         @group(0) @binding(5) var<uniform> params: Params;\n\
         @group(0) @binding(6) var<storage, read_write> row_scale: array<f32>;\n",
        name = ir.name,
        tile_size = ir.tile_size,
        bare = ir.bare,
        noalloc = ir.noalloc,
        projs = plan.projection_count,
        act1 = plan.act1,
        act2 = plan.act2,
        batch_sym = ir.batch_symbol,
        dim_sym = ir.dim_symbol,
        hidden_sym = ir.hidden_symbol,
        dim_note = dim_note,
        out_cols = if plan.projection_count == 2 {
            "dim"
        } else {
            "hidden"
        },
        dispatch_plan = dispatch_plan,
    );

    let needs_softmax = plan.act1 == Activation::Softmax
        || (plan.projection_count == 2 && plan.act2 == Activation::Softmax);
    if needs_softmax {
        let _ = writeln!(shader, "var<workgroup> smem: array<f32, 64>;\n");
    }

    let _ = writeln!(
        shader,
        "fn decode_ternary(code: u32) -> f32 {{\n\
         \x20   switch (code & 3u) {{\n\
         \x20       case 1u: {{ return 1.0; }}\n\
         \x20       case 2u: {{ return -1.0; }}\n\
         \x20       default: {{ return 0.0; }}\n\
         \x20   }}\n\
         }}\n"
    );

    let mut emitted_acts = Vec::with_capacity(2);
    if let Some((name, body)) = wgsl_activation_helper(plan.act1) {
        emitted_acts.push(name);
        let _ = writeln!(shader, "fn apply_{name}(v: f32) -> f32 {{\n{body}\n}}\n");
    }
    if plan.projection_count == 2 {
        if let Some((name, body)) = wgsl_activation_helper(plan.act2) {
            if !emitted_acts.contains(&name) {
                let _ = writeln!(shader, "fn apply_{name}(v: f32) -> f32 {{\n{body}\n}}\n");
            }
        }
    }

    // RMSNorm is reduced once per batch row in its own pass; pass1 only reads the cached
    // reciprocal instead of re-summing `dim` squares for every one of the `hidden` outputs.
    if plan.has_rms {
        let _ = writeln!(
            shader,
            "@compute @workgroup_size(64)\n\
             fn pass0_rms(@builtin(global_invocation_id) gid: vec3<u32>) {{\n\
             \x20   let b = gid.x;\n\
             \x20   if (b >= params.batch) {{\n\
             \x20       return;\n\
             \x20   }}\n\
             \x20   let row_base = b * params.dim;\n\
             \x20   var sum_sq: f32 = 0.0;\n\
             \x20   for (var i: u32 = 0u; i < params.dim; i = i + 1u) {{\n\
             \x20       let v = x[row_base + i];\n\
             \x20       sum_sq = sum_sq + v * v;\n\
             \x20   }}\n\
             \x20   row_scale[b] = inverseSqrt(sum_sq / f32(params.dim) + params.eps);\n\
             }}\n"
        );
    }
    let rms_block = if plan.has_rms {
        "    let inv_rms = row_scale[b];"
    } else {
        "    let inv_rms: f32 = 1.0;"
    };

    let pass1_target = if plan.projection_count == 1 {
        "out"
    } else {
        "hidden_buf"
    };
    let pass1_val = wgsl_apply_expr(plan.act1, "acc * params.w1_scale");

    let _ = writeln!(
        shader,
        "@compute @workgroup_size(64)\n\
         fn pass1_w1(@builtin(global_invocation_id) gid: vec3<u32>) {{\n\
         \x20   let idx = gid.x;\n\
         \x20   let total = params.batch * params.hidden;\n\
         \x20   if (idx >= total) {{\n\
         \x20       return;\n\
         \x20   }}\n\
         \x20   let b = idx / params.hidden;\n\
         \x20   let h = idx % params.hidden;\n\
         \x20   let row_base = b * params.dim;\n\
         {rms_block}\n\
         \x20   let w1_words = (params.hidden + 15u) >> 4u;\n\
         \x20   let word_col = h >> 4u;\n\
         \x20   let shift = (h & 15u) * 2u;\n\
         \x20   var acc: f32 = 0.0;\n\
         \x20   for (var r: u32 = 0u; r < params.dim; r = r + 1u) {{\n\
         \x20       let word = w1_packed[r * w1_words + word_col];\n\
         \x20       let w_q = decode_ternary((word >> shift) & 3u);\n\
         \x20       acc = acc + (x[row_base + r] * inv_rms) * w_q;\n\
         \x20   }}\n\
         \x20   {pass1_target}[idx] = {pass1_val};\n\
         }}\n"
    );

    if plan.act1 == Activation::Softmax {
        emit_wgsl_softmax_pass(&mut shader, "pass1_softmax", pass1_target, "params.hidden");
    }

    if plan.projection_count == 2 {
        let pass2_val = wgsl_apply_expr(plan.act2, "out_acc * params.w2_scale");
        let _ = writeln!(
            shader,
            "@compute @workgroup_size(64)\n\
             fn pass2_w2(@builtin(global_invocation_id) gid: vec3<u32>) {{\n\
             \x20   let idx = gid.x;\n\
             \x20   let total = params.batch * params.dim;\n\
             \x20   if (idx >= total) {{\n\
             \x20       return;\n\
             \x20   }}\n\
             \x20   let b = idx / params.dim;\n\
             \x20   let d = idx % params.dim;\n\
             \x20   let h_base = b * params.hidden;\n\
             \x20   let w2_words = (params.dim + 15u) >> 4u;\n\
             \x20   let w2_word_col = d >> 4u;\n\
             \x20   let w2_shift = (d & 15u) * 2u;\n\
             \x20   var out_acc: f32 = 0.0;\n\
             \x20   for (var h: u32 = 0u; h < params.hidden; h = h + 1u) {{\n\
             \x20       let word2 = w2_packed[h * w2_words + w2_word_col];\n\
             \x20       let w2_q = decode_ternary((word2 >> w2_shift) & 3u);\n\
             \x20       out_acc = out_acc + hidden_buf[h_base + h] * w2_q;\n\
             \x20   }}\n\
             \x20   out[idx] = {pass2_val};\n\
             }}\n"
        );

        if plan.act2 == Activation::Softmax {
            emit_wgsl_softmax_pass(&mut shader, "pass2_softmax", "out", "params.dim");
        }
    }

    Ok(shader)
}
