//! Phase 4 Model Context Protocol (MCP) Server for AI Coding Agents (`stdio` JSON-RPC 2.0).

use std::fmt::Write as _;
use std::hint::black_box;
use std::io::{self, BufRead, Write};
use std::time::Instant;

use ahsare_ai_dsl::{
    compare_tokens, emit_bare_metal_c, parse_ai_kernel, verify_shapes, PYTORCH_FFN_REF,
};
use ahsare_gpu::{emit_cuda_kernel, emit_wgsl_shader};
use ahsare_matrix::{active_simd_backend, BitMat158, DenseMatF32, LowRankMat};
use ahsare_safetensors::{quantize_safetensors_to_t158, write_demo_safetensors};
use serde_json::{json, Value};

/// MCP protocol version supported by this server.
pub const MCP_PROTOCOL_VERSION: &str = "2024-11-05";

/// Benchmark iterations per matrix representation in `ahsare_benchmark_matrix`.
const MCP_BENCH_ITERS: usize = 20;
const MCP_BENCH_WARMUP: usize = 2;

/// Processes a single newline-delimited JSON-RPC 2.0 line for the MCP `stdio` server.
///
/// Returns `None` for blank lines or JSON-RPC notifications (requests without an `id`,
/// such as `notifications/initialized`). Returns `Some(json_line)` for requests and errors.
pub fn handle_jsonrpc_line(line: &str) -> Option<String> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }

    let req: Value = match serde_json::from_str(trimmed) {
        Ok(v) => v,
        Err(err) => {
            return Some(jsonrpc_error(
                Value::Null,
                -32700,
                &format!("Parse error: {err}"),
            ));
        }
    };

    if !req.is_object() {
        return Some(jsonrpc_error(
            Value::Null,
            -32600,
            "Invalid Request: JSON-RPC message must be an object",
        ));
    }

    let id = req.get("id").cloned();

    // Validate jsonrpc version field if present (must be "2.0").
    match req.get("jsonrpc").and_then(Value::as_str) {
        Some("2.0") => {}
        _ => {
            return id.map(|req_id| {
                jsonrpc_error(req_id, -32600, "Invalid Request: missing or invalid jsonrpc \"2.0\"")
            });
        }
    }

    let method = match req.get("method").and_then(Value::as_str) {
        Some(m) => m,
        None => {
            return Some(jsonrpc_error(
                id.unwrap_or(Value::Null),
                -32600,
                "Invalid Request: missing string 'method'",
            ));
        }
    };

    // JSON-RPC 2.0 notifications omit `id` and must receive no response.
    let req_id = match id {
        Some(v) => v,
        None => return None,
    };

    if method.starts_with("notifications/") {
        return None;
    }

    let params = req.get("params");

    let response = match method {
        "initialize" => handle_initialize(req_id),
        "tools/list" => handle_tools_list(req_id),
        "tools/call" => handle_tools_call(req_id, params),
        other => jsonrpc_error(
            req_id,
            -32601,
            &format!("Method not found: {other}"),
        ),
    };

    Some(response)
}

/// Runs the blocking `stdio` MCP JSON-RPC 2.0 event loop, reading lines from `stdin`
/// and flushing responses immediately to `stdout`.
pub fn run_stdio_server() -> io::Result<()> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = stdout.lock();

    for line_res in stdin.lock().lines() {
        let line = line_res?;
        if let Some(resp) = handle_jsonrpc_line(&line) {
            writeln!(out, "{resp}")?;
            out.flush()?;
        }
    }
    Ok(())
}

fn jsonrpc_ok(id: Value, result: Value) -> String {
    serde_json::to_string(&json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result,
    }))
    .expect("JSON-RPC response serialization must succeed")
}

fn jsonrpc_error(id: Value, code: i64, message: &str) -> String {
    serde_json::to_string(&json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message,
        },
    }))
    .expect("JSON-RPC error serialization must succeed")
}

