//! WebGPU Shading Language (WGSL) compute shader emitter and validator.

use ahsare_ai_dsl::{AiKernel, PipeOp};

/// Extracts `(has_rms, activation_name, matmul_count)` from an [`AiKernel`] pipeline.
pub(crate) fn inspect_pipeline(kernel: &AiKernel) -> (bool, String, usize) {
    let mut has_rms = false;
    let mut activation: Option<String> = None;
    let mut matmul_count = 0usize;

    for op in &kernel.pipeline {
        match op {
            PipeOp::RmsNorm(_) => has_rms = true,
            PipeOp::MatMulAct {
                activation: act, ..
            } => {
                matmul_count += 1;
                if let Some(a) = act {
                    activation = Some(a.to_ascii_lowercase());
                }
            }
            PipeOp::MatMul { .. } => {
                matmul_count += 1;
            }
            PipeOp::Activation(a) => {
                activation = Some(a.to_ascii_lowercase());
            }
        }
    }

    (
        has_rms,
        activation.unwrap_or_else(|| "silu".to_string()),
        matmul_count,
    )
}

fn wgsl_activation_body(act: &str) -> (&'static str, &'static str) {
    match act {
        "relu" => ("relu", "    return max(v, 0.0);"),
        "gelu" => (
            "gelu",
            "    let c = 0.7978845608;\n    let inner = c * (v + 0.044715 * v * v * v);\n    return 0.5 * v * (1.0 + tanh(inner));",
        ),
        "tanh" => ("tanh", "    return tanh(v);"),
        "sigmoid" => ("sigmoid", "    return 1.0 / (1.0 + exp(-v));"),
        "swish" => ("swish", "    return v / (1.0 + exp(-v));"),
        _ => ("silu", "    return v / (1.0 + exp(-v));"),
    }
}

/// Emits a standalone WebGPU WGSL compute shader (`@compute @workgroup_size(64)`)
/// for the given [`AiKernel`] with zero heap allocation, 2-bit ternary unpacking,
/// RMSNorm, and the kernel's configured activation.
pub fn emit_wgsl_shader(kernel: &AiKernel) -> String {
    let (has_rms, act_raw, matmul_count) = inspect_pipeline(kernel);
    let (act_name, act_body) = wgsl_activation_body(&act_raw);

    let rms_block = if has_rms {
        "\
    var sum_sq: f32 = 0.0;
    for (var i: u32 = 0u; i < params.dim; i = i + 1u) {
        let v = x[row_base + i];
        sum_sq = sum_sq + v * v;
    }
    let inv_rms = inverseSqrt(sum_sq / f32(params.dim) + params.eps);"
    } else {
        "    let inv_rms: f32 = 1.0;"
    };

    let compute_body = if matmul_count <= 1 {
        format!(
            "\
    let total = params.batch * params.hidden;
    if (idx >= total) {{
        return;
    }}
    let b = idx / params.hidden;
    let h = idx % params.hidden;
    let row_base = b * params.dim;
{rms_block}
    let w1_words = (params.hidden + 15u) >> 4u;
    let word_col = h >> 4u;
    let shift = (h & 15u) * 2u;
    var acc: f32 = 0.0;
    for (var r: u32 = 0u; r < params.dim; r = r + 1u) {{
        let word = w1_packed[r * w1_words + word_col];
        let w_q = decode_ternary((word >> shift) & 3u);
        acc = acc + (x[row_base + r] * inv_rms) * w_q;
    }}
    out[idx] = apply_{act_name}(acc * params.w1_scale);"
        )
    } else {
        format!(
            "\
    let total = params.batch * params.dim;
    if (idx >= total) {{
        return;
    }}
    let b = idx / params.dim;
    let d = idx % params.dim;
    let row_base = b * params.dim;
{rms_block}
    let w1_words = (params.hidden + 15u) >> 4u;
    let w2_words = (params.dim + 15u) >> 4u;
    let w2_word_col = d >> 4u;
    let w2_shift = (d & 15u) * 2u;
    var out_acc: f32 = 0.0;
    for (var h: u32 = 0u; h < params.hidden; h = h + 1u) {{
        let w1_word_col = h >> 4u;
        let w1_shift = (h & 15u) * 2u;
        var h_acc: f32 = 0.0;
        for (var r: u32 = 0u; r < params.dim; r = r + 1u) {{
            let word1 = w1_packed[r * w1_words + w1_word_col];
            let w1_q = decode_ternary((word1 >> w1_shift) & 3u);
            h_acc = h_acc + (x[row_base + r] * inv_rms) * w1_q;
        }}
        let h_act = apply_{act_name}(h_acc * params.w1_scale);
        let word2 = w2_packed[h * w2_words + w2_word_col];
        let w2_q = decode_ternary((word2 >> w2_shift) & 3u);
        out_acc = out_acc + h_act * w2_q;
    }}
    out[idx] = out_acc * params.w2_scale;"
        )
    };

    format!(
        "\
// Ahsare WebGPU WGSL Compute Shader
// kernel: {name} | tile_size: {tile_size} | bare: {bare} | noalloc: {noalloc}
// activation: {act_name}

struct Params {{
    batch: u32,
    dim: u32,
    hidden: u32,
    w1_scale: f32,
    w2_scale: f32,
    eps: f32,
}}

@group(0) @binding(0) var<storage, read> x: array<f32>;
@group(0) @binding(1) var<storage, read> w1_packed: array<u32>;
@group(0) @binding(2) var<storage, read> w2_packed: array<u32>;
@group(0) @binding(3) var<storage, read_write> out: array<f32>;
@group(0) @binding(4) var<uniform> params: Params;

fn decode_ternary(code: u32) -> f32 {{
    switch (code & 3u) {{
        case 1u: {{ return 1.0; }}
        case 2u: {{ return -1.0; }}
        default: {{ return 0.0; }}
    }}
}}

fn apply_{act_name}(v: f32) -> f32 {{
{act_body}
}}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {{
    let idx = gid.x;
{compute_body}
}}
",
        name = kernel.name,
        tile_size = kernel.tile_size,
        bare = kernel.bare,
        noalloc = kernel.noalloc,
        act_name = act_name,
        act_body = act_body,
        compute_body = compute_body,
    )
}

