//! Model Context Protocol (MCP) server for AI coding agents (`stdio` JSON-RPC 2.0).
//!
//! Every request is bounded: input lines, kernel sources, tensor sizes, file sizes and the
//! wall-clock time of the benchmark tool all have limits, and file access is confined to
//! `AHSARE_MCP_ROOT`. See [`McpLimits`].
//!
//! Two tools serve general Ahsare programs: `ahsare_capabilities` says which build answers
//! and what it supports, and `ahsare_check_program` returns the same static check report as
//! `ahsare check --json`, with the same diagnostic ids. Both also return the JSON as
//! `structuredContent`. No tool runs a program.

use std::fmt::Write as _;
use std::hint::black_box;
use std::io::{self, BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ahsare_ai_dsl::{
    compute_error_metrics, emit_bare_metal_c, estimate_kernel_tokens, lower_to_ir, parse_ai_kernel,
    verify_shapes,
};
use ahsare_gpu::{emit_cuda_kernel, emit_wgsl_shader};
use ahsare_matrix::{active_simd_backend, BitMat158, DenseMatF32, LowRankMat};
use ahsare_safetensors::{peak_rss_bytes, quantize_safetensors_to_t158, write_demo_safetensors};
use serde_json::{json, Value};

/// MCP protocol version supported by this server.
pub const MCP_PROTOCOL_VERSION: &str = "2024-11-05";

/// Default tools with no host-approved write permit, in `tools/list` order.
pub const TOOL_NAMES: [&str; 7] = [
    "ahsare_capabilities",
    "ahsare_check_program",
    "ahsare_context",
    "ahsare_verify_kernel",
    "ahsare_compile_kernel",
    "ahsare_benchmark_matrix",
    "ahsare_quantize_safetensors",
];

static BUILD_COMMIT: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();

struct Permit {
    revision: String,
    root: PathBuf,
    apply: fn(&str) -> Result<(), String>,
    used: std::sync::atomic::AtomicBool,
}

static PERMIT: std::sync::OnceLock<Permit> = std::sync::OnceLock::new();

fn explicit_project(root: &Path) -> bool {
    std::env::var("AHSARE_MCP_ROOT").is_ok_and(|s| !s.trim().is_empty())
        && resolve_allowed_root().is_ok_and(|p| p == root)
        && std::env::current_dir()
            .and_then(|p| p.canonicalize())
            .is_ok_and(|p| p == root)
}

/// The host approves one saved request at process startup. A matching
/// attempt consumes the permit even if validation fails.
pub fn enable_saved_apply(
    revision: &str,
    root: PathBuf,
    apply: fn(&str) -> Result<(), String>,
) -> Result<(), String> {
    if revision.len() != 16
        || !revision.bytes().all(|c| c.is_ascii_hexdigit())
        || !explicit_project(&root)
    {
        return Err("E_MCP_PERMIT".into());
    }
    PERMIT
        .set(Permit {
            revision: revision.into(),
            root,
            apply,
            used: false.into(),
        })
        .map_err(|_| "E_MCP_PERMIT".into())
}

fn saved_apply(permit: &Permit, args: &Value) -> Value {
    if args.as_object().map(|m| m.len()) != Some(1)
        || args.get("revision").and_then(Value::as_str) != Some(&permit.revision)
        || !explicit_project(&permit.root)
        || permit.used.swap(true, std::sync::atomic::Ordering::SeqCst)
    {
        return mcp_tool_result("E_MCP_PERMIT".into(), true);
    }
    match (permit.apply)(&permit.revision) {
        Ok(()) => mcp_tool_result(format!("applied {}", permit.revision), false),
        Err(e) => mcp_tool_result(
            e.split_whitespace()
                .next()
                .filter(|s| s.starts_with("E_"))
                .unwrap_or("E_APPLY")
                .into(),
            true,
        ),
    }
}

/// Records the git commit of the binary that hosts the server, reported by
/// `ahsare_capabilities` (`unknown` until set).
pub fn set_build_commit(commit: &'static str) {
    let _ = BUILD_COMMIT.set(commit);
}

fn build_commit() -> &'static str {
    BUILD_COMMIT.get().copied().unwrap_or("unknown")
}

/// Resource limits and sandboxing bounds enforced by the Ahsare MCP server.
pub struct McpLimits;

impl McpLimits {
    /// Maximum permitted batch size (`B`) in `ahsare_benchmark_matrix`.
    pub const MAX_BATCH: usize = 64;
    /// Maximum permitted embedding dimension (`D`) in `ahsare_benchmark_matrix`.
    pub const MAX_DIM: usize = 4096;
    /// Maximum permitted hidden FFN dimension (`H`) in `ahsare_benchmark_matrix`.
    pub const MAX_HIDDEN: usize = 16384;
    /// Maximum permitted combined tensor elements (`dim*hidden + hidden*dim + batch*hidden`).
    pub const MAX_TENSOR_ELEMENTS: usize = 16_777_216;
    /// Maximum permitted `.safetensors` file size in bytes (64 MiB).
    pub const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;
    /// Maximum length of one JSON-RPC request line in bytes (4 MiB). Longer lines are
    /// discarded without being buffered and answered with an error.
    pub const MAX_LINE_BYTES: usize = 4 * 1024 * 1024;
    /// Maximum length of an AI-DSL kernel source passed to a tool, in bytes (64 KiB).
    pub const MAX_SOURCE_BYTES: usize = 64 * 1024;
    /// Most independent errors `ahsare_check_program` lists.
    pub const MAX_CHECK_ERRORS: u64 = 50;
    /// Wall-clock budget for the timed loops of `ahsare_benchmark_matrix`, in milliseconds.
    pub const BENCH_BUDGET_MS: u64 = 10_000;

    /// Effective `.safetensors` size limit: `AHSARE_MCP_MAX_FILE_BYTES` when it is set to a
    /// positive integer, otherwise [`Self::MAX_FILE_BYTES`]. Never above 16 GiB.
    pub fn max_file_bytes() -> u64 {
        env_limit(
            "AHSARE_MCP_MAX_FILE_BYTES",
            Self::MAX_FILE_BYTES,
            16 * 1024 * 1024 * 1024,
        )
    }

    /// Effective request-line limit: `AHSARE_MCP_MAX_LINE_BYTES` when it is set to a positive
    /// integer, otherwise [`Self::MAX_LINE_BYTES`]. Never above 256 MiB.
    pub fn max_line_bytes() -> usize {
        let limit = env_limit(
            "AHSARE_MCP_MAX_LINE_BYTES",
            Self::MAX_LINE_BYTES as u64,
            256 * 1024 * 1024,
        );
        usize::try_from(limit).unwrap_or(Self::MAX_LINE_BYTES)
    }

    /// Effective benchmark time budget: `AHSARE_MCP_BENCH_BUDGET_MS` when it is set to a
    /// positive integer, otherwise [`Self::BENCH_BUDGET_MS`]. Never above ten minutes.
    pub fn bench_budget() -> Duration {
        Duration::from_millis(env_limit(
            "AHSARE_MCP_BENCH_BUDGET_MS",
            Self::BENCH_BUDGET_MS,
            600_000,
        ))
    }
}

/// Reads a positive integer limit from the environment, falling back to `default` when the
/// variable is unset or malformed and clamping it to `hard_max`.
fn env_limit(name: &str, default: u64, hard_max: u64) -> u64 {
    parse_limit(std::env::var(name).ok().as_deref(), default, hard_max)
}

fn parse_limit(raw: Option<&str>, default: u64, hard_max: u64) -> u64 {
    raw.and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|&v| v >= 1)
        .map_or(default, |v| v.min(hard_max))
}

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
                jsonrpc_error(
                    req_id,
                    -32600,
                    "Invalid Request: missing or invalid jsonrpc \"2.0\"",
                )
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
    let req_id = id?;

    if method.starts_with("notifications/") {
        return None;
    }

    let params = req.get("params");

    let response = match method {
        "initialize" => handle_initialize(req_id),
        "tools/list" => handle_tools_list(req_id),
        "tools/call" => handle_tools_call(req_id, params),
        other => jsonrpc_error(req_id, -32601, &format!("Method not found: {other}")),
    };

    Some(response)
}

/// One request line read by [`read_bounded_line`].
#[derive(Debug, PartialEq, Eq)]
enum RequestLine {
    /// A complete line (without its terminator) that fits the limit.
    Line(Vec<u8>),
    /// A line longer than the limit; its bytes were consumed and dropped, never buffered.
    TooLong,
}

