//! NVIDIA CUDA `.cu` code generator with shared-memory tiling and add-only ternary arithmetic.

use std::fmt::Write as _;

use ahsare_ai_dsl::{Activation, AiKernel};

use crate::wgsl::inspect_kernel_pipeline;
use crate::GpuError;

fn sanitize_c_ident(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    if out.is_empty() {
        out.push_str("kernel");
    }
    out
}

fn cuda_activation_helper(act: Activation) -> Option<(&'static str, &'static str)> {
    match act {
        Activation::Identity => Some(("identity", "    return v;")),
        Activation::Relu => Some(("relu", "    return v > 0.0f ? v : 0.0f;")),
        Activation::Silu => Some(("silu", "    return v / (1.0f + expf(-v));")),
        Activation::Gelu => Some((
            "gelu",
            "    const float c = 0.7978845608f;\n    const float inner = c * (v + 0.044715f * v * v * v);\n    return 0.5f * v * (1.0f + tanhf(inner));",
        )),
        Activation::Tanh => Some(("tanh", "    return tanhf(v);")),
        Activation::Sigmoid => Some(("sigmoid", "    return 1.0f / (1.0f + expf(-v));")),
        Activation::Softmax => None,
    }
}

fn cuda_apply_expr(act: Activation, expr: &str) -> String {
    match cuda_activation_helper(act) {
        Some((name, _)) => format!("ahsare_activate_{name}({expr})"),
        None => expr.to_string(),
    }
}

const CUDA_SOFTMAX_ROW_FN: &str = r#"__device__ __forceinline__ void ahsare_cuda_softmax_row(
    float* __restrict__ row,
    int len,
    int tid
) {
    __shared__ float smem[256];
    float local_max = -INFINITY;
    for (int i = tid; i < len; i += blockDim.x) {
        const float v = row[i];
        if (v > local_max) {
            local_max = v;
        }
    }
    smem[tid] = local_max;
    __syncthreads();
    for (int stride = blockDim.x >> 1; stride > 0; stride >>= 1) {
        if (tid < stride) {
            if (smem[tid + stride] > smem[tid]) {
                smem[tid] = smem[tid + stride];
            }
        }
        __syncthreads();
    }
    const float row_max = smem[0];
    __syncthreads();

    float local_sum = 0.0f;
    for (int i = tid; i < len; i += blockDim.x) {
        const float e = expf(row[i] - row_max);
        row[i] = e;
        local_sum += e;
    }
    smem[tid] = local_sum;
    __syncthreads();
    for (int stride = blockDim.x >> 1; stride > 0; stride >>= 1) {
        if (tid < stride) {
            smem[tid] += smem[tid + stride];
        }
        __syncthreads();
    }
    const float sum_exp = smem[0];
    __syncthreads();

    if (sum_exp > 0.0f) {
        const float inv_sum = 1.0f / sum_exp;
        for (int i = tid; i < len; i += blockDim.x) {
            row[i] *= inv_sum;
        }
    }
    __syncthreads();
}
"#;