fn mcp_tool_result(text: String, is_error: bool) -> Value {
    json!({
        "content": [
            {
                "type": "text",
                "text": text,
            }
        ],
        "isError": is_error,
    })
}

fn handle_initialize(id: Value) -> String {
    let result = json!({
        "protocolVersion": MCP_PROTOCOL_VERSION,
        "capabilities": {
            "tools": {},
        },
        "serverInfo": {
            "name": "ahsare-mcp",
            "version": env!("CARGO_PKG_VERSION"),
        },
    });
    jsonrpc_ok(id, result)
}

fn handle_tools_list(id: Value) -> String {
    let result = json!({
        "tools": [
            {
                "name": "ahsare_verify_kernel",
                "description": "Parses Ahsare AI-DSL kernel, proves symbolic tensor shapes, computes subword token savings vs PyTorch/Triton, and reports tile SRAM footprint.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "source": {
                            "type": "string",
                            "description": "Ahsare AI-DSL kernel source code",
                        },
                    },
                    "required": ["source"],
                },
            },
            {
                "name": "ahsare_compile_kernel",
                "description": "Shape-verifies an Ahsare AI-DSL kernel and emits bare-metal C99/SIMD, WGSL compute shader, or CUDA .cu code.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "source": {
                            "type": "string",
                            "description": "Ahsare AI-DSL kernel source code",
                        },
                        "target": {
                            "type": "string",
                            "enum": ["c99", "wgsl", "cuda"],
                            "description": "Code generation target: c99, wgsl, or cuda",
                        },
                    },
                    "required": ["source", "target"],
                },
            },
            {
                "name": "ahsare_benchmark_matrix",
                "description": "Benchmarks DenseMatF32 vs BitMat158::matmul_tmac_simd vs LowRankMat (20 timed iterations) and reports RAM reduction, latency in microseconds, active SIMD backend, and cosine similarity.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "batch": {
                            "type": "integer",
                            "minimum": 1,
                            "description": "Batch size (B)",
                        },
                        "dim": {
                            "type": "integer",
                            "minimum": 1,
                            "description": "Model embedding dimension (D)",
                        },
                        "hidden": {
                            "type": "integer",
                            "minimum": 1,
                            "description": "FFN hidden dimension (H)",
                        },
                        "rank": {
                            "type": "integer",
                            "minimum": 1,
                            "description": "Low-rank factorization rank (r <= min(dim, hidden))",
                        },
                    },
                    "required": ["batch", "dim", "hidden", "rank"],
                },
            },
            {
                "name": "ahsare_quantize_safetensors",
                "description": "Quantizes a Hugging Face .safetensors model file (or \"demo\" for built-in [128,256] LLaMA/Qwen MLP) to 1.58-bit BitMat158 and reports layer-by-layer RAM reduction and T-MAC cosine similarity.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "path": {
                            "type": "string",
                            "description": "Path to .safetensors file, or \"demo\" for built-in MLP [128,256]",
                        },
                    },
                    "required": ["path"],
                },
            },
        ],
    });

    jsonrpc_ok(id, result)
}

fn handle_tools_call(id: Value, params: Option<&Value>) -> String {
    let Some(params_obj) = params.filter(|v| v.is_object()) else {
        return jsonrpc_error(id, -32602, "Invalid params: expected params object");
    };

    let Some(tool_name) = params_obj.get("name").and_then(Value::as_str) else {
        return jsonrpc_error(id, -32602, "Invalid params: missing tool 'name'");
    };

    let empty_args = Value::Object(serde_json::Map::new());
    let args = match params_obj.get("arguments") {
        Some(v) if v.is_object() => v,
        Some(_) => {
            return jsonrpc_error(id, -32602, "Invalid params: 'arguments' must be an object");
        }
        None => &empty_args,
    };

    let tool_res = match tool_name {
        "ahsare_verify_kernel" => tool_verify_kernel(args),
        "ahsare_compile_kernel" => tool_compile_kernel(args),
        "ahsare_benchmark_matrix" => tool_benchmark_matrix(args),
        "ahsare_quantize_safetensors" => tool_quantize_safetensors(args),
        unknown => {
            return jsonrpc_error(id, -32602, &format!("Unknown tool: {unknown}"));
        }
    };

    jsonrpc_ok(id, tool_res)
}

