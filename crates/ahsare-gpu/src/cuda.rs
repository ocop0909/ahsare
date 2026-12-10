//! NVIDIA CUDA `.cu` code generator with shared-memory tiling and add-only ternary arithmetic.

use ahsare_ai_dsl::AiKernel;

use crate::wgsl::inspect_pipeline;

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

fn cuda_activation_fn(act: &str) -> (&'static str, &'static str) {
    match act {
        "relu" => ("relu", "    return v > 0.0f ? v : 0.0f;"),
        "gelu" => (
            "gelu",
            "    const float c = 0.7978845608f;\n    const float inner = c * (v + 0.044715f * v * v * v);\n    return 0.5f * v * (1.0f + tanhf(inner));",
        ),
        "tanh" => ("tanh", "    return tanhf(v);"),
        "sigmoid" => ("sigmoid", "    return 1.0f / (1.0f + expf(-v));"),
        "swish" => ("swish", "    return v / (1.0f + expf(-v));"),
        _ => ("silu", "    return v / (1.0f + expf(-v));"),
    }
}

/// Emits a drop-in NVIDIA CUDA `.cu` source file for the given [`AiKernel`]
/// featuring shared-memory tiling (`__shared__ float tile_buf[...]`),
/// block-level RMSNorm, add-only packed 1.58-bit ternary accumulation,
/// selected activation, and a `launch_ahsare_cuda_{name}` host wrapper
/// with zero heap allocation.
pub fn emit_cuda_kernel(kernel: &AiKernel) -> String {
    let name = sanitize_c_ident(&kernel.name);
    let tile_size = kernel.tile_size.max(1);
    let (has_rms, act_raw, matmul_count) = inspect_pipeline(kernel);
    let (act_name, act_body) = cuda_activation_fn(&act_raw);

    let rms_block = if has_rms {
        "\
    __shared__ float rms_reduce[256];
    float local_sq = 0.0f;
    for (int i = tid; i < dim; i += blockDim.x) {
        const float v = x_row[i];
        local_sq += v * v;
    }
    rms_reduce[tid] = local_sq;
    __syncthreads();
    for (int stride = blockDim.x >> 1; stride > 0; stride >>= 1) {
        if (tid < stride) {
            rms_reduce[tid] += rms_reduce[tid + stride];
        }
        __syncthreads();
    }
    const float inv_rms = rsqrtf(rms_reduce[0] / static_cast<float>(dim) + 1e-5f);"
    } else {
        "    const float inv_rms = 1.0f;"
    };

    let stage_body = if matmul_count <= 1 {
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
            tile_buf[t] = ahsare_activate_{act_name}(acc * w1_scale);
        }}
        __syncthreads();
        for (int t = tid; t < tile_len; t += blockDim.x) {{
            out_row[h0 + t] = tile_buf[t];
        }}
        __syncthreads();
    }}"
        )
    } else {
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
            tile_buf[t] = ahsare_activate_{act_name}(acc * w1_scale);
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
        out_row[d] *= w2_scale;
    }}"
        )
    };

    format!(
        "\
// Ahsare NVIDIA CUDA Kernel (zero heap allocation, SRAM-tiled add-only 1.58-bit ternary)
// kernel: {name} | tile_size: {tile_size} | activation: {act_name}
#include <cuda_runtime.h>
#include <stdint.h>
#include <math.h>

__device__ __forceinline__ float ahsare_add_only_ternary(float acc, float val, uint8_t code) {{
    if (code == 1u) {{
        return acc + val;
    }} else if (code == 2u) {{
        return acc - val;
    }}
    return acc;
}}

__device__ __forceinline__ float ahsare_activate_{act_name}(float v) {{
{act_body}
}}

extern \"C\" __global__ void ahsare_cuda_{name}(
    const float* __restrict__ x,
    const uint8_t* __restrict__ w1_packed,
    const uint8_t* __restrict__ w2_packed,
    float* __restrict__ out,
    int batch,
    int dim,
    int hidden,
    float w1_scale,
    float w2_scale
) {{
    const int b = static_cast<int>(blockIdx.x);
    const int tid = static_cast<int>(threadIdx.x);
    if (b >= batch) {{
        return;
    }}

    __shared__ float tile_buf[{tile_size}];
    const float* __restrict__ x_row = x + b * dim;
{rms_block}
{stage_body}
}}

extern \"C\" void launch_ahsare_cuda_{name}(
    const float* x,
    const uint8_t* w1_packed,
    const uint8_t* w2_packed,
    float* out,
    int batch,
    int dim,
    int hidden,
    float w1_scale,
    float w2_scale,
    cudaStream_t stream
) {{
    if (batch <= 0 || dim <= 0 || hidden <= 0) {{
        return;
    }}
    const dim3 grid(static_cast<unsigned int>(batch), 1u, 1u);
    const dim3 block(256u, 1u, 1u);
    ahsare_cuda_{name}<<<grid, block, 0, stream>>>(
        x, w1_packed, w2_packed, out, batch, dim, hidden, w1_scale, w2_scale
    );
}}
"
    )
}
