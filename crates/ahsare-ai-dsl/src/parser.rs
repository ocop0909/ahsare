use std::fmt;

use crate::AiDslError;

/// Supported matrix/tensor element representations in the Ahsare AI-DSL.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MatrixDType {
    /// 32-bit IEEE floating point.
    F32,
    /// 16-bit IEEE half-precision floating point.
    F16,
    /// 8-bit signed integer.
    I8,
    /// 1.58-bit ternary weights (`{-1, 0, +1}`), packed 4 weights per byte.
    T158,
    /// 2:4 structured sparsity matrix.
    Sp24,
    /// Low-rank factored matrix.
    Lr,
}

impl MatrixDType {
    /// Parses a dtype token (case-insensitive).
    pub fn parse(raw: &str) -> Result<Self, AiDslError> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "f32" => Ok(Self::F32),
            "f16" => Ok(Self::F16),
            "i8" => Ok(Self::I8),
            "t158" => Ok(Self::T158),
            "sp24" | "sp2:4" => Ok(Self::Sp24),
            "lr" => Ok(Self::Lr),
            other => Err(AiDslError::ParseError(format!(
                "unknown matrix dtype `{other}`"
            ))),
        }
    }

    /// Returns the canonical lowercase DSL identifier for this dtype.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::F32 => "f32",
            Self::F16 => "f16",
            Self::I8 => "i8",
            Self::T158 => "t158",
            Self::Sp24 => "sp24",
            Self::Lr => "lr",
        }
    }
}

impl fmt::Display for MatrixDType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Symbolic tensor shape such as `[B, D]`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SymbolicShape {
    /// Ordered symbolic dimension names or literal sizes.
    pub dims: Vec<String>,
}

impl SymbolicShape {
    /// Creates a new symbolic shape from dimension names.
    pub fn new(dims: Vec<String>) -> Self {
        Self { dims }
    }
}

impl fmt::Display for SymbolicShape {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}]", self.dims.join(","))
    }
}

/// Typed and symbolically shaped kernel parameter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KernelParam {
    /// Parameter identifier.
    pub name: String,
    /// Element representation.
    pub dtype: MatrixDType,
    /// Symbolic tensor shape.
    pub shape: SymbolicShape,
}

/// Supported elementwise and row-wise activation functions in the Ahsare AI-DSL.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Activation {
    /// Identity (no-op) activation.
    Identity,
    /// Sigmoid Linear Unit (`x * sigmoid(x)`), also aliased as `swish`.
    Silu,
    /// Rectified Linear Unit (`max(0, x)`).
    Relu,
    /// Gaussian Error Linear Unit (tanh approximation).
    Gelu,
    /// Hyperbolic tangent.
    Tanh,
    /// Logistic sigmoid (`1 / (1 + exp(-x))`).
    Sigmoid,
    /// Row-wise numerically stable softmax.
    Softmax,
}

impl Activation {
    /// Parses an activation identifier (case-insensitive).
    pub fn parse(raw: &str) -> Result<Self, AiDslError> {
        let trimmed = raw.trim();
        match trimmed.to_ascii_lowercase().as_str() {
            "silu" | "swish" => Ok(Self::Silu),
            "relu" => Ok(Self::Relu),
            "gelu" => Ok(Self::Gelu),
            "tanh" => Ok(Self::Tanh),
            "sigmoid" => Ok(Self::Sigmoid),
            "softmax" => Ok(Self::Softmax),
            "identity" | "none" => Ok(Self::Identity),
            _ => Err(AiDslError::UnsupportedActivation(trimmed.to_string())),
        }
    }

    /// Returns the canonical lowercase DSL identifier for this activation.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Identity => "identity",
            Self::Silu => "silu",
            Self::Relu => "relu",
            Self::Gelu => "gelu",
            Self::Tanh => "tanh",
            Self::Sigmoid => "sigmoid",
            Self::Softmax => "softmax",
        }
    }
}