fn tool_verify_kernel(args: &Value) -> Value {
    let Some(source) = args.get("source").and_then(Value::as_str) else {
        return mcp_tool_result("Missing required string argument 'source'".into(), true);
    };

    let kernel = match parse_ai_kernel(source) {
        Ok(k) => k,
        Err(e) => return mcp_tool_result(format!("AI-DSL parse error: {e}"), true),
    };

    let proof = match verify_shapes(&kernel) {
        Ok(p) => p,
        Err(e) => return mcp_tool_result(format!("Shape verification error: {e}"), true),
    };

    let tokens = compare_tokens(PYTORCH_FFN_REF, source);
    let tile_sram_bytes = kernel.tile_size * std::mem::size_of::<f32>();

    let mut text = String::new();
    let _ = writeln!(text, "Kernel Verified: {} (verified={})", kernel.name, proof.verified);
    let _ = writeln!(
        text,
        "Directives: bare={}, noalloc={}, tile_size={} ({} bytes f32 SRAM)",
        kernel.bare, kernel.noalloc, kernel.tile_size, tile_sram_bytes
    );
    let _ = writeln!(text, "Symbolic Dims: [{}]", kernel.symbolic_dims.join(", "));
    let _ = writeln!(
        text,
        "Token Savings vs PyTorch: pytorch={} tokens, ahsare={} tokens, saved={} ({:.2}%)",
        tokens.pytorch_tokens, tokens.ahsare_tokens, tokens.saved_tokens, tokens.savings_percent
    );
    let _ = writeln!(text, "Symbolic Proof Stages ({}):", proof.steps.len());
    for (idx, step) in proof.steps.iter().enumerate() {
        let _ = writeln!(text, "  {}. {}", idx + 1, step);
    }
    let _ = write!(text, "Proof Hash: {}", hex_encode(&proof.proof_hash));

    mcp_tool_result(text, false)
}

fn tool_compile_kernel(args: &Value) -> Value {
    let Some(source) = args.get("source").and_then(Value::as_str) else {
        return mcp_tool_result("Missing required string argument 'source'".into(), true);
    };
    let Some(target) = args.get("target").and_then(Value::as_str) else {
        return mcp_tool_result("Missing required string argument 'target'".into(), true);
    };

    let kernel = match parse_ai_kernel(source) {
        Ok(k) => k,
        Err(e) => return mcp_tool_result(format!("AI-DSL parse error: {e}"), true),
    };

    if let Err(e) = verify_shapes(&kernel) {
        return mcp_tool_result(format!("Shape verification failed: {e}"), true);
    }

    let emitted = match target.to_ascii_lowercase().as_str() {
        "c99" => emit_bare_metal_c(&kernel),
        "wgsl" => emit_wgsl_shader(&kernel),
        "cuda" => emit_cuda_kernel(&kernel),
        other => {
            return mcp_tool_result(
                format!("Unsupported target '{other}': expected 'c99', 'wgsl', or 'cuda'"),
                true,
            );
        }
    };

    mcp_tool_result(emitted, false)
}

fn get_positive_usize(args: &Value, key: &str) -> Option<usize> {
    args.get(key)
        .and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok())
        .filter(|&v| v >= 1)
}