/// Reads one `\n`-terminated line of at most `max_bytes` bytes. Returns `Ok(None)` at end of
/// input. An over-long line is drained up to its terminator so the stream stays in sync.
fn read_bounded_line<R: BufRead>(
    reader: &mut R,
    max_bytes: usize,
) -> io::Result<Option<RequestLine>> {
    let mut line = Vec::new();
    let mut too_long = false;
    let mut saw_any = false;
    loop {
        let available = match reader.fill_buf() {
            Ok(buf) => buf,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        if available.is_empty() {
            break;
        }
        saw_any = true;
        let (chunk, terminated) = match available.iter().position(|&b| b == b'\n') {
            Some(pos) => (&available[..pos], true),
            None => (available, false),
        };
        if !too_long {
            if line.len() + chunk.len() > max_bytes {
                too_long = true;
                line = Vec::new();
            } else {
                line.extend_from_slice(chunk);
            }
        }
        let consumed = chunk.len() + usize::from(terminated);
        reader.consume(consumed);
        if terminated {
            break;
        }
    }
    if !saw_any {
        return Ok(None);
    }
    if too_long {
        return Ok(Some(RequestLine::TooLong));
    }
    if line.last() == Some(&b'\r') {
        line.pop();
    }
    Ok(Some(RequestLine::Line(line)))
}

/// Runs the MCP JSON-RPC 2.0 loop over arbitrary streams: one request per line, one response
/// line per request. Over-long and non-UTF-8 lines are answered with an error and do not
/// terminate the server.
pub fn serve<R: BufRead, W: Write>(mut input: R, mut output: W) -> io::Result<()> {
    let max_line = McpLimits::max_line_bytes();
    while let Some(request) = read_bounded_line(&mut input, max_line)? {
        let response = match request {
            RequestLine::TooLong => Some(jsonrpc_error(
                Value::Null,
                -32600,
                &format!("Invalid Request: line exceeds the {max_line}-byte limit"),
            )),
            RequestLine::Line(bytes) => match String::from_utf8(bytes) {
                Ok(line) => handle_jsonrpc_line(&line),
                Err(_) => Some(jsonrpc_error(
                    Value::Null,
                    -32700,
                    "Parse error: request is not valid UTF-8",
                )),
            },
        };
        if let Some(resp) = response {
            writeln!(output, "{resp}")?;
            output.flush()?;
        }
    }
    Ok(())
}

/// Runs the blocking `stdio` MCP JSON-RPC 2.0 event loop, reading lines from `stdin`
/// and flushing responses immediately to `stdout`.
pub fn run_stdio_server() -> io::Result<()> {
    serve(io::stdin().lock(), io::stdout().lock())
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

/// A tool result whose JSON is also returned as `structuredContent`.
fn mcp_structured_result(summary: &str, data: Value) -> Value {
    let pretty = serde_json::to_string_pretty(&data).expect("JSON values serialize");
    let mut result = mcp_tool_result(format!("{summary}\n{pretty}"), false);
    result["structuredContent"] = data;
    result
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

fn context_properties() -> Value {
    let mut fields = json!({
        "path": {"type":"string","description":"Relative .ahs path under AHSARE_MCP_ROOT"},
        "function": {"type":"string"},
        "id": {"type":"string","pattern":"^[A-Za-z0-9_]{1,64}$","description":"Value of # @id above a function"},
        "impact": {"type":"boolean","description":"Trace project callers by id"},
        "compare": {"type":"string","description":"Second ID for a full return comparison with id"},
        "from": {"type":"string","description":"Source ID for an equivalent fill preview"},
        "never": {"enum":["check","list","gaps","suggest","redundant","examples","probe","require","table"],"description":"Inspect project exclusions. For probe, provide id and point."},
        "point": {"type":"string","description":"All inputs for never probe, e.g. total=299"},
        "range": {"type":"boolean","description":"With choices, infer one integer interval or its complement"},
        "fill": {"type":"boolean","description":"With id and choices=list, preview a unique checked completion"},
        "choices": {"enum":["list","schema"],"description":"Checked Boolean return expressions or a JSON Schema enum"},
        "source": {"type":"string","description":"Standalone draft with one return ? for choices"},
        "infer": {"type":"boolean","description":"With choices, infer a Boolean rule from examples. Ambiguity produces an ask input."},
        "table": {"type":"string","maxLength":65536,"description":"Compact examples, e.g. total;299=>false;300=>true"},
        "cases": {"type":"array","maxItems":32,"items":{"type":"string"},"description":"Required examples, e.g. total=300=>true"},
        "bytes": {"type":"integer","minimum":1,"maximum":65536,"default":1024},
        "callers": {"type":"array","minItems":1,"maxItems":8,
            "items":{"type":"object","properties":{"id":{"type":"string"},"preserve":{"type":"string"}},
            "required":["id","preserve"],"additionalProperties":false},
            "description":"Prove return policies for named callers of a project ID"},
        "preserve": {"type":"string","description":"Require an exact return change, e.g. premium=true,amount=300..499=>true, or same"},
        "test": {"type":"string","description":"Use the whole rule, e.g. premium&amount>=500"},
        "new": {"type":"integer","minimum":0}
    });
    let changes = json!({
        "change": {"type":"string","maxLength":16384,"description":"Preview change @id:ID REGION=>BOOL and optional prove, before, after lines. No private cases."},
        "strict": {"type":"boolean","description":"Require unchanged unlisted direct and transitive callers"},
        "diff": {"type":"boolean","description":"Include edited return lines in the preview"}
    });
    fields
        .as_object_mut()
        .unwrap()
        .extend(changes.as_object().unwrap().clone());
    fields
}

fn handle_tools_list(id: Value) -> String {
    let mut result = json!({
        "tools": [
            {
                "name": "ahsare_capabilities",
                "description": "Reports which Ahsare build answers (version, git commit), the check report version it writes, the engines available here (interpreter, JIT, native via clang), the execution limits and the semantics that differ from Python. Call it first. Schema ahsare.capabilities.v1, also in structuredContent.",
                "inputSchema": { "type": "object", "properties": {} },
            },
            {
                "name": "ahsare_check_program",
                "description": "Statically checks a general Ahsare program without running it and returns the same JSON report as `ahsare check --json` (kind snapshot, report_version, diagnostics with stable ids, complete, truncated). Pass `source` (with an optional `file` name, default main.ahs) or `path` of a .ahs file inside AHSARE_MCP_ROOT (its imports are resolved and must stay inside the root). A report with errors is a successful tool call: read `ok` and `diagnostics`, not isError.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "source": { "type": "string", "description": "Program source text" },
                        "file": { "type": "string", "description": "File name for `source`, used in diagnostics and ids (default main.ahs)" },
                        "path": { "type": "string", "description": "Relative path of a .ahs file inside AHSARE_MCP_ROOT, instead of source" },
                        "native": { "type": "boolean", "description": "Also analyse native compilation (default false)" },
                        "max_errors": { "type": "integer", "minimum": 1, "maximum": McpLimits::MAX_CHECK_ERRORS, "description": "Independent errors listed (default 3)" },
                    },
                },
            },
            {
                "name": "ahsare_context",
                "description": "Read a checked function by path and function or by project id. With id, set impact=true to trace callers. Set test and new for a threshold preview. Use choices with id or source for a draft return ? and optional cases. No writes or execution.",
                "inputSchema": {
                    "type": "object",
                    "properties": context_properties(),
                    "oneOf":[{"required":["change"]},{"required":["path","function"]},{"required":["id"]},{"required":["source","choices"]},{"required":["never"],"not":{"required":["id"]}}],
                    "additionalProperties":false
                }
            },
            {
                "name": "ahsare_verify_kernel",
                "description": "Parses an Ahsare AI-DSL kernel, proves symbolic tensor shapes and reports the tile SRAM footprint. Token numbers are heuristic estimates, not tokenizer measurements; a savings figure (signed: negative is an overhead) is given only for a kernel that computes the reference FFN (rms -> w1 -> silu -> w2).",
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
                "description": "Benchmarks DenseMatF32 vs BitMat158::matmul_tmac_simd vs LowRankMat built from synthetic factors, not derived from the dense weights (20 timed iterations, bounded by a whole-request time budget) and reports RAM reduction, latency in microseconds, active SIMD backend, and error metrics.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "batch": {
                            "type": "integer",
                            "minimum": 1,
                            "maximum": McpLimits::MAX_BATCH,
                            "description": "Batch size (B)",
                        },
                        "dim": {
                            "type": "integer",
                            "minimum": 1,
                            "maximum": McpLimits::MAX_DIM,
                            "description": "Model embedding dimension (D)",
                        },
                        "hidden": {
                            "type": "integer",
                            "minimum": 1,
                            "maximum": McpLimits::MAX_HIDDEN,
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
                "description": "Quantizes a sandboxed .safetensors model file within AHSARE_MCP_ROOT (or \"demo\" for built-in [128,256] LLaMA/Qwen MLP) to 1.58-bit BitMat158 and reports layer-by-layer RAM reduction, coverage, and error metrics.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "path": {
                            "type": "string",
                            "description": "Path to .safetensors file inside allowed MCP root, or \"demo\" for built-in MLP [128,256]",
                        },
                    },
                    "required": ["path"],
                },
            },
        ],
    });

    if PERMIT.get().is_some() {
        result["tools"].as_array_mut().unwrap().push(json!({
            "name":"ahsare_apply","description":"Apply one host-approved saved change once.",
            "inputSchema":{"type":"object","properties":{"revision":{"type":"string"}},
                "required":["revision"],"additionalProperties":false}
        }));
    }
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

    if let ("ahsare_apply", Some(permit)) = (tool_name, PERMIT.get()) {
        return jsonrpc_ok(id, saved_apply(permit, args));
    }
    let tool_res = match tool_name {
        "ahsare_capabilities" => tool_capabilities(),
        "ahsare_check_program" => tool_check_program(args),
        "ahsare_context" => match resolve_allowed_root().and_then(|root| context_in(&root, args)) {
            Ok(text) => mcp_tool_result(text, false),
            Err(e) => mcp_tool_result(e, true),
        },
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

fn tool_capabilities() -> Value {
    let mut caps = ahsare_lang::capabilities(build_commit());
    caps["mcp_protocol_version"] = json!(MCP_PROTOCOL_VERSION);
    caps["mcp_tools"] = json!(TOOL_NAMES);
    if PERMIT.get().is_some() {
        caps["mcp_tools"]
            .as_array_mut()
            .unwrap()
            .push(json!("ahsare_apply"));
    }
    caps["runs_programs"] = json!(false);
    let summary = format!(
        "ahsare {} (commit {}), check report v{}",
        env!("CARGO_PKG_VERSION"),
        build_commit(),
        ahsare_lang::CHECK_REPORT_VERSION
    );
    mcp_structured_result(&summary, caps)
}

fn tool_check_program(args: &Value) -> Value {
    match resolve_allowed_root() {
        Ok(root) => tool_check_program_in(&root, args),
        Err(e) if args.get("path").is_some() => mcp_tool_result(e, true),
        // A source check reads no file, so it needs no root.
        Err(_) => tool_check_program_in(Path::new(""), args),
    }
}

/// `ahsare_check_program` with `canon_root` as the sandbox for `path`.
fn tool_check_program_in(canon_root: &Path, args: &Value) -> Value {
    let native = match args.get("native") {
        None => false,
        Some(v) => match v.as_bool() {
            Some(b) => b,
            None => return mcp_tool_result("Argument 'native' must be a boolean".into(), true),
        },
    };
    let max_errors = match args.get("max_errors") {
        None => 3,
        Some(v) => match v.as_u64() {
            Some(n) if (1..=McpLimits::MAX_CHECK_ERRORS).contains(&n) => n as usize,
            _ => {
                return mcp_tool_result(
                    format!(
                        "Argument 'max_errors' must be an integer from 1 to {}",
                        McpLimits::MAX_CHECK_ERRORS
                    ),
                    true,
                )
            }
        },
    };
    let opts = ahsare_lang::CheckOptions { native, max_errors };
    let report = match (args.get("source"), args.get("path")) {
        (Some(_), Some(_)) => {
            return mcp_tool_result("Pass either 'source' or 'path', not both".into(), true)
        }
        (None, None) => {
            return mcp_tool_result("Missing argument: 'source' or 'path'".into(), true)
        }
        (Some(source), None) => {
            let Some(source) = source.as_str() else {
                return mcp_tool_result("Argument 'source' must be a string".into(), true);
            };
            if let Err(msg) = check_source_size(source) {
                return mcp_tool_result(msg, true);
            }
            let file = match args.get("file") {
                None => "main.ahs",
                Some(f) => match f.as_str().filter(|f| !f.trim().is_empty()) {
                    Some(f) => f,
                    None => {
                        return mcp_tool_result(
                            "Argument 'file' must be a non-empty string".into(),
                            true,
                        )
                    }
                },
            };
            ahsare_lang::check_report_with(source, file, &opts)
        }
        (None, Some(path)) => {
            let Some(path) = path.as_str() else {
                return mcp_tool_result("Argument 'path' must be a string".into(), true);
            };
            match check_program_file(canon_root, path, &opts) {
                Ok(report) => report,
                Err(e) => return mcp_tool_result(e, true),
            }
        }
    };
    let summary = format!(
        "check ok={} complete={} errors={} warnings={} (program not run)",
        report["ok"], report["complete"], report["counts"]["errors"], report["counts"]["warnings"]
    );
    mcp_structured_result(&summary, report)
}

/// Checks the `.ahs` file `raw_path` inside `canon_root`. The file and every module it imports
/// must lie inside the root; otherwise no report is returned.
fn check_program_file(
    canon_root: &Path,
    raw_path: &str,
    opts: &ahsare_lang::CheckOptions,
) -> Result<Value, String> {
    let canon = program_path(canon_root, raw_path)?;
    let report = ahsare_lang::check_report_file_with(&without_verbatim_prefix(&canon), opts);
    let inside = |f: &Value| {
        f.as_str()
            .and_then(|f| std::fs::canonicalize(f).ok())
            .is_some_and(|f| f.starts_with(canon_root))
    };
    let files = report["files"].as_array().cloned().unwrap_or_default();
    if !files.iter().all(inside) {
        return Err("Access denied: the program imports a file outside AHSARE_MCP_ROOT".into());
    }
    Ok(report)
}

fn program_path(canon_root: &Path, raw_path: &str) -> Result<PathBuf, String> {
    const DENIED: &str = "Access denied: the program must lie inside AHSARE_MCP_ROOT";
    let relative = Path::new(raw_path);
    if relative.is_absolute()
        || relative.components().any(|c| {
            !matches!(
                c,
                std::path::Component::Normal(_) | std::path::Component::CurDir
            )
        })
    {
        return Err(DENIED.into());
    }
    if relative.extension().and_then(|e| e.to_str()) != Some("ahs") {
        return Err("Argument 'path' must name a .ahs file".into());
    }
    let canon = std::fs::canonicalize(canon_root.join(relative))
        .map_err(|_| "Program file not found inside AHSARE_MCP_ROOT".to_string())?;
    if !canon.starts_with(canon_root) || !canon.is_file() {
        return Err(DENIED.into());
    }
    let size = std::fs::metadata(&canon)
        .map(|m| m.len())
        .unwrap_or(u64::MAX);
    if size > McpLimits::MAX_SOURCE_BYTES as u64 {
        return Err(format!(
            "Program file ({size} bytes) exceeds maximum limit {} bytes",
            McpLimits::MAX_SOURCE_BYTES
        ));
    }
    Ok(canon)
}

/// A project ID can only resolve to a file already admitted by the MCP root,
/// size limits and verified handle checks. No import opens another path.
fn context_sources(root: &Path) -> Result<std::collections::BTreeMap<String, String>, String> {
    const LIMIT: &str = "E_LIMIT project";
    let mut files = std::collections::BTreeMap::new();
    let mut dirs = vec![root.to_path_buf()];
    let mut left = 8 * 1024 * 1024_usize;
    let mut visited = 0;
    while let Some(dir) = dirs.pop() {
        if std::fs::canonicalize(&dir).map_err(|_| "E_PATH")? != dir || !dir.starts_with(root) {
            return Err("E_PATH".into());
        }
        for item in std::fs::read_dir(dir).map_err(|_| "E_READ")? {
            visited += 1;
            if visited > 100_000 {
                return Err(LIMIT.into());
            }
            let item = item.map_err(|_| "E_READ")?;
            let kind = item.file_type().map_err(|_| "E_READ")?;
            let path = item.path();
            let name = item.file_name().to_string_lossy().to_string();
            if name.starts_with('.') || kind.is_symlink() {
                continue;
            }
            if kind.is_dir() {
                if !matches!(
                    name.as_str(),
                    "node_modules"
                        | "target"
                        | "__pycache__"
                        | "build"
                        | "dist"
                        | "vendor"
                        | "venv"
                ) && !path.join(".git").try_exists().map_err(|_| "E_READ")?
                {
                    dirs.push(path);
                }
                continue;
            }
            let lower = name.to_lowercase();
            if !kind.is_file()
                || !name.ends_with(".ahs")
                || lower.contains("credentials")
                || lower.starts_with("id_rsa")
                || lower.starts_with("id_ed25519")
            {
                continue;
            }
            let key = path
                .strip_prefix(root)
                .map_err(|_| "E_PATH")?
                .to_str()
                .filter(|s| !s.chars().any(char::is_control))
                .ok_or("E_PATH")?;
            #[cfg(windows)]
            let key = &key.replace('\\', "/")[..];
            let canon = program_path(root, key)?;
            let file = open_verified_inside_root(root, &path, &canon).map_err(|_| "E_PATH")?;
            let mut text = String::new();
            file.take(McpLimits::MAX_SOURCE_BYTES as u64 + 1)
                .read_to_string(&mut text)
                .map_err(|_| "E_READ")?;
            check_source_size(&text)?;
            left = left.checked_sub(text.len()).ok_or(LIMIT)?;
            files.insert(key.to_owned(), text);
        }
    }
    Ok(files)
}

fn never_policy(root: &Path) -> Result<Option<String>, String> {
    use ahsare_lang::context::never;
    let path = root.join(never::FILE);
    let meta = match std::fs::symlink_metadata(&path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("E_NEVER_READ".into()),
    };
    if !meta.is_file() || meta.len() > never::MAX_BYTES as u64 {
        return Err("E_NEVER_READ".into());
    }
    let file = open_verified_inside_root(root, &path, &path).map_err(|_| "E_NEVER_READ")?;
    let mut text = String::new();
    file.take(never::MAX_BYTES as u64 + 1)
        .read_to_string(&mut text)
        .map_err(|_| "E_NEVER_READ")?;
    if text.len() > never::MAX_BYTES {
        return Err("E_NEVER_READ".into());
    }
    Ok(Some(text))
}

fn context_in(root: &Path, args: &Value) -> Result<String, String> {
    if args.as_object().is_some_and(|obj| {
        obj.keys().any(|key| {
            !matches!(
                key.as_str(),
                "id" | "impact"
                    | "choices"
                    | "range"
                    | "fill"
                    | "never"
                    | "from"
                    | "compare"
                    | "change"
                    | "diff"
                    | "strict"
                    | "point"
                    | "table"
                    | "infer"
                    | "source"
                    | "cases"
                    | "path"
                    | "function"
                    | "test"
                    | "new"
                    | "bytes"
                    | "preserve"
                    | "callers"
            )
        })
    }) {
        return Err("E_ARGS".into());
    }
    let budget = match args.get("bytes") {
        None => 1024,
        Some(n) => n
            .as_u64()
            .filter(|n| (1..=65536).contains(n))
            .ok_or("E_BYTES")? as usize,
    };
    if let Some(change) = args.get("change") {
        if args
            .as_object()
            .ok_or("E_ARGS")?
            .keys()
            .any(|k| !matches!(k.as_str(), "change" | "strict" | "diff" | "bytes"))
        {
            return Err("E_ARGS".into());
        }
        let flag = |name| {
            args.get(name)
                .map_or(Ok(false), |v| v.as_bool().ok_or("E_ARGS"))
        };
        let strict = flag("strict")?;
        let diff = flag("diff")?;
        let request = change.as_str().ok_or("E_ARGS")?;
        let plan = ahsare_lang::context::intent::plan(
            &context_sources(root)?,
            never_policy(root)?.as_deref(),
            request,
            strict,
        )?;
        for key in plan.writes.keys() {
            let path = root.join(key);
            for dir in path.ancestors().skip(1).take_while(|d| *d != root) {
                if !dir.starts_with(root) || dir.canonicalize().map_err(|_| "E_PATH")? != dir {
                    return Err("E_PATH".into());
                }
                match std::fs::symlink_metadata(dir.join(ahsare_lang::context::never::FILE)) {
                    Ok(_) => return Err("E_NEVER nested policy".into()),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(_) => return Err("E_NEVER_READ".into()),
                }
            }
        }
        let text = plan.render(diff, false, None);
        if text.len() > budget {
            return Err(format!("E_BUDGET need={}", text.len()));
        }
        return Ok(text);
    }
    if args.get("strict").is_some() || args.get("diff").is_some() {
        return Err("E_ARGS".into());
    }
    if let Some(other) = args.get("compare") {
        if args
            .as_object()
            .ok_or("E_ARGS")?
            .keys()
            .any(|k| !matches!(k.as_str(), "compare" | "preserve" | "id" | "bytes"))
        {
            return Err("E_ARGS".into());
        }
        let policy = args
            .get("preserve")
            .map(|v| v.as_str().ok_or("E_POLICY"))
            .transpose()?
            .unwrap_or("same");
        let text = ahsare_lang::context::compare(
            &context_sources(root)?,
            args["id"].as_str().ok_or("E_ID")?,
            other.as_str().ok_or("E_ID")?,
            policy,
        )?;
        if text.len() > budget {
            return Err(format!("E_BUDGET need={}", text.len()));
        }
        return Ok(text);
    }
    if let Some(mode) = args.get("never") {
        if args
            .as_object()
            .ok_or("E_ARGS")?
            .keys()
            .any(|k| !matches!(k.as_str(), "never" | "point" | "id" | "bytes"))
        {
            return Err("E_ARGS".into());
        }
        let mode = mode.as_str().ok_or("E_ARGS")?;
        let id = args
            .get("id")
            .map(|v| v.as_str().ok_or("E_ID"))
            .transpose()?;
        let point = args
            .get("point")
            .map(|v| v.as_str().ok_or("E_ARGS"))
            .transpose()?;
        let policy = never_policy(root)?;
        let files = if mode == "list" {
            Default::default()
        } else {
            context_sources(root)?
        };
        let report =
            ahsare_lang::context::never::inspect(&files, policy.as_deref(), mode, id, point)?
                .render(false);
        if report.len() > budget {
            return Err(format!("E_BUDGET need={}", report.len()));
        }
        return Ok(report);
    }
    if args.get("point").is_some() {
        return Err("E_ARGS".into());
    }
    if let Some(kind) = args.get("choices") {
        let schema = match kind.as_str() {
            Some("schema") => true,
            Some("list") => false,
            _ => return Err("E_ARGS".into()),
        };
        if [
            "path", "function", "test", "new", "impact", "callers", "preserve",
        ]
        .iter()
        .any(|key| args.get(*key).is_some())
        {
            return Err("E_ARGS".into());
        }
        use ahsare_lang::context;
        let infer = match args.get("infer") {
            Some(v) => v.as_bool().ok_or("E_ARGS")?,
            None => false,
        };
        let flag = |name: &str| {
            args.get(name)
                .map(|v| v.as_bool().ok_or("E_ARGS"))
                .transpose()
        };
        let mode = match (infer, flag("range")?.unwrap_or(false)) {
            (false, false) => context::DraftMode::Helpers,
            (true, false) => context::DraftMode::Infer,
            (false, true) => context::DraftMode::Range,
            _ => return Err("E_ARGS".into()),
        };
        let fill = flag("fill")?.unwrap_or(false);
        if fill && (schema || args.get("id").is_none()) {
            return Err("E_ARGS".into());
        }
        let from = args
            .get("from")
            .map(|v| v.as_str().ok_or("E_ID"))
            .transpose()?;
        if from.is_some() && (!fill || args.get("cases").is_some() || args.get("table").is_some()) {
            return Err("E_ARGS".into());
        }
        let table = match args.get("table") {
            Some(t) => context::case_table(t.as_str().ok_or("E_CASE")?)?,
            None => Vec::new(),
        };
        let mut cases: Vec<_> = table.iter().map(String::as_str).collect();
        if let Some(items) = args.get("cases") {
            for item in items.as_array().filter(|v| v.len() <= 32).ok_or("E_CASE")? {
                cases.push(item.as_str().ok_or("E_CASE")?);
            }
        }
        let text = match (args.get("id"), args.get("source")) {
            (Some(id), None) => {
                let files = context_sources(root)?;
                let id = id.as_str().ok_or("E_ID")?;
                if let Some(old) = from {
                    context::transfer(&files, id, old, mode, never_policy(root)?.as_deref())?.report
                } else if fill {
                    context::plan_fill(&files, id, &cases, mode, never_policy(root)?.as_deref())?
                        .report
                } else {
                    context::project_draft(files, id, &cases, schema, mode)?
                }
            }
            (None, Some(source)) => {
                let source = source.as_str().ok_or("E_ARGS")?;
                check_source_size(source)?;
                context::draft(source, &cases, schema, mode)?
            }
            _ => return Err("E_ARGS".into()),
        };
        if text.len() > budget {
            return Err(format!("E_BUDGET need={}", text.len()));
        }
        return Ok(text);
    }
    if ["source", "cases", "table", "infer", "fill", "range", "from"]
        .iter()
        .any(|key| args.get(*key).is_some())
    {
        return Err("E_ARGS".into());
    }
    let policy = args
        .get("preserve")
        .map(|v| v.as_str().ok_or("E_POLICY"))
        .transpose()?;
    if policy.is_some() && (args.get("test").is_none() || args.get("new").is_none()) {
        return Err("E_PAIR preserve requires test new".into());
    }
    let mut callers = Vec::new();
    if let Some(request) = args.get("callers") {
        if args.get("id").is_none() || args.get("test").is_none() || args.get("new").is_none() {
            return Err("E_PAIR callers requires id test new".into());
        }
        let items = request
            .as_array()
            .filter(|v| (1..=8).contains(&v.len()))
            .ok_or("E_CALLER")?;
        for item in items {
            let item = item
                .as_object()
                .filter(|v| v.len() == 2)
                .ok_or("E_CALLER")?;
            let id = item.get("id").and_then(Value::as_str).ok_or("E_CALLER")?;
            let rule = item
                .get("preserve")
                .and_then(Value::as_str)
                .ok_or("E_POLICY")?;
            callers.push((id.to_owned(), rule.to_owned()));
        }
    }
    if let Some(id) = args.get("id") {
        use ahsare_lang::context::{impact, resolve_id, valid_id, ProjectModule};
        let id = id.as_str().filter(|id| valid_id(id)).ok_or("E_ID")?;
        if args.get("path").is_some() || args.get("function").is_some() {
            return Err("E_PAIR id or path+function".into());
        }
        let trace = match args.get("impact") {
            Some(v) => v.as_bool().ok_or("E_IMPACT")?,
            None => false,
        };
        let files = context_sources(root)?;
        let (path, name) = resolve_id(&files, id)?;
        let reply = if trace {
            if args.get("test").is_some() || args.get("new").is_some() {
                return Err("E_PAIR impact or preview".into());
            }
            impact(&files, &path, &name)?
        } else {
            let module = ProjectModule::load(&path, &files, &mut (8 << 20))?;
            match (args.get("test"), args.get("new")) {
                (None, None) => module.describe(&name, budget)?,
                (Some(t), Some(n)) => {
                    let mut change = module
                        .reviewed_delta(
                            &name,
                            t.as_str().ok_or("E_TEST")?,
                            n.as_i64().ok_or("E_RANGE")?,
                            policy,
                            &callers,
                        )
                        .map_err(|e| e.message)?;
                    if let Some(text) = never_policy(root)? {
                        ahsare_lang::context::never::guard_delta(
                            &files,
                            &path,
                            &text,
                            &mut change,
                        )?;
                    }
                    change.report
                }
                _ => return Err("E_PAIR test new".into()),
            }
        };
        if reply.len() > budget {
            return Err(format!("E_BUDGET need={}", reply.len()));
        }
        return Ok(reply);
    }
    if args.get("impact").is_some() {
        return Err("E_ID".into());
    }
    let path = program_path(root, args["path"].as_str().ok_or("E_PATH")?)?;
    let name = args["function"].as_str().ok_or("E_NAME")?;
    let source = std::fs::read_to_string(path).map_err(|_| "E_READ")?;
    check_source_size(&source)?;
    match (args.get("test"), args.get("new")) {
        (None, None) => ahsare_lang::context::describe(&source, name, budget),
        (Some(t), Some(n)) => {
            if never_policy(root)?.is_some() {
                return Err("E_NEVER use project id".into());
            }
            let preview = ahsare_lang::context::delta_with_policy(
                &source,
                name,
                t.as_str().ok_or("E_TEST")?,
                n.as_i64().ok_or("E_RANGE")?,
                policy,
            )?;
            if preview.report.len() > budget {
                return Err(format!("E_BUDGET need={}", preview.report.len()));
            }
            Ok(preview.report)
        }
        _ => Err("E_PAIR test new".into()),
    }
}

/// `path` without the Windows verbatim prefix `\\?\` that `canonicalize` adds to a drive
/// path, so reports show `C:/dir/main.ahs` as the CLI would. Other paths are unchanged.
fn without_verbatim_prefix(path: &Path) -> PathBuf {
    let text = path.display().to_string();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => PathBuf::from(rest),
        _ => path.to_path_buf(),
    }
}