impl fmt::Display for Activation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A single stage inside an AI-DSL dataflow pipeline (`|>`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PipeOp {
    /// Root-mean-square layer normalization over a named input tensor.
    RmsNorm(String),
    /// Fused matrix multiplication followed by an optional elementwise activation.
    MatMulAct {
        /// Weight parameter name.
        weight: String,
        /// Whether the weight uses add-only ternary (`t158`) arithmetic.
        ternary_add_only: bool,
        /// Optional fused activation.
        activation: Option<Activation>,
    },
    /// Unfused matrix multiplication against a weight parameter.
    MatMul {
        /// Weight parameter name.
        weight: String,
        /// Whether the weight uses add-only ternary (`t158`) arithmetic.
        ternary_add_only: bool,
    },
    /// Standalone activation function.
    Activation(Activation),
}

/// Parsed Ahsare AI-DSL kernel AST and metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiKernel {
    /// Kernel function name.
    pub name: String,
    /// Raw compiler directives attached to the kernel (e.g., `"@bare"`).
    pub directives: Vec<String>,
    /// L1 cache tile size from `@tile(N)` (defaults to `64` if omitted).
    pub tile_size: usize,
    /// Whether `@bare` (no runtime/OS dependency) is enabled.
    pub bare: bool,
    /// Whether `@noalloc` (zero heap allocation) is enabled.
    pub noalloc: bool,
    /// Declared symbolic dimension parameters (e.g., `["B", "D", "H"]`).
    pub symbolic_dims: Vec<String>,
    /// Typed kernel parameters.
    pub params: Vec<KernelParam>,
    /// Return tensor element dtype.
    pub return_dtype: MatrixDType,
    /// Return tensor symbolic shape.
    pub return_shape: SymbolicShape,
    /// Ordered pipeline operations separated by `|>`.
    pub pipeline: Vec<PipeOp>,
    /// Deterministic BLAKE3 digest of the canonical parsed kernel AST.
    pub kernel_hash: [u8; 32],
}

/// Parses an Ahsare AI-DSL kernel definition into an [`AiKernel`] AST.
pub fn parse_ai_kernel(src: &str) -> Result<AiKernel, AiDslError> {
    let cleaned = strip_comments(src);
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return Err(AiDslError::ParseError("empty kernel source".into()));
    }

    let fn_offset = find_fn_keyword(trimmed)
        .ok_or_else(|| AiDslError::ParseError("missing `fn` declaration".into()))?;

    let directive_section = &trimmed[..fn_offset];
    let (directives, tile_size, bare, noalloc) = parse_directives(directive_section)?;

    let fn_section = trimmed[fn_offset + 2..].trim_start();
    let colon_pos = find_top_level_colon(fn_section)
        .ok_or_else(|| AiDslError::ParseError("missing `:` terminating fn signature".into()))?;

    let header = fn_section[..colon_pos].trim();
    let body = fn_section[colon_pos + 1..].trim();
    if body.is_empty() {
        return Err(AiDslError::ParseError(
            "empty pipeline body after `:`".into(),
        ));
    }

    let (name, symbolic_dims, params, return_dtype, return_shape) = parse_header(header)?;
    let pipeline = parse_pipeline(body, &params)?;

    let mut kernel = AiKernel {
        name,
        directives,
        tile_size,
        bare,
        noalloc,
        symbolic_dims,
        params,
        return_dtype,
        return_shape,
        pipeline,
        kernel_hash: [0u8; 32],
    };
    kernel.kernel_hash = compute_kernel_hash(&kernel);
    Ok(kernel)
}