/// Emits a drop-in NVIDIA CUDA `.cu` source file for the given [`AiKernel`]
/// lowered from [`TensorIr`], featuring shared-memory tiling (`__shared__ float tile_buf[...]`),
/// block-level RMSNorm, add-only packed 1.58-bit ternary accumulation,
/// row-wise shared-memory softmax (`ahsare_cuda_softmax_row`), exact sequential
/// `act1` and `act2` activations, and a `launch_ahsare_cuda_{name}` host wrapper
/// with zero heap allocation.
pub fn emit_cuda_kernel(kernel: &AiKernel) -> Result<String, GpuError> {
    let (ir, plan) = inspect_kernel_pipeline(kernel)?;
    let name = sanitize_c_ident(&ir.name);
    let tile_size = ir.tile_size.max(1);

    let mut cu = String::with_capacity(6144);
    let _ = writeln!(
        cu,
        "// Ahsare NVIDIA CUDA Kernel (zero heap allocation, SRAM-tiled add-only 1.58-bit ternary)\n\
         // kernel: {name} | tile_size: {tile_size} | projections: {projs} | act1: {act1} | act2: {act2}\n\
         #include <cuda_runtime.h>\n\
         #include <stdint.h>\n\
         #include <math.h>\n\
         \n\
         __device__ __forceinline__ float ahsare_add_only_ternary(float acc, float val, uint8_t code) {{\n\
         \x20   if (code == 1u) {{\n\
         \x20       return acc + val;\n\
         \x20   }} else if (code == 2u) {{\n\
         \x20       return acc - val;\n\
         \x20   }}\n\
         \x20   return acc;\n\
         }}\n",
        projs = plan.projection_count,
        act1 = plan.act1,
        act2 = plan.act2,
    );

    let mut emitted_acts = Vec::with_capacity(2);
    if let Some((act_name, act_body)) = cuda_activation_helper(plan.act1) {
        emitted_acts.push(act_name);
        let _ = writeln!(
            cu,
            "__device__ __forceinline__ float ahsare_activate_{act_name}(float v) {{\n{act_body}\n}}\n"
        );
    }
    if plan.projection_count == 2 {
        if let Some((act_name, act_body)) = cuda_activation_helper(plan.act2) {
            if !emitted_acts.contains(&act_name) {
                let _ = writeln!(
                    cu,
                    "__device__ __forceinline__ float ahsare_activate_{act_name}(float v) {{\n{act_body}\n}}\n"
                );
            }
        }
    }

    let needs_softmax =
        plan.act1 == Activation::Softmax || (plan.projection_count == 2 && plan.act2 == Activation::Softmax);
    if needs_softmax {
        let _ = writeln!(cu, "{CUDA_SOFTMAX_ROW_FN}");
    }

    let rms_block = if plan.has_rms {
        format!(
            "\
    __shared__ float rms_reduce[256];
    float local_sq = 0.0f;
    for (int i = tid; i < dim; i += blockDim.x) {{
        const float v = x_row[i];
        local_sq += v * v;
    }}
    rms_reduce[tid] = local_sq;
    __syncthreads();
    for (int stride = blockDim.x >> 1; stride > 0; stride >>= 1) {{
        if (tid < stride) {{
            rms_reduce[tid] += rms_reduce[tid + stride];
        }}
        __syncthreads();
    }}
    const float inv_rms = rsqrtf(rms_reduce[0] / static_cast<float>(dim) + {eps:.6e}f);",
            eps = plan.rms_eps
        )
    } else {
        "    const float inv_rms = 1.0f;".to_string()
    };

    let act1_expr = cuda_apply_expr(plan.act1, "acc * w1_scale");
    let stage_body = if plan.projection_count == 1 {
        let post_softmax = if plan.act1 == Activation::Softmax {
            "\n    ahsare_cuda_softmax_row(out_row, hidden, tid);"
        } else {
            ""
        };
        format!(
            "\
    (void)w2_packed;
    (void)w2_scale;
    float* __restrict__ out_row = out + b * hidden;
    const int w1_row_bytes = (hidden + 3) >> 2;
    for (int h0 = 0; h0 < hidden; h0 += {tile_size}) {{
        const int rem = hidden - h0;
        const int tile_len = rem < {tile_size} ? rem : {tile_size};
        for (int t = tid; t < tile_len; t += blockDim.x) {{
            const int h = h0 + t;
            float acc = 0.0f;
            for (int r = 0; r < dim; ++r) {{
                const float x_norm = x_row[r] * inv_rms;
                const uint8_t packed_byte = w1_packed[r * w1_row_bytes + (h >> 2)];
                const uint8_t code = (packed_byte >> ((h & 3) * 2)) & 0x03u;
                acc = ahsare_add_only_ternary(acc, x_norm, code);
            }}
            tile_buf[t] = {act1_expr};
        }}
        __syncthreads();
        for (int t = tid; t < tile_len; t += blockDim.x) {{
            out_row[h0 + t] = tile_buf[t];
        }}
        __syncthreads();
    }}{post_softmax}"
        )
    } else if plan.act1 == Activation::Softmax {
        let act2_expr = cuda_apply_expr(plan.act2, "acc * w2_scale");
        let post_softmax = if plan.act2 == Activation::Softmax {
            "\n    __syncthreads();\n    ahsare_cuda_softmax_row(out_row, dim, tid);"
        } else {
            ""
        };
        format!(
            "\
    (void)tile_buf;
    extern __shared__ float hidden_smem[];
    float* __restrict__ out_row = out + b * dim;
    const int w1_row_bytes = (hidden + 3) >> 2;
    const int w2_row_bytes = (dim + 3) >> 2;

    for (int h = tid; h < hidden; h += blockDim.x) {{
        float acc = 0.0f;
        for (int r = 0; r < dim; ++r) {{
            const float x_norm = x_row[r] * inv_rms;
            const uint8_t packed_byte = w1_packed[r * w1_row_bytes + (h >> 2)];
            const uint8_t code = (packed_byte >> ((h & 3) * 2)) & 0x03u;
            acc = ahsare_add_only_ternary(acc, x_norm, code);
        }}
        hidden_smem[h] = acc * w1_scale;
    }}
    __syncthreads();
    ahsare_cuda_softmax_row(hidden_smem, hidden, tid);

    for (int d = tid; d < dim; d += blockDim.x) {{
        float acc = 0.0f;
        for (int h = 0; h < hidden; ++h) {{
            const uint8_t packed_byte = w2_packed[h * w2_row_bytes + (d >> 2)];
            const uint8_t code = (packed_byte >> ((d & 3) * 2)) & 0x03u;
            acc = ahsare_add_only_ternary(acc, hidden_smem[h], code);
        }}
        out_row[d] = {act2_expr};
    }}{post_softmax}"
        )
    } else {
        let act2_expr = cuda_apply_expr(plan.act2, "out_row[d] * w2_scale");
        let post_softmax = if plan.act2 == Activation::Softmax {
            "\n    __syncthreads();\n    ahsare_cuda_softmax_row(out_row, dim, tid);"
        } else {
            ""
        };
        format!(
            "\
    float* __restrict__ out_row = out + b * dim;
    for (int d = tid; d < dim; d += blockDim.x) {{
        out_row[d] = 0.0f;
    }}
    __syncthreads();

    const int w1_row_bytes = (hidden + 3) >> 2;
    const int w2_row_bytes = (dim + 3) >> 2;

    for (int h0 = 0; h0 < hidden; h0 += {tile_size}) {{
        const int rem = hidden - h0;
        const int tile_len = rem < {tile_size} ? rem : {tile_size};
        for (int t = tid; t < tile_len; t += blockDim.x) {{
            const int h = h0 + t;
            float acc = 0.0f;
            for (int r = 0; r < dim; ++r) {{
                const float x_norm = x_row[r] * inv_rms;
                const uint8_t packed_byte = w1_packed[r * w1_row_bytes + (h >> 2)];
                const uint8_t code = (packed_byte >> ((h & 3) * 2)) & 0x03u;
                acc = ahsare_add_only_ternary(acc, x_norm, code);
            }}
            tile_buf[t] = {act1_expr};
        }}
        __syncthreads();

        for (int d = tid; d < dim; d += blockDim.x) {{
            float acc = 0.0f;
            for (int t = 0; t < tile_len; ++t) {{
                const int h = h0 + t;
                const uint8_t packed_byte = w2_packed[h * w2_row_bytes + (d >> 2)];
                const uint8_t code = (packed_byte >> ((d & 3) * 2)) & 0x03u;
                acc = ahsare_add_only_ternary(acc, tile_buf[t], code);
            }}
            out_row[d] += acc;
        }}
        __syncthreads();
    }}

    for (int d = tid; d < dim; d += blockDim.x) {{
        out_row[d] = {act2_expr};
    }}{post_softmax}"
        )
    };

    let launch_smem = if plan.projection_count == 2 && plan.act1 == Activation::Softmax {
        "static_cast<size_t>(hidden) * sizeof(float)"
    } else {
        "0"
    };

    let _ = writeln!(
        cu,
        "extern \"C\" __global__ void ahsare_cuda_{name}(\n\
         \x20   const float* __restrict__ x,\n\
         \x20   const uint8_t* __restrict__ w1_packed,\n\
         \x20   const uint8_t* __restrict__ w2_packed,\n\
         \x20   float* __restrict__ out,\n\
         \x20   int batch,\n\
         \x20   int dim,\n\
         \x20   int hidden,\n\
         \x20   float w1_scale,\n\
         \x20   float w2_scale\n\
         ) {{\n\
         \x20   const int b = static_cast<int>(blockIdx.x);\n\
         \x20   const int tid = static_cast<int>(threadIdx.x);\n\
         \x20   if (b >= batch) {{\n\
         \x20       return;\n\
         \x20   }}\n\
         \n\
         \x20   __shared__ float tile_buf[{tile_size}];\n\
         \x20   const float* __restrict__ x_row = x + b * dim;\n\
         {rms_block}\n\
         {stage_body}\n\
         }}\n\
         \n\
         extern \"C\" void launch_ahsare_cuda_{name}(\n\
         \x20   const float* x,\n\
         \x20   const uint8_t* w1_packed,\n\
         \x20   const uint8_t* w2_packed,\n\
         \x20   float* out,\n\
         \x20   int batch,\n\
         \x20   int dim,\n\
         \x20   int hidden,\n\
         \x20   float w1_scale,\n\
         \x20   float w2_scale,\n\
         \x20   cudaStream_t stream\n\
         ) {{\n\
         \x20   if (batch <= 0 || dim <= 0 || hidden <= 0) {{\n\
         \x20       return;\n\
         \x20   }}\n\
         \x20   const dim3 grid(static_cast<unsigned int>(batch), 1u, 1u);\n\
         \x20   const dim3 block(256u, 1u, 1u);\n\
         \x20   ahsare_cuda_{name}<<<grid, block, {launch_smem}, stream>>>(\n\
         \x20       x, w1_packed, w2_packed, out, batch, dim, hidden, w1_scale, w2_scale\n\
         \x20   );\n\
         }}"
    );

    Ok(cu)
}