fn tool_verify_kernel(args: &Value) -> Value {
    let Some(source) = args.get("source").and_then(Value::as_str) else {
        return mcp_tool_result("Missing required string argument 'source'".into(), true);
    };

    if let Err(msg) = check_source_size(source) {
        return mcp_tool_result(msg, true);
    }

    let kernel = match parse_ai_kernel(source) {
        Ok(k) => k,
        Err(e) => return mcp_tool_result(format!("AI-DSL parse error: {e}"), true),
    };

    let proof = match verify_shapes(&kernel) {
        Ok(p) => p,
        Err(e) => return mcp_tool_result(format!("Shape verification error: {e}"), true),
    };
    // Shapes alone do not make a kernel executable: dtype and weight-usage rules are
    // enforced when the pipeline is lowered to the tensor IR.
    let ir = match lower_to_ir(&kernel) {
        Ok(ir) => ir,
        Err(e) => return mcp_tool_result(format!("Kernel semantics error: {e}"), true),
    };
    let tokens = estimate_kernel_tokens(&ir, source);
    let tile_sram_bytes = kernel.tile_size * std::mem::size_of::<f32>();

    let mut text = String::new();
    let _ = writeln!(
        text,
        "Kernel Verified: {} (verified={})",
        kernel.name, proof.verified
    );
    let _ = writeln!(
        text,
        "Directives: bare={}, noalloc={}, tile_size={} ({} bytes f32 SRAM)",
        kernel.bare, kernel.noalloc, kernel.tile_size, tile_sram_bytes
    );
    let _ = writeln!(text, "Symbolic Dims: [{}]", kernel.symbolic_dims.join(", "));
    let _ = writeln!(text, "{}", tokens.describe());
    let _ = writeln!(text, "Symbolic Proof Stages ({}):", proof.steps.len());
    for (idx, step) in proof.steps.iter().enumerate() {
        let _ = writeln!(text, "  {}. {}", idx + 1, step);
    }
    let _ = write!(text, "Proof Hash: {}", hex_encode(&proof.proof_hash));

    let reference = tokens.reference.as_ref().map(|r| {
        json!({
            "id": ahsare_ai_dsl::FFN_REFERENCE_ID,
            "pytorch_triton_tokens": r.pytorch_tokens,
            "pytorch_highlevel_tokens": r.pytorch_highlevel_tokens,
            "difference_tokens": r.difference_tokens,
            "savings_percent": r.savings_percent,
            "savings_vs_highlevel_percent": r.savings_vs_highlevel_percent,
        })
    });
    let mut result = mcp_tool_result(text, false);
    result["structuredContent"] = json!({
        "schema": "ahsare.verify_kernel.v1",
        "kernel": kernel.name,
        "shapes_verified": proof.verified,
        "numerics_verified": false,
        "tokens": {
            "kind": "estimate",
            "method": tokens.method,
            "ahsare_tokens": tokens.ahsare_tokens,
            "reference": reference,
        },
    });
    result
}