fn strip_comments(src: &str) -> String {
    src.lines()
        .map(|line| {
            let mut out = line;
            if let Some(idx) = out.find("//") {
                out = &out[..idx];
            }
            if let Some(idx) = out.find('#') {
                out = &out[..idx];
            }
            out
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn find_fn_keyword(src: &str) -> Option<usize> {
    let bytes = src.as_bytes();
    let mut i = 0;
    while i + 2 <= bytes.len() {
        if &bytes[i..i + 2] == b"fn" {
            let prev_ok = i == 0 || !is_ident_char(bytes[i - 1] as char);
            let next_ok = i + 2 < bytes.len() && bytes[i + 2].is_ascii_whitespace();
            if prev_ok && next_ok {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

fn find_top_level_colon(src: &str) -> Option<usize> {
    let mut paren_depth = 0usize;
    let mut bracket_depth = 0usize;
    for (idx, ch) in src.char_indices() {
        match ch {
            '(' => paren_depth += 1,
            ')' => paren_depth = paren_depth.saturating_sub(1),
            '[' => bracket_depth += 1,
            ']' => bracket_depth = bracket_depth.saturating_sub(1),
            ':' if paren_depth == 0 && bracket_depth == 0 => {
                // Only treat `:` after `->` as the signature terminator so parameter types
                // never confuse the scanner if parens are malformed.
                if src[..idx].contains("->") {
                    return Some(idx);
                }
            }
            _ => {}
        }
    }
    None
}

fn parse_directives(section: &str) -> Result<(Vec<String>, usize, bool, bool), AiDslError> {
    let mut directives = Vec::new();
    let mut tile_size = 64usize;
    let mut bare = false;
    let mut noalloc = false;

    let mut rest = section.trim();
    while !rest.is_empty() {
        if !rest.starts_with('@') {
            return Err(AiDslError::ParseError(format!(
                "unexpected token before `fn`: `{rest}`"
            )));
        }
        let after_at = &rest[1..];
        let name_end = after_at
            .find(|c: char| c.is_whitespace() || c == '(' || c == '@')
            .unwrap_or(after_at.len());
        let name = &after_at[..name_end];
        if name.is_empty() {
            return Err(AiDslError::ParseError("empty `@` directive".into()));
        }

        let after_name = &after_at[name_end..];
        let (full_directive, arg_opt, next_rest) = if after_name.starts_with('(') {
            let close = after_name.find(')').ok_or_else(|| {
                AiDslError::ParseError(format!("unclosed `(` in directive `@{name}`"))
            })?;
            let arg = after_name[1..close].trim();
            (
                format!("@{name}({arg})"),
                Some(arg),
                after_name[close + 1..].trim_start(),
            )
        } else {
            (format!("@{name}"), None, after_name.trim_start())
        };

        match name {
            "bare" => {
                if arg_opt.is_some() {
                    return Err(AiDslError::ParseError("`@bare` takes no arguments".into()));
                }
                bare = true;
            }
            "noalloc" => {
                if arg_opt.is_some() {
                    return Err(AiDslError::ParseError(
                        "`@noalloc` takes no arguments".into(),
                    ));
                }
                noalloc = true;
            }
            "tile" => {
                let raw_size = arg_opt.ok_or_else(|| {
                    AiDslError::ParseError(
                        "`@tile` requires an integer size, e.g. `@tile(64)`".into(),
                    )
                })?;
                let parsed: usize = raw_size.parse().map_err(|_| {
                    AiDslError::ParseError(format!("invalid tile size `{raw_size}`"))
                })?;
                if parsed == 0 {
                    return Err(AiDslError::ParseError(
                        "`@tile` size must be greater than 0".into(),
                    ));
                }
                tile_size = parsed;
            }
            other => {
                return Err(AiDslError::ParseError(format!(
                    "unknown directive `@{other}`"
                )));
            }
        }

        directives.push(full_directive);
        rest = next_rest;
    }

    Ok((directives, tile_size, bare, noalloc))
}

#[allow(clippy::type_complexity)]
fn parse_header(
    header: &str,
) -> Result<
    (
        String,
        Vec<String>,
        Vec<KernelParam>,
        MatrixDType,
        SymbolicShape,
    ),
    AiDslError,
> {
    let arrow_pos = header
        .rfind("->")
        .ok_or_else(|| AiDslError::ParseError("missing `->` return type in signature".into()))?;
    let lhs = header[..arrow_pos].trim();
    let rhs = header[arrow_pos + 2..].trim();

    let (return_dtype, return_shape) = parse_dtype_and_shape(rhs)?;

    let paren_open = lhs
        .find('(')
        .ok_or_else(|| AiDslError::ParseError("missing `(` in parameter list".into()))?;
    let paren_close = lhs
        .rfind(')')
        .ok_or_else(|| AiDslError::ParseError("missing `)` in parameter list".into()))?;
    if paren_close <= paren_open {
        return Err(AiDslError::ParseError(
            "malformed parameter parentheses".into(),
        ));
    }

    let name_and_dims = lhs[..paren_open].trim();
    let params_raw = lhs[paren_open + 1..paren_close].trim();
    if !lhs[paren_close + 1..].trim().is_empty() {
        return Err(AiDslError::ParseError(format!(
            "unexpected tokens after parameter list: `{}`",
            lhs[paren_close + 1..].trim()
        )));
    }

    let (name, symbolic_dims) = if let Some(br_open) = name_and_dims.find('[') {
        let br_close = name_and_dims
            .rfind(']')
            .ok_or_else(|| AiDslError::ParseError("unclosed `[` in symbolic dims".into()))?;
        let fn_name = name_and_dims[..br_open].trim();
        validate_ident(fn_name, "kernel name")?;
        let dims = split_csv(&name_and_dims[br_open + 1..br_close])?;
        (fn_name.to_string(), dims)
    } else {
        validate_ident(name_and_dims, "kernel name")?;
        (name_and_dims.to_string(), Vec::new())
    };

    let mut params = Vec::new();
    if !params_raw.is_empty() {
        for raw_param in split_top_level_commas(params_raw) {
            params.push(parse_param(raw_param)?);
        }
    }

    Ok((name, symbolic_dims, params, return_dtype, return_shape))
}

fn parse_param(raw: &str) -> Result<KernelParam, AiDslError> {
    let colon = raw
        .find(':')
        .ok_or_else(|| AiDslError::ParseError(format!("missing `:` in parameter `{raw}`")))?;
    let name = raw[..colon].trim();
    validate_ident(name, "parameter name")?;
    let (dtype, shape) = parse_dtype_and_shape(raw[colon + 1..].trim())?;
    Ok(KernelParam {
        name: name.to_string(),
        dtype,
        shape,
    })
}

fn parse_dtype_and_shape(raw: &str) -> Result<(MatrixDType, SymbolicShape), AiDslError> {
    let trimmed = raw.trim();
    let br_open = trimmed.find('[').ok_or_else(|| {
        AiDslError::ParseError(format!("expected shape `[...]` in type `{trimmed}`"))
    })?;
    let br_close = trimmed
        .rfind(']')
        .ok_or_else(|| AiDslError::ParseError(format!("unclosed `[` in type `{trimmed}`")))?;
    if !trimmed[br_close + 1..].trim().is_empty() {
        return Err(AiDslError::ParseError(format!(
            "unexpected trailing tokens in type `{trimmed}`"
        )));
    }
    let dtype = MatrixDType::parse(&trimmed[..br_open])?;
    let dims = split_csv(&trimmed[br_open + 1..br_close])?;
    if dims.is_empty() {
        return Err(AiDslError::ParseError(format!(
            "empty symbolic shape in type `{trimmed}`"
        )));
    }
    Ok((dtype, SymbolicShape::new(dims)))
}

fn parse_pipeline(body: &str, params: &[KernelParam]) -> Result<Vec<PipeOp>, AiDslError> {
    let stages = split_pipeline_stages(body)?;
    if stages.is_empty() {
        return Err(AiDslError::ParseError("empty pipeline".into()));
    }

    let mut ops = Vec::with_capacity(stages.len());
    for stage in stages {
        ops.push(parse_pipe_stage(stage, params)?);
    }
    Ok(ops)
}

fn split_pipeline_stages(body: &str) -> Result<Vec<&str>, AiDslError> {
    let mut stages = Vec::new();
    let mut paren_depth = 0usize;
    let mut start = 0usize;
    let bytes = body.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        match bytes[i] {
            b'(' => {
                paren_depth += 1;
                i += 1;
            }
            b')' => {
                if paren_depth == 0 {
                    return Err(AiDslError::ParseError("unmatched `)` in pipeline".into()));
                }
                paren_depth -= 1;
                i += 1;
            }
            b'|' if paren_depth == 0 && i + 1 < bytes.len() && bytes[i + 1] == b'>' => {
                let seg = body[start..i].trim();
                if seg.is_empty() {
                    return Err(AiDslError::ParseError("empty stage before `|>`".into()));
                }
                stages.push(seg);
                i += 2;
                start = i;
            }
            _ => i += 1,
        }
    }

    if paren_depth != 0 {
        return Err(AiDslError::ParseError("unclosed `(` in pipeline".into()));
    }

    let tail = body[start..].trim();
    if tail.is_empty() {
        return Err(AiDslError::ParseError(
            "trailing `|>` with empty stage".into(),
        ));
    }
    stages.push(tail);
    Ok(stages)
}

fn parse_pipe_stage(raw: &str, params: &[KernelParam]) -> Result<PipeOp, AiDslError> {
    let inner = strip_outer_parens(raw.trim())?;

    // Check for `rms(arg)` or `rmsnorm(arg)`.
    if let Some(arg) = parse_call(inner, &["rms", "rmsnorm"]) {
        validate_ident(arg, "rms argument")?;
        return Ok(PipeOp::RmsNorm(arg.to_string()));
    }

    // Check for fused matmul + activation: `weight ⊕ act` or `weight +^ act`.
    let fused_split = inner
        .find('⊕')
        .map(|idx| (idx, '⊕'.len_utf8()))
        .or_else(|| inner.find("+^").map(|idx| (idx, 2)));

    if let Some((op_idx, op_len)) = fused_split {
        let weight = inner[..op_idx].trim();
        let act_raw = inner[op_idx + op_len..].trim();
        validate_ident(weight, "weight parameter")?;
        validate_ident(act_raw, "activation")?;
        let act = Activation::parse(act_raw)?;
        let ternary_add_only = is_ternary_param(params, weight);
        return Ok(PipeOp::MatMulAct {
            weight: weight.to_string(),
            ternary_add_only,
            activation: Some(act),
        });
    }

    // Standalone activation or plain weight matmul.
    validate_ident(inner, "pipeline stage")?;
    if !params.iter().any(|p| p.name == inner) {
        if let Ok(act) = Activation::parse(inner) {
            return Ok(PipeOp::Activation(act));
        }
    }
    Ok(PipeOp::MatMul {
        weight: inner.to_string(),
        ternary_add_only: is_ternary_param(params, inner),
    })
}

fn parse_call<'a>(expr: &'a str, names: &[&str]) -> Option<&'a str> {
    let open = expr.find('(')?;
    if !expr.ends_with(')') {
        return None;
    }
    let fn_name = expr[..open].trim();
    if names.contains(&fn_name) {
        Some(expr[open + 1..expr.len() - 1].trim())
    } else {
        None
    }
}

fn strip_outer_parens(mut s: &str) -> Result<&str, AiDslError> {
    while s.starts_with('(') && s.ends_with(')') {
        let mut depth = 0usize;
        let mut wraps_entire = true;
        for (idx, ch) in s.char_indices() {
            match ch {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 && idx + ch.len_utf8() < s.len() {
                        wraps_entire = false;
                        break;
                    }
                }
                _ => {}
            }
        }
        if wraps_entire {
            s = s[1..s.len() - 1].trim();
        } else {
            break;
        }
    }
    if s.is_empty() {
        return Err(AiDslError::ParseError(
            "empty parenthesized pipeline stage".into(),
        ));
    }
    Ok(s)
}

fn is_ternary_param(params: &[KernelParam], name: &str) -> bool {
    params
        .iter()
        .find(|p| p.name == name)
        .map(|p| p.dtype == MatrixDType::T158)
        .unwrap_or(false)
}

fn split_top_level_commas(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    for (idx, ch) in s.char_indices() {
        match ch {
            '[' | '(' => depth += 1,
            ']' | ')' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                out.push(s[start..idx].trim());
                start = idx + 1;
            }
            _ => {}
        }
    }
    let tail = s[start..].trim();
    if !tail.is_empty() {
        out.push(tail);
    }
    out
}

fn split_csv(s: &str) -> Result<Vec<String>, AiDslError> {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    let mut items = Vec::new();
    for part in trimmed.split(',') {
        let p = part.trim();
        validate_ident(p, "dimension")?;
        items.push(p.to_string());
    }
    Ok(items)
}

fn validate_ident(s: &str, label: &str) -> Result<(), AiDslError> {
    if s.is_empty() || !s.chars().all(is_ident_char) {
        return Err(AiDslError::ParseError(format!(
            "invalid {label} identifier `{s}`"
        )));
    }
    Ok(())
}

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn compute_kernel_hash(k: &AiKernel) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    h.update(k.name.as_bytes());
    h.update(&[k.bare as u8, k.noalloc as u8]);
    h.update(&(k.tile_size as u64).to_le_bytes());
    for d in &k.directives {
        h.update(d.as_bytes());
        h.update(&[0]);
    }
    for dim in &k.symbolic_dims {
        h.update(dim.as_bytes());
        h.update(&[1]);
    }
    for p in &k.params {
        h.update(p.name.as_bytes());
        h.update(p.dtype.as_str().as_bytes());
        for d in &p.shape.dims {
            h.update(d.as_bytes());
        }
        h.update(&[2]);
    }
    h.update(k.return_dtype.as_str().as_bytes());
    for d in &k.return_shape.dims {
        h.update(d.as_bytes());
    }
    for op in &k.pipeline {
        match op {
            PipeOp::RmsNorm(a) => {
                h.update(b"rms:");
                h.update(a.as_bytes());
            }
            PipeOp::MatMulAct {
                weight,
                ternary_add_only,
                activation,
            } => {
                h.update(b"mma:");
                h.update(weight.as_bytes());
                h.update(&[*ternary_add_only as u8]);
                if let Some(act) = activation {
                    h.update(act.as_str().as_bytes());
                }
            }
            PipeOp::MatMul {
                weight,
                ternary_add_only,
            } => {
                h.update(b"mm:");
                h.update(weight.as_bytes());
                h.update(&[*ternary_add_only as u8]);
            }
            PipeOp::Activation(act) => {
                h.update(b"act:");
                h.update(act.as_str().as_bytes());
            }
        }
        h.update(&[3]);
    }
    *h.finalize().as_bytes()
}