fn tool_benchmark_matrix(args: &Value) -> Value {
    let Some(batch) = get_positive_usize(args, "batch") else {
        return mcp_tool_result("Argument 'batch' must be a positive integer >= 1".into(), true);
    };
    let Some(dim) = get_positive_usize(args, "dim") else {
        return mcp_tool_result("Argument 'dim' must be a positive integer >= 1".into(), true);
    };
    let Some(hidden) = get_positive_usize(args, "hidden") else {
        return mcp_tool_result("Argument 'hidden' must be a positive integer >= 1".into(), true);
    };
    let Some(rank) = get_positive_usize(args, "rank") else {
        return mcp_tool_result("Argument 'rank' must be a positive integer >= 1".into(), true);
    };

    if rank > dim.min(hidden) {
        return mcp_tool_result(
            format!(
                "Invalid rank {rank}: must satisfy 1 <= rank <= min(dim, hidden) ({})",
                dim.min(hidden)
            ),
            true,
        );
    }

    let dense_w1 = DenseMatF32::deterministic_init(dim, hidden, 42);
    let dense_w2 = DenseMatF32::deterministic_init(hidden, dim, 43);
    let x = DenseMatF32::deterministic_init(batch, dim, 7).data;

    let t158_w1 = match BitMat158::from_f32_absmean(&dense_w1.data, dim, hidden) {
        Ok(m) => m,
        Err(e) => return mcp_tool_result(format!("BitMat158 init failed: {e}"), true),
    };
    let t158_w2 = match BitMat158::from_f32_absmean(&dense_w2.data, hidden, dim) {
        Ok(m) => m,
        Err(e) => return mcp_tool_result(format!("BitMat158 init failed: {e}"), true),
    };
    let lr_w1 = match LowRankMat::deterministic_init(dim, hidden, rank, 42) {
        Ok(m) => m,
        Err(e) => return mcp_tool_result(format!("LowRankMat init failed: {e}"), true),
    };
    let lr_w2 = match LowRankMat::deterministic_init(hidden, dim, rank, 43) {
        Ok(m) => m,
        Err(e) => return mcp_tool_result(format!("LowRankMat init failed: {e}"), true),
    };

    let dense_bytes = dense_w1.memory_bytes() + dense_w2.memory_bytes();
    let t158_bytes = t158_w1.memory_bytes() + t158_w2.memory_bytes();
    let lowrank_bytes = lr_w1.memory_bytes() + lr_w2.memory_bytes();

    let ram_reduction_t158 = dense_bytes as f64 / t158_bytes.max(1) as f64;
    let ram_reduction_lowrank = dense_bytes as f64 / lowrank_bytes.max(1) as f64;

    // DenseMatF32 benchmark
    let mut out_dense_h = vec![0.0_f32; batch * hidden];
    let mut out_dense = vec![0.0_f32; batch * dim];
    for _ in 0..MCP_BENCH_WARMUP {
        let _ = dense_w1.matmul(black_box(&x), batch, &mut out_dense_h);
        let _ = dense_w2.matmul(&out_dense_h, batch, &mut out_dense);
        black_box(&out_dense);
    }
    let t0 = Instant::now();
    for _ in 0..MCP_BENCH_ITERS {
        let _ = dense_w1.matmul(black_box(&x), batch, &mut out_dense_h);
        let _ = dense_w2.matmul(&out_dense_h, batch, &mut out_dense);
        black_box(&out_dense);
    }
    let dense_us = t0.elapsed().as_micros() as u64;

    // BitMat158::matmul_tmac_simd benchmark
    let mut out_tmac_h = vec![0.0_f32; batch * hidden];
    let mut out_tmac = vec![0.0_f32; batch * dim];
    for _ in 0..MCP_BENCH_WARMUP {
        let _ = t158_w1.matmul_tmac_simd(black_box(&x), batch, &mut out_tmac_h);
        let _ = t158_w2.matmul_tmac_simd(&out_tmac_h, batch, &mut out_tmac);
        black_box(&out_tmac);
    }
    let t0 = Instant::now();
    for _ in 0..MCP_BENCH_ITERS {
        let _ = t158_w1.matmul_tmac_simd(black_box(&x), batch, &mut out_tmac_h);
        let _ = t158_w2.matmul_tmac_simd(&out_tmac_h, batch, &mut out_tmac);
        black_box(&out_tmac);
    }
    let tmac_us = t0.elapsed().as_micros() as u64;

    // Exact add-only BitMat158 reference for T-MAC cosine similarity check
    let mut out_exact_h = vec![0.0_f32; batch * hidden];
    let mut out_exact = vec![0.0_f32; batch * dim];
    let _ = t158_w1.matmul_add_only(&x, batch, &mut out_exact_h);
    let _ = t158_w2.matmul_add_only(&out_exact_h, batch, &mut out_exact);

    let tmac_vs_add_only_cos = cosine_similarity(&out_exact, &out_tmac);
    let tmac_vs_dense_cos = cosine_similarity(&out_dense, &out_tmac);

    // LowRankMat benchmark
    let mut out_lr_h = vec![0.0_f32; batch * hidden];
    let mut out_lr = vec![0.0_f32; batch * dim];
    let mut lr_scratch = vec![0.0_f32; batch * rank];
    for _ in 0..MCP_BENCH_WARMUP {
        let _ = lr_w1.matmul_factorized(black_box(&x), batch, &mut lr_scratch, &mut out_lr_h);
        let _ = lr_w2.matmul_factorized(&out_lr_h, batch, &mut lr_scratch, &mut out_lr);
        black_box(&out_lr);
    }
    let t0 = Instant::now();
    for _ in 0..MCP_BENCH_ITERS {
        let _ = lr_w1.matmul_factorized(black_box(&x), batch, &mut lr_scratch, &mut out_lr_h);
        let _ = lr_w2.matmul_factorized(&out_lr_h, batch, &mut lr_scratch, &mut out_lr);
        black_box(&out_lr);
    }
    let lowrank_us = t0.elapsed().as_micros() as u64;

    let simd_backend = active_simd_backend();
    let mut text = String::new();
    let _ = writeln!(
        text,
        "Ahsare Matrix Benchmark (batch={batch}, dim={dim}, hidden={hidden}, rank={rank}, iters={MCP_BENCH_ITERS})"
    );
    let _ = writeln!(text, "SIMD Backend: {simd_backend}");
    let _ = writeln!(
        text,
        "Memory: Dense={} bytes | BitMat158={} bytes ({:.2}x RAM reduction) | LowRank={} bytes ({:.2}x RAM reduction)",
        dense_bytes, t158_bytes, ram_reduction_t158, lowrank_bytes, ram_reduction_lowrank
    );
    let _ = writeln!(
        text,
        "Latency: DenseMatF32={dense_us} us | BitMat158 T-MAC SIMD={tmac_us} us | LowRankMat={lowrank_us} us"
    );
    let _ = write!(
        text,
        "Accuracy: cosine_sim(tmac_vs_add_only)={tmac_vs_add_only_cos:.6}, cosine_sim(tmac_vs_dense)={tmac_vs_dense_cos:.6}"
    );

    mcp_tool_result(text, false)
}