/// Pass 1 WGSL shader for `run_wgsl_gpu_benchmark`:
/// computes RMSNorm per row, dots with packed `w1[:, h]`, scales by `w1_scale`,
/// applies SiLU, and writes `hidden[b * hidden + h]`.
pub(crate) const PASS1_RMSNORM_W1_SILU_WGSL: &str = r#"
struct Params {
    batch: u32,
    dim: u32,
    hidden: u32,
    w1_scale: f32,
    w2_scale: f32,
    eps: f32,
}

@group(0) @binding(0) var<storage, read> x: array<f32>;
@group(0) @binding(1) var<storage, read> w1_packed: array<u32>;
@group(0) @binding(2) var<storage, read_write> hidden_buf: array<f32>;
@group(0) @binding(3) var<uniform> params: Params;

fn decode_ternary(code: u32) -> f32 {
    switch (code & 3u) {
        case 1u: { return 1.0; }
        case 2u: { return -1.0; }
        default: { return 0.0; }
    }
}

@compute @workgroup_size(64, 1, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let h = gid.x;
    let b = gid.y;
    if (b >= params.batch || h >= params.hidden) {
        return;
    }

    let row_base = b * params.dim;
    var sum_sq: f32 = 0.0;
    for (var r: u32 = 0u; r < params.dim; r = r + 1u) {
        let v = x[row_base + r];
        sum_sq = sum_sq + v * v;
    }
    let inv_rms = inverseSqrt(sum_sq / f32(params.dim) + params.eps);

    let row_words = (params.hidden + 15u) >> 4u;
    let word_col = h >> 4u;
    let shift = (h & 15u) * 2u;

    var acc: f32 = 0.0;
    for (var r: u32 = 0u; r < params.dim; r = r + 1u) {
        let word = w1_packed[r * row_words + word_col];
        let w_q = decode_ternary((word >> shift) & 3u);
        acc = acc + (x[row_base + r] * inv_rms) * w_q;
    }

    let scaled = acc * params.w1_scale;
    hidden_buf[b * params.hidden + h] = scaled / (1.0 + exp(-scaled));
}
"#;

/// Pass 2 WGSL shader for `run_wgsl_gpu_benchmark`:
/// dots `hidden[b, :]` with packed `w2[:, d]`, scales by `w2_scale`,
/// and writes `out[b * dim + d]`.
pub(crate) const PASS2_W2_PROJ_WGSL: &str = r#"
struct Params {
    batch: u32,
    dim: u32,
    hidden: u32,
    w1_scale: f32,
    w2_scale: f32,
    eps: f32,
}

@group(0) @binding(0) var<storage, read> hidden_buf: array<f32>;
@group(0) @binding(1) var<storage, read> w2_packed: array<u32>;
@group(0) @binding(2) var<storage, read_write> out_buf: array<f32>;
@group(0) @binding(3) var<uniform> params: Params;

fn decode_ternary(code: u32) -> f32 {
    switch (code & 3u) {
        case 1u: { return 1.0; }
        case 2u: { return -1.0; }
        default: { return 0.0; }
    }
}

@compute @workgroup_size(64, 1, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let d = gid.x;
    let b = gid.y;
    if (b >= params.batch || d >= params.dim) {
        return;
    }

    let row_words = (params.dim + 15u) >> 4u;
    let word_col = d >> 4u;
    let shift = (d & 15u) * 2u;
    let h_base = b * params.hidden;

    var acc: f32 = 0.0;
    for (var h: u32 = 0u; h < params.hidden; h = h + 1u) {
        let word = w2_packed[h * row_words + word_col];
        let w_q = decode_ternary((word >> shift) & 3u);
        acc = acc + hidden_buf[h_base + h] * w_q;
    }

    out_buf[b * params.dim + d] = acc * params.w2_scale;
}
"#;