fn tool_compile_kernel(args: &Value) -> Value {
    let Some(source) = args.get("source").and_then(Value::as_str) else {
        return mcp_tool_result("Missing required string argument 'source'".into(), true);
    };
    let Some(target) = args.get("target").and_then(Value::as_str) else {
        return mcp_tool_result("Missing required string argument 'target'".into(), true);
    };

    if let Err(msg) = check_source_size(source) {
        return mcp_tool_result(msg, true);
    }

    let kernel = match parse_ai_kernel(source) {
        Ok(k) => k,
        Err(e) => return mcp_tool_result(format!("AI-DSL parse error: {e}"), true),
    };

    if let Err(e) = verify_shapes(&kernel) {
        return mcp_tool_result(format!("Shape verification failed: {e}"), true);
    }

    let emitted = match target.to_ascii_lowercase().as_str() {
        "c99" => emit_bare_metal_c(&kernel).map_err(|e| format!("C99 codegen failed: {e}")),
        "wgsl" => emit_wgsl_shader(&kernel).map_err(|e| format!("WGSL codegen failed: {e}")),
        "cuda" => emit_cuda_kernel(&kernel).map_err(|e| format!("CUDA codegen failed: {e}")),
        other => {
            return mcp_tool_result(
                format!("Unsupported target '{other}': expected 'c99', 'wgsl', or 'cuda'"),
                true,
            );
        }
    };

    match emitted {
        Ok(code) => mcp_tool_result(code, false),
        Err(msg) => mcp_tool_result(msg, true),
    }
}

fn check_source_size(source: &str) -> Result<(), String> {
    if source.len() > McpLimits::MAX_SOURCE_BYTES {
        return Err(format!(
            "Argument 'source' ({} bytes) exceeds maximum limit {} bytes",
            source.len(),
            McpLimits::MAX_SOURCE_BYTES
        ));
    }
    Ok(())
}

fn get_positive_usize(args: &Value, key: &str) -> Option<usize> {
    args.get(key)
        .and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok())
        .filter(|&v| v >= 1)
}

fn validate_benchmark_limits(
    batch: usize,
    dim: usize,
    hidden: usize,
    rank: usize,
) -> Result<(), String> {
    if batch > McpLimits::MAX_BATCH {
        return Err(format!(
            "Argument 'batch' ({batch}) exceeds maximum limit {}",
            McpLimits::MAX_BATCH
        ));
    }
    if dim > McpLimits::MAX_DIM {
        return Err(format!(
            "Argument 'dim' ({dim}) exceeds maximum limit {}",
            McpLimits::MAX_DIM
        ));
    }
    if hidden > McpLimits::MAX_HIDDEN {
        return Err(format!(
            "Argument 'hidden' ({hidden}) exceeds maximum limit {}",
            McpLimits::MAX_HIDDEN
        ));
    }
    if rank > dim.min(hidden) {
        return Err(format!(
            "Invalid rank {rank}: must satisfy 1 <= rank <= min(dim, hidden) ({})",
            dim.min(hidden)
        ));
    }

    let w1_elems = dim
        .checked_mul(hidden)
        .ok_or_else(|| "Tensor element count overflow in dim * hidden".to_string())?;
    let w2_elems = hidden
        .checked_mul(dim)
        .ok_or_else(|| "Tensor element count overflow in hidden * dim".to_string())?;
    let act_elems = batch
        .checked_mul(hidden)
        .ok_or_else(|| "Tensor element count overflow in batch * hidden".to_string())?;
    let total_elems = w1_elems
        .checked_add(w2_elems)
        .and_then(|s| s.checked_add(act_elems))
        .ok_or_else(|| "Combined tensor element count overflow".to_string())?;

    if total_elems > McpLimits::MAX_TENSOR_ELEMENTS {
        return Err(format!(
            "Combined tensor elements ({total_elems}) exceed maximum limit {}",
            McpLimits::MAX_TENSOR_ELEMENTS
        ));
    }

    Ok(())
}

fn ensure_all_finite(label: &str, data: &[f32]) -> Result<(), String> {
    let mut nan_count = 0usize;
    let mut inf_count = 0usize;
    for &v in data {
        if v.is_nan() {
            nan_count += 1;
        } else if v.is_infinite() {
            inf_count += 1;
        }
    }
    if nan_count > 0 || inf_count > 0 {
        return Err(format!(
            "Numerical instability in {label}: found {nan_count} NaN and {inf_count} Inf values"
        ));
    }
    Ok(())
}