fn tool_quantize_safetensors(args: &Value) -> Value {
    let Some(path) = args.get("path").and_then(Value::as_str) else {
        return mcp_tool_result("Missing required string argument 'path'".into(), true);
    };

    let bytes = if path == "demo" {
        write_demo_safetensors(128, 256)
    } else {
        match std::fs::read(path) {
            Ok(b) => b,
            Err(e) => {
                return mcp_tool_result(
                    format!("Failed to read safetensors file '{path}': {e}"),
                    true,
                );
            }
        }
    };

    let report = match quantize_safetensors_to_t158(&bytes) {
        Ok(r) => r,
        Err(e) => {
            return mcp_tool_result(
                format!("SafeTensors quantization failed for '{path}': {e}"),
                true,
            );
        }
    };

    let mut text = String::new();
    let _ = writeln!(
        text,
        "SafeTensors 1.58-Bit Quantization Report (source={path}, layers={}):",
        report.layers.len()
    );
    for layer in &report.layers {
        let _ = writeln!(
            text,
            "  - {} {:?} [{}]: source={} B, fp32={} B, t158={} B ({:.2}x vs FP32), cosine_sim={:.6}",
            layer.name,
            layer.shape,
            layer.source_dtype.as_str(),
            layer.source_bytes,
            layer.fp32_bytes,
            layer.t158_bytes,
            layer.ram_reduction_vs_fp32,
            layer.cosine_sim_tmac_vs_dense
        );
    }
    let _ = write!(
        text,
        "Totals: source={} B, fp32={} B, t158={} B, overall_ram_reduction_vs_fp32={:.2}x, min_cosine_sim={:.6}",
        report.total_source_bytes,
        report.total_fp32_bytes,
        report.total_t158_bytes,
        report.overall_ram_reduction_vs_fp32,
        report.min_cosine_sim
    );

    mcp_tool_result(text, false)
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out
}

