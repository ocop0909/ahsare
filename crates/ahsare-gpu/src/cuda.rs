//! NVIDIA CUDA `.cu` code generator with shared-memory tiling and add-only ternary arithmetic.

use std::fmt::Write as _;

use ahsare_ai_dsl::{is_literal_dim, Activation, AiKernel, TensorIr};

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

/// Threads per block used by the generated launch wrapper. The in-kernel tree reductions
/// (`rms_reduce`, `smem`) are sized for exactly this many threads and need a power of two.
const CUDA_BLOCK_THREADS: usize = 256;

/// Default per-block shared-memory ceiling on every CUDA-capable device (48 KiB). Larger
/// opt-in ceilings exist on newer hardware, but the generated code never requests them.
const CUDA_SHARED_MEMORY_BYTES: usize = 48 * 1024;

/// Static shared memory the kernel always reserves besides `tile_buf`: the RMS reduction
/// scratch and the softmax reduction scratch, one `float` per thread each.
const CUDA_REDUCTION_SMEM_BYTES: usize = 2 * CUDA_BLOCK_THREADS * std::mem::size_of::<f32>();

/// Emits the launch-time checks that tie the runtime `batch`/`dim`/`hidden` arguments to the
/// kernel signature: literal dimensions must match exactly and a symbol that is used for two
/// roles forces both arguments to be equal.
fn cuda_signature_guards(ir: &TensorIr) -> String {
    let roles = [
        ("batch", ir.batch_symbol.as_str()),
        ("dim", ir.dim_symbol.as_str()),
        ("hidden", ir.hidden_symbol.as_str()),
    ];
    let mut guards = String::new();
    for (var, symbol) in roles {
        if is_literal_dim(symbol) {
            let _ = writeln!(
                guards,
                "    if ({var} != {symbol}) {{\n        return static_cast<int>(cudaErrorInvalidValue);\n    }}"
            );
        }
    }
    for i in 0..roles.len() {
        for j in (i + 1)..roles.len() {
            let (var_a, sym_a) = roles[i];
            let (var_b, sym_b) = roles[j];
            if sym_a == sym_b && !is_literal_dim(sym_a) {
                let _ = writeln!(
                    guards,
                    "    if ({var_a} != {var_b}) {{\n        return static_cast<int>(cudaErrorInvalidValue);\n    }}"
                );
            }
        }
    }
    guards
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
///
/// The wrapper returns `0` on success and a `cudaError_t` value otherwise: it rejects null
/// pointers, non-positive sizes, sizes that contradict the kernel signature (literal
/// dimensions, one symbol used for two roles), a hidden row that does not fit the dynamic
/// shared memory of the softmax-first path, and any error the launch itself reports.
/// A `@tile` size that cannot fit in CUDA shared memory is rejected at emission time.
pub fn emit_cuda_kernel(kernel: &AiKernel) -> Result<String, GpuError> {
    let (ir, plan) = inspect_kernel_pipeline(kernel)?;
    let name = sanitize_c_ident(&ir.name);
    let tile_size = ir.tile_size.max(1);

    let tile_bytes = tile_size
        .checked_mul(std::mem::size_of::<f32>())
        .filter(|bytes| *bytes <= CUDA_SHARED_MEMORY_BYTES - CUDA_REDUCTION_SMEM_BYTES)
        .ok_or_else(|| {
            GpuError::UnsupportedPipeline(format!(
                "@tile({tile_size}) does not fit the {CUDA_SHARED_MEMORY_BYTES}-byte CUDA shared-memory budget \
                 (at most {} elements after the reduction scratch)",
                (CUDA_SHARED_MEMORY_BYTES - CUDA_REDUCTION_SMEM_BYTES) / std::mem::size_of::<f32>()
            ))
        })?;
    // Floats left for the dynamically sized hidden row of the softmax-first two-projection path.
    let dynamic_smem_floats = (CUDA_SHARED_MEMORY_BYTES - CUDA_REDUCTION_SMEM_BYTES - tile_bytes)
        / std::mem::size_of::<f32>();

    let mut cu = String::with_capacity(6144);
    let _ = writeln!(
        cu,
        "// Ahsare NVIDIA CUDA Kernel (zero heap allocation, SRAM-tiled add-only 1.58-bit ternary)\n\
         // kernel: {name} | tile_size: {tile_size} | projections: {projs} | act1: {act1} | act2: {act2}\n\
         // dims: batch={batch_sym} dim={dim_sym} hidden={hidden_sym} | output: out[batch * {out_cols}]\n\
         // launch: one block per batch row, {CUDA_BLOCK_THREADS} threads per block (the reductions need this\n\
         // power-of-two block size). Always call launch_ahsare_cuda_{name}; it returns 0 on success\n\
         // or a cudaError_t value when the arguments or the device reject the launch.\n\
         #include <cuda_runtime.h>\n\
         #include <stddef.h>\n\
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
        batch_sym = ir.batch_symbol,
        dim_sym = ir.dim_symbol,
        hidden_sym = ir.hidden_symbol,
        out_cols = if plan.projection_count == 1 { "hidden" } else { "dim" },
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

    let needs_softmax = plan.act1 == Activation::Softmax
        || (plan.projection_count == 2 && plan.act2 == Activation::Softmax);
    if needs_softmax {
        let _ = writeln!(cu, "{CUDA_SOFTMAX_ROW_FN}");
    }

    let rms_block = if plan.has_rms {
        format!(
            "\
    __shared__ float rms_reduce[{CUDA_BLOCK_THREADS}];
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
    float* __restrict__ out_row = out + static_cast<size_t>(b) * static_cast<size_t>(hidden);
    const size_t w1_row_bytes = (static_cast<size_t>(hidden) + 3u) >> 2;
    for (int h0 = 0; h0 < hidden; h0 += {tile_size}) {{
        const int rem = hidden - h0;
        const int tile_len = rem < {tile_size} ? rem : {tile_size};
        for (int t = tid; t < tile_len; t += blockDim.x) {{
            const int h = h0 + t;
            float acc = 0.0f;
            for (int r = 0; r < dim; ++r) {{
                const float x_norm = x_row[r] * inv_rms;
                const uint8_t packed_byte = w1_packed[static_cast<size_t>(r) * w1_row_bytes + static_cast<size_t>(h >> 2)];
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
    float* __restrict__ out_row = out + static_cast<size_t>(b) * static_cast<size_t>(dim);
    const size_t w1_row_bytes = (static_cast<size_t>(hidden) + 3u) >> 2;
    const size_t w2_row_bytes = (static_cast<size_t>(dim) + 3u) >> 2;

    for (int h = tid; h < hidden; h += blockDim.x) {{
        float acc = 0.0f;
        for (int r = 0; r < dim; ++r) {{
            const float x_norm = x_row[r] * inv_rms;
            const uint8_t packed_byte = w1_packed[static_cast<size_t>(r) * w1_row_bytes + static_cast<size_t>(h >> 2)];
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
            const uint8_t packed_byte = w2_packed[static_cast<size_t>(h) * w2_row_bytes + static_cast<size_t>(d >> 2)];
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
    float* __restrict__ out_row = out + static_cast<size_t>(b) * static_cast<size_t>(dim);
    for (int d = tid; d < dim; d += blockDim.x) {{
        out_row[d] = 0.0f;
    }}
    __syncthreads();

    const size_t w1_row_bytes = (static_cast<size_t>(hidden) + 3u) >> 2;
    const size_t w2_row_bytes = (static_cast<size_t>(dim) + 3u) >> 2;

    for (int h0 = 0; h0 < hidden; h0 += {tile_size}) {{
        const int rem = hidden - h0;
        const int tile_len = rem < {tile_size} ? rem : {tile_size};
        for (int t = tid; t < tile_len; t += blockDim.x) {{
            const int h = h0 + t;
            float acc = 0.0f;
            for (int r = 0; r < dim; ++r) {{
                const float x_norm = x_row[r] * inv_rms;
                const uint8_t packed_byte = w1_packed[static_cast<size_t>(r) * w1_row_bytes + static_cast<size_t>(h >> 2)];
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
                const uint8_t packed_byte = w2_packed[static_cast<size_t>(h) * w2_row_bytes + static_cast<size_t>(d >> 2)];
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

    let softmax_first = plan.projection_count == 2 && plan.act1 == Activation::Softmax;
    let launch_smem = if softmax_first {
        "static_cast<size_t>(hidden) * sizeof(float)"
    } else {
        "0"
    };
    let mut launch_guards = cuda_signature_guards(&ir);
    if plan.projection_count == 2 {
        launch_guards.push_str(
            "    if (w2_packed == nullptr) {\n        return static_cast<int>(cudaErrorInvalidValue);\n    }\n",
        );
    }
    if softmax_first {
        let _ = writeln!(
            launch_guards,
            "    // The hidden row lives in dynamic shared memory; larger rows cannot be launched.\n\
             \x20   if (hidden > {dynamic_smem_floats}) {{\n\
             \x20       return static_cast<int>(cudaErrorInvalidConfiguration);\n\
             \x20   }}"
        );
    }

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
         \x20   const float* __restrict__ x_row = x + static_cast<size_t>(b) * static_cast<size_t>(dim);\n\
         {rms_block}\n\
         {stage_body}\n\
         }}\n\
         \n\
         extern \"C\" int launch_ahsare_cuda_{name}(\n\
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
         \x20   if (x == nullptr || w1_packed == nullptr || out == nullptr) {{\n\
         \x20       return static_cast<int>(cudaErrorInvalidValue);\n\
         \x20   }}\n\
         \x20   if (batch <= 0 || dim <= 0 || hidden <= 0) {{\n\
         \x20       return static_cast<int>(cudaErrorInvalidValue);\n\
         \x20   }}\n\
         {launch_guards}\
         \x20   const dim3 grid(static_cast<unsigned int>(batch), 1u, 1u);\n\
         \x20   const dim3 block({CUDA_BLOCK_THREADS}u, 1u, 1u);\n\
         \x20   ahsare_cuda_{name}<<<grid, block, {launch_smem}, stream>>>(\n\
         \x20       x, w1_packed, w2_packed, out, batch, dim, hidden, w1_scale, w2_scale\n\
         \x20   );\n\
         \x20   return static_cast<int>(cudaGetLastError());\n\
         }}"
    );

    Ok(cu)
}