fn tool_benchmark_matrix(args: &Value) -> Value {
    let Some(batch) = get_positive_usize(args, "batch") else {
        return mcp_tool_result(
            "Argument 'batch' must be a positive integer >= 1".into(),
            true,
        );
    };
    let Some(dim) = get_positive_usize(args, "dim") else {
        return mcp_tool_result(
            "Argument 'dim' must be a positive integer >= 1".into(),
            true,
        );
    };
    let Some(hidden) = get_positive_usize(args, "hidden") else {
        return mcp_tool_result(
            "Argument 'hidden' must be a positive integer >= 1".into(),
            true,
        );
    };
    let Some(rank) = get_positive_usize(args, "rank") else {
        return mcp_tool_result(
            "Argument 'rank' must be a positive integer >= 1".into(),
            true,
        );
    };

    if let Err(msg) = validate_benchmark_limits(batch, dim, hidden, rank) {
        return mcp_tool_result(msg, true);
    }

    match run_benchmark_matrix_inner(batch, dim, hidden, rank) {
        Ok(text) => mcp_tool_result(text, false),
        Err(msg) => mcp_tool_result(msg, true),
    }
}

/// Runs `step` for [`MCP_BENCH_WARMUP`] untimed and up to [`MCP_BENCH_ITERS`] timed iterations
/// against the absolute request `deadline`.
///
/// The deadline is checked before warm-up, between warm-up and measurement, and after every
/// iteration. Once the measured loop starts at least one timed iteration completes; if the
/// deadline is already spent before that point the phase fails with a budget error naming
/// `label`, instead of silently overrunning the request. Returns `(completed_iterations,
/// measured_elapsed)` where the elapsed time covers the measured loop only.
fn run_budgeted(
    label: &str,
    deadline: Instant,
    budget: Duration,
    mut step: impl FnMut() -> Result<(), String>,
) -> Result<(usize, Duration), String> {
    let exhausted = |phase: &str| {
        format!(
            "Time budget of {} ms exhausted before {phase} of {label}",
            budget.as_millis()
        )
    };
    if Instant::now() >= deadline {
        return Err(exhausted("warm-up"));
    }
    for _ in 0..MCP_BENCH_WARMUP {
        step()?;
        if Instant::now() >= deadline {
            break;
        }
    }
    if Instant::now() >= deadline {
        return Err(exhausted("measurement"));
    }
    let mut completed = 0usize;
    let start = Instant::now();
    for _ in 0..MCP_BENCH_ITERS {
        step()?;
        completed += 1;
        if Instant::now() >= deadline {
            break;
        }
    }
    Ok((completed, start.elapsed()))
}

/// Fails with a budget error naming `phase` when the request `deadline` has already passed.
fn check_deadline(deadline: Instant, budget: Duration, phase: &str) -> Result<(), String> {
    if Instant::now() >= deadline {
        return Err(format!(
            "Time budget of {} ms exhausted during {phase}",
            budget.as_millis()
        ));
    }
    Ok(())
}

/// Time left until `deadline`, split evenly across `engines_left` remaining engines.
fn engine_deadline(deadline: Instant, engines_left: u32) -> Instant {
    let now = Instant::now();
    let remaining = deadline.saturating_duration_since(now);
    now + remaining / engines_left.max(1)
}

fn avg_us(completed: usize, total: Duration) -> f64 {
    total.as_secs_f64() * 1e6 / completed.max(1) as f64
}

fn run_benchmark_matrix_inner(
    batch: usize,
    dim: usize,
    hidden: usize,
    rank: usize,
) -> Result<String, String> {
    run_benchmark_matrix_with_budget(batch, dim, hidden, rank, McpLimits::bench_budget())
}

fn run_benchmark_matrix_with_budget(
    batch: usize,
    dim: usize,
    hidden: usize,
    rank: usize,
    budget: Duration,
) -> Result<String, String> {
    // The deadline covers the whole request: setup, warm-up and measured iterations.
    let request_start = Instant::now();
    let deadline = request_start + budget;
    let dense_w1 = DenseMatF32::deterministic_init(dim, hidden, 42);
    let dense_w2 = DenseMatF32::deterministic_init(hidden, dim, 43);
    let x = DenseMatF32::deterministic_init(batch, dim, 7).data;

    check_deadline(deadline, budget, "setup (dense weights)")?;
    let t158_w1 = BitMat158::from_f32_absmean(&dense_w1.data, dim, hidden)
        .map_err(|e| format!("BitMat158 w1 init failed: {e}"))?;
    let t158_w2 = BitMat158::from_f32_absmean(&dense_w2.data, hidden, dim)
        .map_err(|e| format!("BitMat158 w2 init failed: {e}"))?;
    check_deadline(deadline, budget, "setup (ternary weights)")?;
    // Synthetic factors: this tool reports the low-rank engine's memory and latency only,
    // never an accuracy figure, because these factors do not approximate the dense weights.
    let lowrank_prep_start = Instant::now();
    let lr_w1 = LowRankMat::deterministic_init(dim, hidden, rank, 42)
        .map_err(|e| format!("LowRankMat w1 init failed: {e}"))?;
    let lr_w2 = LowRankMat::deterministic_init(hidden, dim, rank, 43)
        .map_err(|e| format!("LowRankMat w2 init failed: {e}"))?;

    let lowrank_prep_ms = lowrank_prep_start.elapsed().as_secs_f64() * 1e3;
    check_deadline(deadline, budget, "setup (low-rank factors)")?;
    let setup_elapsed = request_start.elapsed();
    let dense_bytes = dense_w1.memory_bytes() + dense_w2.memory_bytes();
    let t158_bytes = t158_w1.memory_bytes() + t158_w2.memory_bytes();
    let lowrank_bytes = lr_w1.memory_bytes() + lr_w2.memory_bytes();

    let ram_reduction_t158 = dense_bytes as f64 / t158_bytes.max(1) as f64;
    let ram_reduction_lowrank = dense_bytes as f64 / lowrank_bytes.max(1) as f64;

    // Each timed engine gets an equal share of what is left of the request budget.
    // 1. DenseMatF32 benchmark
    let mut out_dense_h = vec![0.0_f32; batch * hidden];
    let mut out_dense = vec![0.0_f32; batch * dim];
    let (dense_completed, dense_total) =
        run_budgeted("DenseMatF32", engine_deadline(deadline, 3), budget, || {
            dense_w1
                .matmul(black_box(&x), batch, &mut out_dense_h)
                .map_err(|e| format!("DenseMatF32 w1 matmul failed: {e}"))?;
            dense_w2
                .matmul(&out_dense_h, batch, &mut out_dense)
                .map_err(|e| format!("DenseMatF32 w2 matmul failed: {e}"))?;
            black_box(&out_dense);
            Ok(())
        })?;
    ensure_all_finite("DenseMatF32", &out_dense)?;

    // 2. BitMat158::matmul_tmac_simd benchmark
    let mut out_tmac_h = vec![0.0_f32; batch * hidden];
    let mut out_tmac = vec![0.0_f32; batch * dim];
    let (tmac_completed, tmac_total) = run_budgeted(
        "BitMat158 T-MAC SIMD",
        engine_deadline(deadline, 2),
        budget,
        || {
            t158_w1
                .matmul_tmac_simd(black_box(&x), batch, &mut out_tmac_h)
                .map_err(|e| format!("BitMat158 T-MAC w1 matmul failed: {e}"))?;
            t158_w2
                .matmul_tmac_simd(&out_tmac_h, batch, &mut out_tmac)
                .map_err(|e| format!("BitMat158 T-MAC w2 matmul failed: {e}"))?;
            black_box(&out_tmac);
            Ok(())
        },
    )?;
    ensure_all_finite("BitMat158 T-MAC SIMD", &out_tmac)?;

    // 3. Exact add-only BitMat158 reference (run once, untimed)
    let mut out_exact_h = vec![0.0_f32; batch * hidden];
    let mut out_exact = vec![0.0_f32; batch * dim];
    t158_w1
        .matmul_add_only(&x, batch, &mut out_exact_h)
        .map_err(|e| format!("BitMat158 add-only w1 failed: {e}"))?;
    t158_w2
        .matmul_add_only(&out_exact_h, batch, &mut out_exact)
        .map_err(|e| format!("BitMat158 add-only w2 failed: {e}"))?;
    ensure_all_finite("BitMat158 add-only", &out_exact)?;

    // 4. LowRankMat benchmark
    let mut out_lr_h = vec![0.0_f32; batch * hidden];
    let mut out_lr = vec![0.0_f32; batch * dim];
    let mut lr_scratch = vec![0.0_f32; batch * rank];
    let (lr_completed, lr_total) =
        run_budgeted("LowRankMat", engine_deadline(deadline, 1), budget, || {
            lr_w1
                .matmul_factorized(black_box(&x), batch, &mut lr_scratch, &mut out_lr_h)
                .map_err(|e| format!("LowRankMat w1 matmul failed: {e}"))?;
            lr_w2
                .matmul_factorized(&out_lr_h, batch, &mut lr_scratch, &mut out_lr)
                .map_err(|e| format!("LowRankMat w2 matmul failed: {e}"))?;
            black_box(&out_lr);
            Ok(())
        })?;
    ensure_all_finite("LowRankMat", &out_lr)?;

    let completed_iters = dense_completed.min(tmac_completed).min(lr_completed);
    let tmac_vs_ternary = compute_error_metrics(&out_tmac, &out_exact);
    let ternary_vs_fp32 = compute_error_metrics(&out_exact, &out_dense);
    let tmac_vs_fp32 = compute_error_metrics(&out_tmac, &out_dense);

    if tmac_vs_ternary.nan_count > 0
        || tmac_vs_ternary.inf_count > 0
        || ternary_vs_fp32.nan_count > 0
        || ternary_vs_fp32.inf_count > 0
    {
        return Err("Numerical instability detected in benchmark error metrics".into());
    }

    let measured_total = dense_total + tmac_total + lr_total;
    let total_elapsed = request_start.elapsed();
    let simd_backend = active_simd_backend();
    let mut text = String::new();
    let _ = writeln!(
        text,
        "Ahsare Matrix Benchmark (batch={batch}, dim={dim}, hidden={hidden}, rank={rank}, completed_iters={completed_iters})"
    );
    let _ = writeln!(text, "SIMD Backend: {simd_backend}");
    let _ = writeln!(
        text,
        "Timing: total_elapsed_ms={:.3} (whole request: setup + warm-up + measured) | setup_ms={:.3} | measured_ms={:.3} (timed iterations only, all engines) | budget_ms={}",
        total_elapsed.as_secs_f64() * 1e3,
        setup_elapsed.as_secs_f64() * 1e3,
        measured_total.as_secs_f64() * 1e3,
        budget.as_millis()
    );
    if completed_iters < MCP_BENCH_ITERS {
        let _ = writeln!(
            text,
            "Time budget of {} ms reached: iterations per engine were dense={dense_completed}, tmac={tmac_completed}, lowrank={lr_completed} of {MCP_BENCH_ITERS}",
            budget.as_millis()
        );
    }
    let _ = writeln!(
        text,
        "LowRank factors: source=synthetic deterministic factors (NOT derived from the dense weights; no accuracy claim) | rank={rank} | prep={lowrank_prep_ms:.2} ms (not in timed iterations)"
    );
    let _ = writeln!(
        text,
        "Memory: Dense={} bytes | BitMat158={} bytes ({:.2}x RAM reduction) | LowRank (synthetic, r={rank})={} bytes ({:.2}x RAM reduction)",
        dense_bytes, t158_bytes, ram_reduction_t158, lowrank_bytes, ram_reduction_lowrank
    );
    let _ = writeln!(
        text,
        "Latency (avg per iteration): DenseMatF32={:.2} us | BitMat158 T-MAC SIMD={:.2} us | LowRank (synthetic, r={rank})={:.2} us (latency and memory only)",
        avg_us(dense_completed, dense_total),
        avg_us(tmac_completed, tmac_total),
        avg_us(lr_completed, lr_total)
    );
    let _ = writeln!(
        text,
        "Scope: one synthetic single-threaded workload on this host; results do not transfer to other shapes, models or machines."
    );
    let _ = writeln!(
        text,
        "T-MAC vs Ternary Ref: tmac_vs_ternary_cos_sim={:.6}, mae={:.6}, rmse={:.6}, max_abs_err={:.6}",
        tmac_vs_ternary.cosine_sim,
        tmac_vs_ternary.mae,
        tmac_vs_ternary.rmse,
        tmac_vs_ternary.max_abs_err
    );
    let _ = write!(
        text,
        "Ternary vs FP32: ternary_vs_fp32_cos_sim={:.6}, tmac_vs_fp32_cos_sim={:.6}, mae={:.6}, rmse={:.6}, max_abs_err={:.6}",
        ternary_vs_fp32.cosine_sim,
        tmac_vs_fp32.cosine_sim,
        tmac_vs_fp32.mae,
        tmac_vs_fp32.rmse,
        tmac_vs_fp32.max_abs_err
    );

    Ok(text)
}