fn cosine_similarity(a: &[f32], b: &[f32]) -> f64 {
    debug_assert_eq!(a.len(), b.len());
    let mut dot = 0.0_f64;
    let mut na = 0.0_f64;
    let mut nb = 0.0_f64;
    for (&x, &y) in a.iter().zip(b.iter()) {
        let xf = x as f64;
        let yf = y as f64;
        dot += xf * yf;
        na += xf * xf;
        nb += yf * yf;
    }
    if na == 0.0 || nb == 0.0 {
        if na == 0.0 && nb == 0.0 {
            1.0
        } else {
            0.0
        }
    } else {
        dot / (na.sqrt() * nb.sqrt())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ahsare_ai_dsl::AHSARE_FFN_V2;

    fn extract_tool_text(resp_line: &str) -> (String, bool) {
        let v: Value = serde_json::from_str(resp_line).expect("response must be valid JSON");
        assert_eq!(v.get("jsonrpc").and_then(Value::as_str), Some("2.0"));
        let res = v.get("result").expect("expected result object");
        let is_error = res.get("isError").and_then(Value::as_bool) == Some(true);
        let content = res
            .get("content")
            .and_then(Value::as_array)
            .expect("expected content array");
        let text = content[0]
            .get("text")
            .and_then(Value::as_str)
            .unwrap()
            .to_string();
        (text, is_error)
    }

    #[test]
    fn mcp_initialize_and_notifications() {
        let init_req = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"test","version":"0.1"}}}"#;
        let resp = handle_jsonrpc_line(init_req).expect("initialize must respond");
        let parsed: Value = serde_json::from_str(&resp).unwrap();
        let res = parsed.get("result").unwrap();
        assert_eq!(res.get("protocolVersion").and_then(Value::as_str), Some("2024-11-05"));
        assert!(res.get("capabilities").unwrap().get("tools").is_some());
        let info = res.get("serverInfo").unwrap();
        assert_eq!(info.get("name").and_then(Value::as_str), Some("ahsare-mcp"));
        assert_eq!(
            info.get("version").and_then(Value::as_str),
            Some(env!("CARGO_PKG_VERSION"))
        );

        let notif = r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#;
        assert_eq!(handle_jsonrpc_line(notif), None);

        let generic_notif = r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":1}}"#;
        assert_eq!(handle_jsonrpc_line(generic_notif), None);

        assert_eq!(handle_jsonrpc_line("   \t  "), None);
    }

    #[test]
    fn mcp_tools_list_returns_all_four_tools() {
        let req = r#"{"jsonrpc":"2.0","id":"list-1","method":"tools/list"}"#;
        let resp = handle_jsonrpc_line(req).unwrap();
        let parsed: Value = serde_json::from_str(&resp).unwrap();
        assert_eq!(parsed.get("id").and_then(Value::as_str), Some("list-1"));
        let tools = parsed
            .get("result")
            .unwrap()
            .get("tools")
            .unwrap()
            .as_array()
            .expect("expected tools array");
        assert_eq!(tools.len(), 4);
        let names: Vec<&str> = tools
            .iter()
            .map(|t| t.get("name").and_then(Value::as_str).unwrap())
            .collect();
        assert_eq!(
            names,
            vec![
                "ahsare_verify_kernel",
                "ahsare_compile_kernel",
                "ahsare_benchmark_matrix",
                "ahsare_quantize_safetensors",
            ]
        );
        for t in tools {
            assert!(t.get("inputSchema").unwrap().get("properties").is_some());
        }
    }

    #[test]
    fn mcp_tool_verify_kernel_succeeds_and_rejects_bad_shapes() {
        let req = serde_json::to_string(&json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": {
                "name": "ahsare_verify_kernel",
                "arguments": {
                    "source": AHSARE_FFN_V2,
                },
            },
        }))
        .unwrap();
        let resp = handle_jsonrpc_line(&req).unwrap();
        let (text, is_error) = extract_tool_text(&resp);
        assert!(!is_error);
        assert!(text.contains("verified=true"));
        assert!(text.contains("256 bytes f32 SRAM"));
        assert!(text.contains("Token Savings vs PyTorch"));

        let bad_src = "@bare @noalloc @tile(64)\nfn ffn[B,D,H](x:f16[B,D], w1:t158[D,H], w2:t158[D,D]) -> f16[B,D]: rms(x) |> (w1 ⊕ silu) |> w2";
        let bad_req = serde_json::to_string(&json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": "ahsare_verify_kernel",
                "arguments": {
                    "source": bad_src,
                },
            },
        }))
        .unwrap();
        let bad_resp = handle_jsonrpc_line(&bad_req).unwrap();
        let (bad_text, bad_is_err) = extract_tool_text(&bad_resp);
        assert!(bad_is_err);
        assert!(bad_text.contains("Shape verification error"));
    }

    #[test]
    fn mcp_tool_compile_kernel_c99_wgsl_cuda_and_bad_shape_rejection() {
        for (target, expected_substr) in [
            ("c99", "ahsare_tmac_block64"),
            ("wgsl", "@compute @workgroup_size(64)"),
            ("cuda", "__global__ void ahsare_cuda_ffn("),
        ] {
            let req = serde_json::to_string(&json!({
                "jsonrpc": "2.0",
                "id": 10,
                "method": "tools/call",
                "params": {
                    "name": "ahsare_compile_kernel",
                    "arguments": {
                        "source": AHSARE_FFN_V2,
                        "target": target,
                    },
                },
            }))
            .unwrap();
            let resp = handle_jsonrpc_line(&req).unwrap();
            let (text, is_error) = extract_tool_text(&resp);
            assert!(!is_error, "target {target} failed: {text}");
            assert!(
                text.contains(expected_substr),
                "target {target} missing {expected_substr}"
            );
        }

        // Bad shape must fail with MCP isError: true
        let bad_src = "@bare @noalloc @tile(64)\nfn ffn[B,D,H](x:f16[B,D], w1:t158[D,H], w2:t158[H,D]) -> f16[B,H]: rms(x) |> (w1 ⊕ silu) |> w2";
        let bad_req = serde_json::to_string(&json!({
            "jsonrpc": "2.0",
            "id": 11,
            "method": "tools/call",
            "params": {
                "name": "ahsare_compile_kernel",
                "arguments": {
                    "source": bad_src,
                    "target": "c99",
                },
            },
        }))
        .unwrap();
        let bad_resp = handle_jsonrpc_line(&bad_req).unwrap();
        let (bad_text, bad_is_err) = extract_tool_text(&bad_resp);
        assert!(bad_is_err);
        assert!(bad_text.contains("Shape verification failed"));
    }

    #[test]
    fn mcp_tool_benchmark_matrix_executes_and_reports_telemetry() {
        let req = serde_json::to_string(&json!({
            "jsonrpc": "2.0",
            "id": 20,
            "method": "tools/call",
            "params": {
                "name": "ahsare_benchmark_matrix",
                "arguments": {
                    "batch": 4,
                    "dim": 64,
                    "hidden": 128,
                    "rank": 16,
                },
            },
        }))
        .unwrap();
        let resp = handle_jsonrpc_line(&req).unwrap();
        let (text, is_error) = extract_tool_text(&resp);
        assert!(!is_error, "benchmark failed: {text}");
        assert!(text.contains(active_simd_backend()));
        assert!(text.contains("RAM reduction"));
        assert!(text.contains("cosine_sim(tmac_vs_add_only)="));
        assert!(text.contains("us"));
    }

    #[test]
    fn mcp_tool_quantize_safetensors_demo_and_error_cases() {
        let req = serde_json::to_string(&json!({
            "jsonrpc": "2.0",
            "id": 30,
            "method": "tools/call",
            "params": {
                "name": "ahsare_quantize_safetensors",
                "arguments": {
                    "path": "demo",
                },
            },
        }))
        .unwrap();
        let resp = handle_jsonrpc_line(&req).unwrap();
        let (text, is_error) = extract_tool_text(&resp);
        assert!(!is_error, "demo safetensors failed: {text}");
        assert!(text.contains("model.layers.0.mlp.gate_proj.weight"));
        assert!(text.contains("model.layers.0.mlp.up_proj.weight"));
        assert!(text.contains("model.layers.0.mlp.down_proj.weight"));
        assert!(text.contains("overall_ram_reduction_vs_fp32="));
        assert!(text.contains("min_cosine_sim="));

        let missing_req = serde_json::to_string(&json!({
            "jsonrpc": "2.0",
            "id": 31,
            "method": "tools/call",
            "params": {
                "name": "ahsare_quantize_safetensors",
                "arguments": {
                    "path": "/nonexistent/model.safetensors",
                },
            },
        }))
        .unwrap();
        let missing_resp = handle_jsonrpc_line(&missing_req).unwrap();
        let (_msg, missing_err) = extract_tool_text(&missing_resp);
        assert!(missing_err);
    }

    #[test]
    fn mcp_malformed_json_and_unknown_method_errors() {
        let bad_json = handle_jsonrpc_line("{not valid json").unwrap();
        let parsed: Value = serde_json::from_str(&bad_json).unwrap();
        assert_eq!(parsed.get("id").unwrap(), &Value::Null);
        assert_eq!(parsed.get("error").unwrap().get("code").and_then(Value::as_i64), Some(-32700));

        let unknown_method = handle_jsonrpc_line(
            r#"{"jsonrpc":"2.0","id":99,"method":"resources/list"}"#,
        )
        .unwrap();
        let parsed_unk: Value = serde_json::from_str(&unknown_method).unwrap();
        assert_eq!(parsed_unk.get("error").unwrap().get("code").and_then(Value::as_i64), Some(-32601));

        let unknown_tool = handle_jsonrpc_line(
            r#"{"jsonrpc":"2.0","id":100,"method":"tools/call","params":{"name":"no_such_tool","arguments":{}}}"#,
        )
        .unwrap();
        let parsed_tool: Value = serde_json::from_str(&unknown_tool).unwrap();
        assert_eq!(parsed_tool.get("error").unwrap().get("code").and_then(Value::as_i64), Some(-32602));

        let bad_version = handle_jsonrpc_line(
            r#"{"jsonrpc":"1.0","id":101,"method":"tools/list"}"#,
        )
        .unwrap();
        let parsed_ver: Value = serde_json::from_str(&bad_version).unwrap();
        assert_eq!(parsed_ver.get("error").unwrap().get("code").and_then(Value::as_i64), Some(-32600));
    }
}