fn resolve_allowed_root() -> Result<PathBuf, String> {
    let raw_root = match std::env::var("AHSARE_MCP_ROOT") {
        Ok(v) if !v.trim().is_empty() => PathBuf::from(v),
        _ => std::env::current_dir()
            .map_err(|_| "MCP server root directory is unavailable".to_string())?,
    };
    std::fs::canonicalize(&raw_root)
        .map_err(|_| "MCP server root directory is inaccessible".to_string())
}

fn load_sandboxed_safetensors(raw_path: &str) -> Result<(String, Vec<u8>), String> {
    let canon_root = resolve_allowed_root()?;
    load_sandboxed_safetensors_in(&canon_root, raw_path)
}

/// Opens `canon_path` and verifies that the handle we got really is the file inside `canon_root`.
///
/// Path checks done before `open` can be raced (a path component swapped for a symlink between
/// the check and the open). So the check that matters runs on the opened handle: the handle's
/// identity (device + inode on Unix) must equal the identity of the canonical path, the
/// path must still resolve to the same location inside the root, and on Linux the kernel's own
/// record of what the descriptor points at (`/proc/self/fd`) must lie inside the root.
fn open_verified_inside_root(
    canon_root: &Path,
    candidate: &Path,
    canon_path: &Path,
) -> Result<std::fs::File, String> {
    const DENIED: &str = "Access denied: requested path escapes allowed MCP root";
    let file = std::fs::File::open(canon_path)
        .map_err(|_| "Failed to open safetensors file within allowed MCP root".to_string())?;

    // Re-resolve after the open: the path must still lead to the same place inside the root.
    let again = std::fs::canonicalize(candidate).map_err(|_| {
        "Access denied or safetensors file not found within allowed MCP root".to_string()
    })?;
    if again != canon_path || !again.starts_with(canon_root) {
        return Err(DENIED.to_string());
    }
    // A canonical path never contains symlinks; if the final entry is one now, it was swapped.
    let path_meta = std::fs::symlink_metadata(&again)
        .map_err(|_| "Safetensors file metadata could not be read".to_string())?;
    if path_meta.file_type().is_symlink() {
        return Err(DENIED.to_string());
    }
    let handle_meta = file
        .metadata()
        .map_err(|_| "Safetensors file metadata could not be read".to_string())?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if handle_meta.dev() != path_meta.dev() || handle_meta.ino() != path_meta.ino() {
            return Err(DENIED.to_string());
        }
    }
    #[cfg(not(unix))]
    {
        // Without inode identity, fall back to comparing size and modification time.
        if handle_meta.len() != path_meta.len()
            || handle_meta.modified().ok() != path_meta.modified().ok()
        {
            return Err(DENIED.to_string());
        }
    }
    #[cfg(target_os = "linux")]
    {
        use std::os::fd::AsRawFd;
        let real = std::fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd()))
            .map_err(|_| "Safetensors file metadata could not be read".to_string())?;
        if !real.starts_with(canon_root) {
            return Err(DENIED.to_string());
        }
    }
    Ok(file)
}

fn load_sandboxed_safetensors_in(
    canon_root: &Path,
    raw_path: &str,
) -> Result<(String, Vec<u8>), String> {
    if raw_path.trim().is_empty() || raw_path.contains('\0') {
        return Err("Invalid safetensors path".to_string());
    }

    let requested = Path::new(raw_path);
    let candidate = if requested.is_relative() {
        canon_root.join(requested)
    } else {
        requested.to_path_buf()
    };

    let canon_path = std::fs::canonicalize(&candidate).map_err(|_| {
        "Access denied or safetensors file not found within allowed MCP root".to_string()
    })?;

    if !canon_path.starts_with(canon_root) {
        return Err("Access denied: requested path escapes allowed MCP root".to_string());
    }

    let is_safetensors = canon_path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| ext == "safetensors");
    if !is_safetensors {
        return Err("Invalid file type: expected a .safetensors regular file".to_string());
    }

    // Open once and take both the metadata and the contents from that handle, so the file
    // that is size-checked is the file that is read. The read itself is capped as well: a
    // file that grows after the check can never make the server buffer more than the limit.
    let max_bytes = McpLimits::max_file_bytes();
    let file = open_verified_inside_root(canon_root, &candidate, &canon_path)?;
    let meta = file
        .metadata()
        .map_err(|_| "Safetensors file metadata could not be read".to_string())?;
    if !meta.is_file() {
        return Err("Invalid path: expected a regular .safetensors file".to_string());
    }
    if meta.len() > max_bytes {
        return Err(format!(
            "File size ({} bytes) exceeds maximum limit ({max_bytes} bytes)",
            meta.len()
        ));
    }
    let mut bytes = Vec::new();
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|_| "Failed to read safetensors file within allowed MCP root".to_string())?;
    if bytes.len() as u64 > max_bytes {
        return Err(format!(
            "File size exceeds maximum limit ({max_bytes} bytes)"
        ));
    }
    let label = canon_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("model.safetensors")
        .to_string();
    Ok((label, bytes))
}

fn format_opt_metric(val: Option<f64>) -> String {
    match val {
        Some(v) => format!("{v:.6}"),
        None => "N/A".to_string(),
    }
}

fn tool_quantize_safetensors(args: &Value) -> Value {
    let Some(path) = args.get("path").and_then(Value::as_str) else {
        return mcp_tool_result("Missing required string argument 'path'".into(), true);
    };

    let (source_label, bytes) = if path == "demo" {
        ("demo".to_string(), write_demo_safetensors(128, 256))
    } else {
        match load_sandboxed_safetensors(path) {
            Ok(pair) => pair,
            Err(msg) => return mcp_tool_result(msg, true),
        }
    };

    let report = match quantize_safetensors_to_t158(&bytes) {
        Ok(r) => r,
        Err(e) => {
            return mcp_tool_result(format!("SafeTensors quantization failed: {e}"), true);
        }
    };

    let mut text = String::new();
    let _ = writeln!(
        text,
        "SafeTensors 1.58-Bit Quantization Report (source={source_label}, layers={}):",
        report.layers.len()
    );
    for layer in &report.layers {
        let _ = writeln!(
            text,
            "  - {} {:?} [{}]: source={} B, fp32={} B, t158={} B ({:.2}x vs FP32), cosine_sim={:.6}, mae={:.6}, rmse={:.6}, max_abs_err={:.6}",
            layer.name,
            layer.shape,
            layer.source_dtype.as_str(),
            layer.source_bytes,
            layer.fp32_bytes,
            layer.t158_bytes,
            layer.ram_reduction_vs_fp32,
            layer.cosine_sim_tmac_vs_dense,
            layer.mae,
            layer.rmse,
            layer.max_abs_err
        );
    }
    let _ = write!(
        text,
        "Totals: source={} B, fp32={} B, t158={} B, overall_ram_reduction_vs_fp32={:.2}x, min_cosine_sim={}, quantized_coverage_pct={:.2}%, preserved_tensors={}, estimated_peak_ram_bytes={} B, mae={}, rmse={}, max_abs_err={}",
        report.total_source_bytes,
        report.total_fp32_bytes,
        report.total_t158_bytes,
        report.overall_ram_reduction_vs_fp32,
        format_opt_metric(report.min_cosine_sim),
        report.quantized_coverage_pct,
        report.preserved_tensors,
        report.estimated_peak_ram_bytes,
        format_opt_metric(report.mae),
        format_opt_metric(report.rmse),
        format_opt_metric(report.max_abs_err)
    );
    // The server process is long-lived, so its high-water mark covers every earlier request
    // too; it is an upper bound for this call, not a per-call measurement.
    let _ = write!(
        text,
        "\nserver_process_peak_rss_bytes={}",
        peak_rss_bytes().map_or_else(|| "N/A".to_string(), |b| format!("{b} B"))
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
        assert_eq!(
            res.get("protocolVersion").and_then(Value::as_str),
            Some("2024-11-05")
        );
        assert!(res.get("capabilities").unwrap().get("tools").is_some());
        let info = res.get("serverInfo").unwrap();
        assert_eq!(info.get("name").and_then(Value::as_str), Some("ahsare-mcp"));
        assert_eq!(
            info.get("version").and_then(Value::as_str),
            Some(env!("CARGO_PKG_VERSION"))
        );

        let notif = r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#;
        assert_eq!(handle_jsonrpc_line(notif), None);

        let generic_notif =
            r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":1}}"#;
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
        assert_eq!(tools.len(), TOOL_NAMES.len());
        let names: Vec<&str> = tools
            .iter()
            .map(|t| t.get("name").and_then(Value::as_str).unwrap())
            .collect();
        assert_eq!(
            names,
            vec![
                "ahsare_capabilities",
                "ahsare_check_program",
                "ahsare_context",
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
        assert!(text.contains("Token estimate (heuristic estimate"));
        assert!(text.contains("% saved"));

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
        assert!(text.contains("completed_iters=20"));
        assert!(text.contains("RAM reduction"));
        assert!(text.contains("source=synthetic deterministic factors"));
        assert!(text.contains("LowRank (synthetic, r=16)"));
        assert!(text.contains("rank=16 | prep="));
        assert!(text.contains("total_elapsed_ms=") && text.contains("measured_ms="));
        assert!(!text.contains("truncated"));
        assert!(text.contains("tmac_vs_ternary_cos_sim="));
        assert!(text.contains("ternary_vs_fp32_cos_sim="));
        assert!(text.contains("mae="));
        assert!(text.contains("rmse="));
        assert!(text.contains("max_abs_err="));
        assert!(text.contains("us"));
    }

    #[test]
    fn mcp_tool_benchmark_matrix_rejects_oom_limits_before_alloc() {
        for (batch, dim, hidden, rank) in [
            (10_000usize, 64usize, 128usize, 16usize),
            (4, 50_000, 128, 16),
            (4, 64, 50_000, 16),
            (1, 4096, 4096, 16), // 4096*4096*2 + 4096 > MAX_TENSOR_ELEMENTS
        ] {
            let req = serde_json::to_string(&json!({
                "jsonrpc": "2.0",
                "id": 21,
                "method": "tools/call",
                "params": {
                    "name": "ahsare_benchmark_matrix",
                    "arguments": {
                        "batch": batch,
                        "dim": dim,
                        "hidden": hidden,
                        "rank": rank,
                    },
                },
            }))
            .unwrap();
            let resp = handle_jsonrpc_line(&req).unwrap();
            let (text, is_error) = extract_tool_text(&resp);
            assert!(
                is_error,
                "expected OOM limit error for ({batch},{dim},{hidden},{rank}), got: {text}"
            );
            assert!(
                text.contains("exceed") || text.contains("overflow"),
                "unexpected limit error message: {text}"
            );
        }
    }

    #[test]
    fn mcp_tool_quantize_safetensors_demo_and_sandboxing_cases() {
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
        assert!(text.contains("quantized_coverage_pct="));
        assert!(text.contains("preserved_tensors=1"));
        assert!(text.contains("estimated_peak_ram_bytes="));

        // Path traversal and outside-root paths must be rejected cleanly without echoing host paths.
        for bad_path in [
            "../../etc/passwd",
            "/etc/passwd",
            "/nonexistent/model.safetensors",
            "Cargo.toml",
        ] {
            let bad_req = serde_json::to_string(&json!({
                "jsonrpc": "2.0",
                "id": 31,
                "method": "tools/call",
                "params": {
                    "name": "ahsare_quantize_safetensors",
                    "arguments": {
                        "path": bad_path,
                    },
                },
            }))
            .unwrap();
            let bad_resp = handle_jsonrpc_line(&bad_req).unwrap();
            let (msg, is_err) = extract_tool_text(&bad_resp);
            assert!(is_err, "expected rejection for '{bad_path}', got: {msg}");
            assert!(
                !msg.contains(bad_path),
                "error message must not echo sensitive path '{bad_path}': {msg}"
            );
        }

        // Valid .safetensors file inside current working directory succeeds.
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_file(&self.0);
            }
        }
        let rel_name = format!("mcp_test_valid_{}.safetensors", std::process::id());
        let local_path = std::env::current_dir().unwrap().join(&rel_name);
        let _guard = Cleanup(local_path.clone());
        std::fs::write(&local_path, write_demo_safetensors(32, 64)).unwrap();

        let ok_req = serde_json::to_string(&json!({
            "jsonrpc": "2.0",
            "id": 32,
            "method": "tools/call",
            "params": {
                "name": "ahsare_quantize_safetensors",
                "arguments": {
                    "path": rel_name,
                },
            },
        }))
        .unwrap();
        let ok_resp = handle_jsonrpc_line(&ok_req).unwrap();
        let (ok_text, ok_err) = extract_tool_text(&ok_resp);
        assert!(!ok_err, "expected sandboxed file to succeed: {ok_text}");
        assert!(ok_text.contains("overall_ram_reduction_vs_fp32="));
    }

    #[test]
    fn sandbox_loader_accepts_inside_files_and_rejects_symlinks_that_escape_the_root() {
        let base = std::env::temp_dir().join(format!("ahsare_mcp_sandbox_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let root = base.join("root");
        let outside = base.join("outside");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        let canon_root = std::fs::canonicalize(&root).unwrap();
        let bytes = write_demo_safetensors(16, 32);
        std::fs::write(root.join("ok.safetensors"), &bytes).unwrap();
        std::fs::write(outside.join("secret.safetensors"), &bytes).unwrap();

        let (label, loaded) = load_sandboxed_safetensors_in(&canon_root, "ok.safetensors").unwrap();
        assert_eq!(label, "ok.safetensors");
        assert_eq!(loaded, bytes);

        // Paths that name outside files directly are rejected.
        let abs_outside = outside.join("secret.safetensors");
        assert!(load_sandboxed_safetensors_in(&canon_root, abs_outside.to_str().unwrap()).is_err());
        assert!(
            load_sandboxed_safetensors_in(&canon_root, "../outside/secret.safetensors").is_err()
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            // File symlink and directory symlink pointing outside the root.
            symlink(&abs_outside, root.join("link.safetensors")).unwrap();
            symlink(&outside, root.join("dirlink")).unwrap();
            for p in ["link.safetensors", "dirlink/secret.safetensors"] {
                let err = load_sandboxed_safetensors_in(&canon_root, p).unwrap_err();
                assert!(err.contains("escapes"), "{p}: {err}");
            }
            // A symlink that stays inside the root is fine.
            symlink(root.join("ok.safetensors"), root.join("inner.safetensors")).unwrap();
            assert!(load_sandboxed_safetensors_in(&canon_root, "inner.safetensors").is_ok());

            // Swap race: the canonical path is checked, then replaced by a symlink to an
            // outside file before the open. The verification on the opened handle rejects it.
            let target = root.join("race.safetensors");
            std::fs::write(&target, &bytes).unwrap();
            let canon_target = std::fs::canonicalize(&target).unwrap();
            std::fs::remove_file(&target).unwrap();
            symlink(&abs_outside, &target).unwrap();
            assert!(open_verified_inside_root(&canon_root, &target, &canon_target).is_err());
        }
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn mcp_serve_bounds_request_lines_and_survives_bad_input() {
        // read_bounded_line: exact-limit lines pass, longer ones are dropped but drained.
        let mut input = io::Cursor::new(b"abcd\nabcde\r\nxy\n\nlast".to_vec());
        assert_eq!(
            read_bounded_line(&mut input, 4).unwrap(),
            Some(RequestLine::Line(b"abcd".to_vec()))
        );
        assert_eq!(
            read_bounded_line(&mut input, 4).unwrap(),
            Some(RequestLine::TooLong)
        );
        assert_eq!(
            read_bounded_line(&mut input, 4).unwrap(),
            Some(RequestLine::Line(b"xy".to_vec()))
        );
        assert_eq!(
            read_bounded_line(&mut input, 4).unwrap(),
            Some(RequestLine::Line(Vec::new()))
        );
        assert_eq!(
            read_bounded_line(&mut input, 4).unwrap(),
            Some(RequestLine::Line(b"last".to_vec()))
        );
        assert_eq!(read_bounded_line(&mut input, 4).unwrap(), None);

        // A tiny reader buffer forces the over-long line to span many fill_buf calls.
        let huge = vec![b'x'; 10_000];
        let mut stream = huge.clone();
        stream.extend_from_slice(b"\nok\n");
        let mut small_buf = io::BufReader::with_capacity(16, io::Cursor::new(stream));
        assert_eq!(
            read_bounded_line(&mut small_buf, 64).unwrap(),
            Some(RequestLine::TooLong)
        );
        assert_eq!(
            read_bounded_line(&mut small_buf, 64).unwrap(),
            Some(RequestLine::Line(b"ok".to_vec()))
        );

        // End to end: an over-long line, invalid UTF-8 and malformed JSON each get an error
        // response and the server keeps answering the requests that follow.
        let mut session = Vec::new();
        session.extend_from_slice(&vec![b'{'; McpLimits::MAX_LINE_BYTES + 1]);
        session.push(b'\n');
        session.extend_from_slice(&[0xff, 0xfe, b'\n']);
        session.extend_from_slice(b"{not json\n");
        session
            .extend_from_slice(b"{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n");
        session.extend_from_slice(b"{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"tools/list\"}");
        let mut output = Vec::new();
        serve(io::Cursor::new(session), &mut output).unwrap();
        let responses: Vec<Value> = String::from_utf8(output)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(responses.len(), 4, "notification must not be answered");
        let code = |v: &Value| {
            v.get("error")
                .and_then(|e| e.get("code"))
                .and_then(Value::as_i64)
        };
        assert_eq!(code(&responses[0]), Some(-32600));
        assert!(responses[0]["error"]["message"]
            .as_str()
            .unwrap()
            .contains("byte limit"));
        assert_eq!(code(&responses[1]), Some(-32700));
        assert_eq!(code(&responses[2]), Some(-32700));
        assert_eq!(responses[3]["id"], json!(7));
        assert!(responses[3]["result"]["tools"].is_array());
    }

    #[test]
    fn mcp_limits_parse_environment_overrides_safely() {
        assert_eq!(parse_limit(None, 10, 100), 10);
        assert_eq!(parse_limit(Some("25"), 10, 100), 25);
        assert_eq!(parse_limit(Some(" 25 "), 10, 100), 25);
        assert_eq!(
            parse_limit(Some("1000"), 10, 100),
            100,
            "clamped to the hard maximum"
        );
        for bad in ["0", "-5", "abc", "", "1e3", "18446744073709551616"] {
            assert_eq!(
                parse_limit(Some(bad), 10, 100),
                10,
                "`{bad}` must fall back"
            );
        }
    }

    #[test]
    fn mcp_benchmark_honours_time_budget() {
        // A zero budget is spent before any work completes: the whole request fails fast
        // with a budget error instead of running setup, warm-up and a first step anyway.
        let err = run_benchmark_matrix_with_budget(2, 32, 48, 4, Duration::ZERO).unwrap_err();
        assert!(err.contains("Time budget of 0 ms exhausted"), "{err}");
        assert!(err.contains("setup"), "{err}");

        // A tiny budget on a workload whose setup alone takes longer must also fail.
        let err = run_benchmark_matrix_with_budget(1, 512, 512, 8, Duration::from_micros(50))
            .unwrap_err();
        assert!(err.contains("exhausted"), "{err}");

        // A generous budget completes and reports total and measured time separately.
        let text = run_benchmark_matrix_with_budget(2, 32, 48, 4, Duration::from_secs(60)).unwrap();
        assert!(text.contains("completed_iters=20"), "{text}");
        let field = |name: &str| -> f64 {
            let rest = text.split(name).nth(1).expect(name);
            rest.split(|c: char| !(c.is_ascii_digit() || c == '.'))
                .next()
                .unwrap()
                .parse()
                .unwrap()
        };
        let total = field("total_elapsed_ms=");
        let measured = field("measured_ms=");
        assert!(total >= measured, "total {total} < measured {measured}");
        assert!(text.contains("setup_ms="), "{text}");

        let mut calls = 0usize;
        let budget = Duration::from_secs(3600);
        let (completed, _) = run_budgeted("t", Instant::now() + budget, budget, || {
            calls += 1;
            Ok(())
        })
        .unwrap();
        assert_eq!(completed, MCP_BENCH_ITERS);
        assert_eq!(calls, MCP_BENCH_ITERS + MCP_BENCH_WARMUP);

        let failing: Result<(usize, Duration), String> = run_budgeted(
            "t",
            Instant::now() + Duration::from_secs(1),
            Duration::from_secs(1),
            || Err("boom".to_string()),
        );
        assert_eq!(failing.unwrap_err(), "boom");
    }

    #[test]
    fn run_budgeted_checks_the_deadline_between_phases() {
        let step_ms = Duration::from_millis(4);
        let budget = Duration::from_millis(10);

        // Deadline expires while measuring: at least one but fewer than all iterations run.
        let mut calls = 0usize;
        let res = run_budgeted("t", Instant::now() + budget, budget, || {
            calls += 1;
            if calls > MCP_BENCH_WARMUP {
                std::thread::sleep(step_ms);
            }
            Ok(())
        });
        let (completed, measured) = res.unwrap();
        assert!((1..MCP_BENCH_ITERS).contains(&completed), "{completed}");
        assert!(measured >= step_ms);

        // Warm-up alone overruns the deadline: no measurement is started.
        let mut calls = 0usize;
        let err = run_budgeted("t", Instant::now() + budget, budget, || {
            calls += 1;
            std::thread::sleep(Duration::from_millis(15));
            Ok(())
        })
        .unwrap_err();
        assert!(err.contains("exhausted before measurement"), "{err}");
        assert_eq!(calls, 1, "warm-up must stop at the deadline");

        // Deadline already past: nothing runs at all.
        let mut ran = false;
        let err = run_budgeted("t", Instant::now(), Duration::ZERO, || {
            ran = true;
            Ok(())
        })
        .unwrap_err();
        assert!(err.contains("exhausted before warm-up"), "{err}");
        assert!(!ran);
    }

    #[test]
    fn mcp_tools_reject_oversized_and_semantically_invalid_kernels() {
        let call = |name: &str, args: Value| {
            let req = serde_json::to_string(&json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "tools/call",
                "params": { "name": name, "arguments": args },
            }))
            .unwrap();
            extract_tool_text(&handle_jsonrpc_line(&req).unwrap())
        };

        let huge_source = " ".repeat(McpLimits::MAX_SOURCE_BYTES + 1);
        for (name, args) in [
            ("ahsare_verify_kernel", json!({ "source": huge_source })),
            (
                "ahsare_compile_kernel",
                json!({ "source": huge_source, "target": "c99" }),
            ),
        ] {
            let (text, is_error) = call(name, args);
            assert!(
                is_error && text.contains("exceeds maximum limit"),
                "{name}: {text}"
            );
        }

        // Shapes line up, but the kernel returns an integer tensor from a float pipeline:
        // verification must not report it as verified.
        let bad_dtype = "@tile(64) fn k[B,D,H](x:f32[B,D], w1:t158[D,H]) -> i8[B,H]: rms(x) |> w1";
        let (text, is_error) = call("ahsare_verify_kernel", json!({ "source": bad_dtype }));
        assert!(is_error, "expected a semantics error, got: {text}");

        // A weight format the C99 generator does not implement is an error, never ternary code.
        let sparse = "@tile(64) fn k[B,D,H](x:f32[B,D], w1:sp24[D,H]) -> f32[B,H]: rms(x) |> w1";
        let (text, is_error) = call(
            "ahsare_compile_kernel",
            json!({ "source": sparse, "target": "c99" }),
        );
        assert!(is_error && text.contains("C99 codegen failed"), "{text}");
        let (text, is_error) = call("ahsare_verify_kernel", json!({ "source": sparse }));
        assert!(!is_error, "sp24 kernels still verify: {text}");
    }

    #[test]
    fn mcp_malformed_json_and_unknown_method_errors() {
        let bad_json = handle_jsonrpc_line("{not valid json").unwrap();
        let parsed: Value = serde_json::from_str(&bad_json).unwrap();
        assert_eq!(parsed.get("id").unwrap(), &Value::Null);
        assert_eq!(
            parsed
                .get("error")
                .unwrap()
                .get("code")
                .and_then(Value::as_i64),
            Some(-32700)
        );

        let unknown_method =
            handle_jsonrpc_line(r#"{"jsonrpc":"2.0","id":99,"method":"resources/list"}"#).unwrap();
        let parsed_unk: Value = serde_json::from_str(&unknown_method).unwrap();
        assert_eq!(
            parsed_unk
                .get("error")
                .unwrap()
                .get("code")
                .and_then(Value::as_i64),
            Some(-32601)
        );

        let unknown_tool = handle_jsonrpc_line(
            r#"{"jsonrpc":"2.0","id":100,"method":"tools/call","params":{"name":"no_such_tool","arguments":{}}}"#,
        )
        .unwrap();
        let parsed_tool: Value = serde_json::from_str(&unknown_tool).unwrap();
        assert_eq!(
            parsed_tool
                .get("error")
                .unwrap()
                .get("code")
                .and_then(Value::as_i64),
            Some(-32602)
        );

        let bad_version =
            handle_jsonrpc_line(r#"{"jsonrpc":"1.0","id":101,"method":"tools/list"}"#).unwrap();
        let parsed_ver: Value = serde_json::from_str(&bad_version).unwrap();
        assert_eq!(
            parsed_ver
                .get("error")
                .unwrap()
                .get("code")
                .and_then(Value::as_i64),
            Some(-32600)
        );
    }

    fn call(name: &str, arguments: Value) -> Value {
        let req = json!({
            "jsonrpc": "2.0", "id": 9, "method": "tools/call",
            "params": { "name": name, "arguments": arguments },
        });
        let line = handle_jsonrpc_line(&req.to_string()).unwrap();
        serde_json::from_str::<Value>(&line).unwrap()["result"].clone()
    }

    #[test]
    fn capabilities_name_the_build_and_what_it_offers() {
        let r = call("ahsare_capabilities", json!({}));
        assert_eq!(r["isError"], false);
        let caps = &r["structuredContent"];
        assert_eq!(caps["schema"], "ahsare.capabilities.v1");
        assert_eq!(caps["ahsare_version"], env!("CARGO_PKG_VERSION"));
        assert_eq!(
            caps["check_report_version"],
            ahsare_lang::CHECK_REPORT_VERSION
        );
        assert_eq!(caps["mcp_tools"], json!(TOOL_NAMES));
        assert_eq!(caps["runs_programs"], false);
        assert_eq!(caps["engines"]["interpreter"]["available"], true);
        assert!(caps["semantics"]["integer_division"]
            .as_str()
            .unwrap()
            .contains("-2"));
        let text = r["content"][0]["text"].as_str().unwrap();
        assert!(text.starts_with(&format!("ahsare {}", env!("CARGO_PKG_VERSION"))));
    }

    #[test]
    fn check_program_returns_the_cli_report_for_source() {
        let source = "print(nope)\nf():\n    print(nope)\n    print(nope)\n";
        let r = call("ahsare_check_program", json!({ "source": source }));
        assert_eq!(
            r["isError"], false,
            "a report with errors is a successful call"
        );
        let report = &r["structuredContent"];
        let opts = ahsare_lang::CheckOptions {
            native: false,
            max_errors: 3,
        };
        let direct = ahsare_lang::check_report_with(source, "main.ahs", &opts);
        assert_eq!(report, &direct);
        assert_eq!(report["kind"], "snapshot");
        assert_eq!(report["ok"], false);
        assert_eq!(report["counts"]["errors"], 3);
        let text = r["content"][0]["text"].as_str().unwrap();
        assert!(
            text.starts_with("check ok=false complete=true errors=3 warnings=0 (program not run)"),
            "{text}"
        );

        let named = call(
            "ahsare_check_program",
            json!({ "source": "print(1)\n", "file": "calc.ahs", "native": true, "max_errors": 5 }),
        );
        assert_eq!(named["structuredContent"]["file"], "calc.ahs");
        assert_eq!(named["structuredContent"]["ok"], true);
        assert_eq!(named["structuredContent"]["options"]["max_errors"], 5);
        assert_eq!(
            named["structuredContent"]["native_build"]["supported"],
            true
        );
    }

    #[test]
    fn check_program_rejects_bad_arguments() {
        for (args, why) in [
            (json!({}), "Missing argument"),
            (json!({ "source": "1", "path": "a.ahs" }), "not both"),
            (json!({ "source": 5 }), "must be a string"),
            (json!({ "source": "1", "file": "" }), "non-empty"),
            (json!({ "source": "1", "native": "yes" }), "boolean"),
            (json!({ "source": "1", "max_errors": 0 }), "from 1 to 50"),
            (json!({ "source": "1", "max_errors": 51 }), "from 1 to 50"),
            (
                json!({ "source": "x".repeat(McpLimits::MAX_SOURCE_BYTES + 1) }),
                "exceeds",
            ),
        ] {
            let r = call("ahsare_check_program", args.clone());
            assert_eq!(r["isError"], true, "{args}");
            let text = r["content"][0]["text"].as_str().unwrap();
            assert!(text.contains(why), "{args}: {text}");
            assert!(r.get("structuredContent").is_none());
        }
    }

    #[test]
    fn check_program_paths_stay_inside_the_root() {
        let base = std::env::temp_dir().join(format!("ahsare_mcp_check_{}", std::process::id()));
        let root = base.join("root");
        std::fs::create_dir_all(root.join("lib")).unwrap();
        std::fs::write(
            root.join("lib/geo.ahs"),
            "fn alan(x):\n    return x * nope\n",
        )
        .unwrap();
        std::fs::write(
            root.join("main.ahs"),
            "al \"lib/geo\"\nprint(geo.alan(2))\n",
        )
        .unwrap();
        std::fs::write(base.join("outside.ahs"), "fn f():\n    return 1\n").unwrap();
        std::fs::write(
            root.join("escape.ahs"),
            "al \"../outside\"\nprint(outside.f())\n",
        )
        .unwrap();
        std::fs::write(root.join("notes.txt"), "print(1)\n").unwrap();
        let root = std::fs::canonicalize(&root).unwrap();

        let r = tool_check_program_in(&root, &json!({ "path": "main.ahs" }));
        assert_eq!(r["isError"], false, "{r}");
        let report = &r["structuredContent"];
        assert_eq!(report["files"].as_array().unwrap().len(), 2);
        let shown = report["diagnostics"][0]["file"].as_str().unwrap();
        assert!(shown.ends_with("lib/geo.ahs"), "{shown}");
        assert!(
            !shown.contains('?'),
            "no verbatim prefix in reports: {shown}"
        );
        assert_eq!(
            without_verbatim_prefix(Path::new(r"\\?\C:\p\main.ahs")),
            PathBuf::from(r"C:\p\main.ahs")
        );
        assert_eq!(
            without_verbatim_prefix(Path::new(r"\\?\UNC\host\share\a.ahs")),
            PathBuf::from(r"\\?\UNC\host\share\a.ahs")
        );
        assert_eq!(
            without_verbatim_prefix(Path::new("/p/main.ahs")),
            PathBuf::from("/p/main.ahs")
        );

        for (path, why) in [
            ("../outside.ahs", "Access denied"),
            ("/etc/passwd", "Access denied"),
            ("escape.ahs", "imports a file outside"),
            ("notes.txt", ".ahs file"),
            ("missing.ahs", "not found"),
        ] {
            let r = tool_check_program_in(&root, &json!({ "path": path }));
            assert_eq!(r["isError"], true, "{path}");
            let text = r["content"][0]["text"].as_str().unwrap();
            assert!(text.contains(why), "{path}: {text}");
        }
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn verify_kernel_marks_tokens_as_an_estimate() {
        let ffn = "@bare @noalloc @tile(64)\nfn ffn[B,D,H](x:f16[B,D], w1:t158[D,H], w2:t158[H,D]) -> f16[B,D]:\n    rms(x) |> (w1 ⊕ silu) |> w2";
        let r = call("ahsare_verify_kernel", json!({ "source": ffn }));
        let tokens = &r["structuredContent"]["tokens"];
        assert_eq!(tokens["kind"], "estimate");
        assert_eq!(r["structuredContent"]["numerics_verified"], false);
        assert_eq!(tokens["reference"]["id"], ahsare_ai_dsl::FFN_REFERENCE_ID);
        // A kernel that computes something else gets no savings figure at all.
        let relu = ffn.replace("silu", "relu");
        let r = call("ahsare_verify_kernel", json!({ "source": relu }));
        assert!(r["structuredContent"]["tokens"]["reference"].is_null());
        assert!(r["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("no savings figure"));
    }
}
