//! End-to-end multi-layer Llama-architecture Transformer inference engine supporting both
//! FP32 SafeTensors and 1.58-bit `.ahsq` quantized checkpoints with pre-allocated KV-cache,
//! RoPE, causal multi-head attention, SwiGLU MLP, and FP32 vs `.ahsq` evaluation metrics.

use std::time::Instant;

use ahsare_matrix::{silu, BitMat158, DenseMatF32};

use crate::ahsq::{
    error_metrics, group_scaled_matmul, quantize_safetensors_to_ahsq, AhsqModel, AhsqModelConfig,
    AhsqQuantizedLayer, QuantizeOptions, SharedBytes, AHSQ_MODEL_CONFIG_VERSION,
};
use crate::{
    encode_f32_le, encode_safetensors_with_metadata, SafeTensorError, SafeTensorFile, TensorDType,
};

/// Architectural hyperparameters for a Llama-style Transformer model.
#[derive(Debug, Clone, PartialEq)]
pub struct TransformerConfig {
    /// Vocabulary size (`embed_tokens` rows / `lm_head` cols).
    pub vocab_size: usize,
    /// Model hidden dimension (`D`).
    pub dim: usize,
    /// SwiGLU FFN intermediate dimension (`H`).
    pub hidden_dim: usize,
    /// Number of Transformer decoder blocks.
    pub num_layers: usize,
    /// Number of attention (query) heads (`dim % num_heads == 0`).
    pub num_heads: usize,
    /// Number of key/value heads (`num_heads % num_kv_heads == 0`). Equal to `num_heads` for
    /// classic multi-head attention; smaller for grouped-query attention (GQA), where each
    /// group of `num_heads / num_kv_heads` query heads shares one key/value head, so the KV
    /// cache is that many times smaller.
    pub num_kv_heads: usize,
    /// Maximum supported sequence length for the pre-allocated KV-cache.
    pub max_seq_len: usize,
    /// RoPE rotary base frequency (`theta`, typically `10_000.0`).
    pub rope_theta: f32,
    /// RMSNorm epsilon (`1e-5`).
    pub rms_eps: f32,
}

impl TransformerConfig {
    /// Returns a fast micro-Llama configuration for testing and benchmarking (`2` layers, `dim = 64`).
    pub fn demo_micro() -> Self {
        Self {
            vocab_size: 256,
            dim: 64,
            hidden_dim: 128,
            num_layers: 2,
            num_heads: 4,
            num_kv_heads: 4,
            max_seq_len: 128,
            rope_theta: 10_000.0,
            rms_eps: 1e-5,
        }
    }

    /// Width of one attention head (`dim / num_heads`).
    pub fn head_dim(&self) -> usize {
        self.dim / self.num_heads.max(1)
    }

    /// Width of the key/value projections (`num_kv_heads * head_dim`).
    pub fn kv_dim(&self) -> usize {
        self.num_kv_heads * self.head_dim()
    }

    /// Validates all architectural invariants required for forward inference.
    pub fn validate(&self) -> Result<(), SafeTensorError> {
        if self.vocab_size == 0
            || self.dim < 2
            || self.hidden_dim == 0
            || self.num_layers == 0
            || self.num_heads == 0
            || self.num_kv_heads == 0
            || self.max_seq_len == 0
        {
            return Err(SafeTensorError::InvalidModelConfig(
                "all transformer dimensions and counts must be positive (dim >= 2)".into(),
            ));
        }
        if !self.dim.is_multiple_of(self.num_heads) {
            return Err(SafeTensorError::InvalidModelConfig(format!(
                "dim ({}) must be divisible by num_heads ({})",
                self.dim, self.num_heads
            )));
        }
        if !self.num_heads.is_multiple_of(self.num_kv_heads) {
            return Err(SafeTensorError::InvalidModelConfig(format!(
                "num_heads ({}) must be a multiple of num_kv_heads ({})",
                self.num_heads, self.num_kv_heads
            )));
        }
        let head_dim = self.dim / self.num_heads;
        if !head_dim.is_multiple_of(2) {
            return Err(SafeTensorError::InvalidModelConfig(format!(
                "head_dim ({head_dim}) must be even for RoPE"
            )));
        }
        if !self.rope_theta.is_finite() || self.rope_theta <= 0.0 {
            return Err(SafeTensorError::InvalidModelConfig(format!(
                "invalid rope_theta: {}",
                self.rope_theta
            )));
        }
        if !self.rms_eps.is_finite() || self.rms_eps <= 0.0 {
            return Err(SafeTensorError::InvalidModelConfig(format!(
                "invalid rms_eps: {}",
                self.rms_eps
            )));
        }
        Ok(())
    }

    /// Environment variable that opts into the legacy head-count guess for `.ahsq` archives
    /// that carry no embedded model config (set to `1`).
    pub const ALLOW_INFERRED_ENV: &'static str = "AHSARE_ALLOW_INFERRED_CONFIG";

    /// Builds the explicit [`AhsqModelConfig`] describing this configuration.
    pub fn to_ahsq_model_config(&self) -> AhsqModelConfig {
        AhsqModelConfig {
            config_version: AHSQ_MODEL_CONFIG_VERSION,
            num_heads: self.num_heads,
            num_kv_heads: self.num_kv_heads,
            head_dim: self.head_dim(),
            rope_theta: self.rope_theta,
            rms_eps: self.rms_eps,
            max_seq_len: self.max_seq_len,
        }
    }

    /// Returns the `ahsare.*` safetensors `__metadata__` entries that embed this config on quantization.
    pub fn safetensors_metadata(&self) -> std::collections::BTreeMap<String, String> {
        self.to_ahsq_model_config().to_metadata(self.dim)
    }

    /// Derives a [`TransformerConfig`] from an [`AhsqModel`].
    ///
    /// The head layout, RoPE theta, norm epsilon and sequence length come from the model's
    /// embedded config. Archives without one (legacy v1 files, or files quantized from
    /// safetensors lacking `ahsare.*` metadata) are **refused** unless the environment variable
    /// [`Self::ALLOW_INFERRED_ENV`] is `1`; use [`Self::infer_from_ahsq_with`] for an explicit
    /// opt-in from code.
    pub fn infer_from_ahsq(model: &AhsqModel) -> Result<Self, SafeTensorError> {
        let allow = std::env::var(Self::ALLOW_INFERRED_ENV)
            .map(|v| v == "1")
            .unwrap_or(false);
        Self::infer_from_ahsq_with(model, allow)
    }

    /// Like [`Self::infer_from_ahsq`] with an explicit `allow_inferred` opt-in. When the archive
    /// has no embedded config and `allow_inferred` is true, the head count is guessed from the
    /// hidden width and a warning is written to stderr.
    pub fn infer_from_ahsq_with(
        model: &AhsqModel,
        allow_inferred: bool,
    ) -> Result<Self, SafeTensorError> {
        let embedded = model.model_config();
        if embedded.is_none() && !allow_inferred {
            return Err(SafeTensorError::InvalidModelConfig(format!(
                "this .ahsq archive has no embedded model config (head count, rope theta, \
                 norm epsilon); re-quantize it with config metadata or set {}=1 to accept a \
                 guessed configuration",
                Self::ALLOW_INFERRED_ENV
            )));
        }
        let (vocab_size, dim) = ahsq_tensor_shape_2d(model, "model.embed_tokens.weight")?;
        let (gate_rows, hidden_dim) =
            ahsq_tensor_shape_2d(model, "model.layers.0.mlp.gate_proj.weight")?;
        if gate_rows != dim {
            return Err(SafeTensorError::InvalidModelConfig(format!(
                "gate_proj rows ({gate_rows}) does not match embed_tokens dim ({dim})"
            )));
        }

        let mut num_layers = 0usize;
        loop {
            let probe_name = format!("model.layers.{num_layers}.mlp.gate_proj.weight");
            if ahsq_has_tensor(model, &probe_name) {
                num_layers += 1;
            } else {
                break;
            }
        }
        if num_layers == 0 {
            return Err(SafeTensorError::InvalidModelConfig(
                "no transformer layers found in AHSQ model".into(),
            ));
        }

        let cfg = if let Some(mc) = embedded {
            if mc.num_heads.checked_mul(mc.head_dim) != Some(dim) {
                return Err(SafeTensorError::InvalidModelConfig(format!(
                    "embedded config num_heads ({}) * head_dim ({}) does not match hidden dim ({dim})",
                    mc.num_heads, mc.head_dim
                )));
            }
            Self {
                vocab_size,
                dim,
                hidden_dim,
                num_layers,
                num_heads: mc.num_heads,
                num_kv_heads: mc.num_kv_heads,
                max_seq_len: mc.max_seq_len,
                rope_theta: mc.rope_theta,
                rms_eps: mc.rms_eps,
            }
        } else {
            let num_heads = if dim % 16 == 0 && dim / 16 <= 8 {
                dim / 16
            } else if dim % 64 == 0 {
                dim / 64
            } else {
                1
            };
            // The key projection's width gives the key/value head count for that head size.
            let head_dim = dim / num_heads;
            let num_kv_heads =
                match ahsq_tensor_shape_2d(model, "model.layers.0.self_attn.k_proj.weight") {
                    Ok((_, kv_dim))
                        if kv_dim > 0
                            && kv_dim.is_multiple_of(head_dim)
                            && num_heads.is_multiple_of(kv_dim / head_dim) =>
                    {
                        kv_dim / head_dim
                    }
                    _ => num_heads,
                };
            eprintln!(
                "warning: .ahsq archive has no embedded model config; num_heads={num_heads} (num_kv_heads={num_kv_heads}) was GUESSED from hidden dim {dim} (rope_theta=10000, rms_eps=1e-5, max_seq_len=128 are defaults)"
            );
            Self {
                vocab_size,
                dim,
                hidden_dim,
                num_layers,
                num_heads,
                num_kv_heads,
                max_seq_len: 128,
                rope_theta: 10_000.0,
                rms_eps: 1e-5,
            }
        };
        cfg.validate()?;
        Ok(cfg)
    }
}

/// Storage precision of the attention Key/Value cache.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum KvPrecision {
    /// 4 bytes per element (exact).
    #[default]
    F32,
    /// 1 byte per element plus one `f32` scale per position and head (symmetric absmax
    /// quantization of each head's key/value vector): about 4x smaller than `F32` for
    /// realistic head sizes.
    Int8,
}

impl KvPrecision {
    /// Parses `f32` / `int8` (as accepted by `ahsare infer --kv`).
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "f32" | "fp32" => Some(Self::F32),
            "int8" | "i8" => Some(Self::Int8),
            _ => None,
        }
    }

    /// Short name (`f32` / `int8`).
    pub fn name(self) -> &'static str {
        match self {
            Self::F32 => "f32",
            Self::Int8 => "int8",
        }
    }
}

/// Grows `v` to `len` elements (filled with `fill`), reserving at most a quarter extra (and at
/// least `min_step` elements) so capacity stays close to what is used.
fn grow_to<T: Copy>(v: &mut Vec<T>, len: usize, min_step: usize, fill: T) {
    if v.len() >= len {
        return;
    }
    if v.capacity() < len {
        let target = len.max(v.len() + (v.len() / 4).max(min_step));
        v.reserve_exact(target - v.len());
    }
    v.resize(len, fill);
}

/// Keys or values of one layer, `positions * dim` elements.
#[derive(Debug, Clone)]
enum KvStore {
    F32(Vec<f32>),
    /// `q[pos * dim + h * head_dim + i]`, scale `scales[pos * num_heads + h]`.
    Int8 {
        q: Vec<i8>,
        scales: Vec<f32>,
    },
}

impl KvStore {
    fn new(precision: KvPrecision) -> Self {
        match precision {
            KvPrecision::F32 => Self::F32(Vec::new()),
            KvPrecision::Int8 => Self::Int8 {
                q: Vec::new(),
                scales: Vec::new(),
            },
        }
    }

    fn bytes(&self) -> usize {
        match self {
            Self::F32(v) => v.capacity() * 4,
            Self::Int8 { q, scales } => q.capacity() + scales.capacity() * 4,
        }
    }

    /// Writes `vals` (`dim` elements) at position `pos`, growing (zero-filled) as needed.
    fn put(&mut self, pos: usize, vals: &[f32], num_heads: usize, head_dim: usize) {
        let dim = vals.len();
        match self {
            Self::F32(v) => {
                grow_to(v, (pos + 1) * dim, 16 * dim, 0.0);
                v[pos * dim..(pos + 1) * dim].copy_from_slice(vals);
            }
            Self::Int8 { q, scales } => {
                grow_to(q, (pos + 1) * dim, 16 * dim, 0);
                grow_to(scales, (pos + 1) * num_heads, 16 * num_heads, 0.0);
                for h in 0..num_heads {
                    let src = &vals[h * head_dim..(h + 1) * head_dim];
                    let absmax = src.iter().fold(0.0_f32, |m, &x| m.max(x.abs()));
                    let scale = if absmax > 0.0 && absmax.is_finite() {
                        absmax / 127.0
                    } else {
                        0.0
                    };
                    let inv = if scale > 0.0 { 1.0 / scale } else { 0.0 };
                    let dst = &mut q[pos * dim + h * head_dim..pos * dim + (h + 1) * head_dim];
                    for (d, &x) in dst.iter_mut().zip(src) {
                        *d = (x * inv).round().clamp(-127.0, 127.0) as i8;
                    }
                    scales[pos * num_heads + h] = scale;
                }
            }
        }
    }

    /// `q_head · stored[t, head h]`.
    fn dot(&self, t: usize, h: usize, q_head: &[f32], dim: usize, num_heads: usize) -> f32 {
        let hd = q_head.len();
        let start = t * dim + h * hd;
        match self {
            Self::F32(v) => q_head
                .iter()
                .zip(&v[start..start + hd])
                .map(|(&a, &b)| a * b)
                .sum(),
            Self::Int8 { q, scales } => {
                let acc: f32 = q_head
                    .iter()
                    .zip(&q[start..start + hd])
                    .map(|(&a, &b)| a * f32::from(b))
                    .sum();
                acc * scales[t * num_heads + h]
            }
        }
    }

    /// `out += prob * stored[t, head h]`.
    fn axpy(&self, t: usize, h: usize, prob: f32, out: &mut [f32], dim: usize, num_heads: usize) {
        let hd = out.len();
        let start = t * dim + h * hd;
        match self {
            Self::F32(v) => {
                for (o, &x) in out.iter_mut().zip(&v[start..start + hd]) {
                    *o += prob * x;
                }
            }
            Self::Int8 { q, scales } => {
                let w = prob * scales[t * num_heads + h];
                for (o, &x) in out.iter_mut().zip(&q[start..start + hd]) {
                    *o += w * f32::from(x);
                }
            }
        }
    }
}

/// Per-layer Key/Value cache. Memory grows with the positions actually written (never
/// beyond `max_seq_len`), in the chosen [`KvPrecision`].
#[derive(Debug, Clone)]
pub struct KvCache {
    k: Vec<KvStore>,
    v: Vec<KvStore>,
    num_layers: usize,
    /// Key/value width per position (`num_kv_heads * head_dim`).
    kv_dim: usize,
    num_kv_heads: usize,
    max_seq_len: usize,
    seq_len: usize,
    precision: KvPrecision,
}

impl KvCache {
    /// Empty `F32` cache for `cfg` (allocates as positions are written).
    pub fn new(cfg: &TransformerConfig) -> Self {
        Self::with_precision(cfg, KvPrecision::F32)
    }

    /// Empty cache for `cfg` storing keys and values in `precision`.
    pub fn with_precision(cfg: &TransformerConfig, precision: KvPrecision) -> Self {
        Self {
            k: (0..cfg.num_layers)
                .map(|_| KvStore::new(precision))
                .collect(),
            v: (0..cfg.num_layers)
                .map(|_| KvStore::new(precision))
                .collect(),
            num_layers: cfg.num_layers,
            kv_dim: cfg.kv_dim(),
            num_kv_heads: cfg.num_kv_heads,
            max_seq_len: cfg.max_seq_len,
            seq_len: 0,
            precision,
        }
    }

    /// Bytes one cached position takes across all layers (keys and values). Only the
    /// key/value heads are cached, so grouped-query attention divides this by
    /// `num_heads / num_kv_heads`.
    pub fn bytes_per_position(cfg: &TransformerConfig, precision: KvPrecision) -> usize {
        let per_layer = match precision {
            KvPrecision::F32 => cfg.kv_dim() * 4,
            KvPrecision::Int8 => cfg.kv_dim() + cfg.num_kv_heads * 4,
        };
        2 * cfg.num_layers * per_layer
    }

    /// Bytes currently allocated for keys and values.
    pub fn allocated_bytes(&self) -> usize {
        self.k.iter().chain(&self.v).map(KvStore::bytes).sum()
    }

    /// Storage precision of this cache.
    pub fn precision(&self) -> KvPrecision {
        self.precision
    }

    /// Resets the logical sequence length to `0` (allocated memory is kept for reuse).
    pub fn reset(&mut self) {
        self.seq_len = 0;
    }

    /// Returns the number of cached token positions currently populated.
    pub fn seq_len(&self) -> usize {
        self.seq_len
    }
}

/// Output and latency metrics returned by [`TransformerRunner::generate_greedy`].
#[derive(Debug, Clone, PartialEq)]
pub struct GenerationResult {
    /// Number of input prompt tokens processed during prefill.
    pub prompt_len: usize,
    /// Autoregressively generated token IDs.
    pub generated_tokens: Vec<usize>,
    /// Time-to-first-token (prefill latency up to the first generated token) in microseconds.
    pub ttft_us: u64,
    /// Elapsed decode wall-clock time across generated tokens in microseconds.
    pub decode_elapsed_us: u64,
    /// Decode throughput in tokens per second.
    pub tokens_per_sec: f64,
    /// Precision of the Key/Value cache used.
    pub kv_precision: KvPrecision,
    /// Bytes the Key/Value cache held at the end of generation.
    pub kv_cache_bytes: usize,
}

/// `true` for the float types kept undecoded in memory (`F32`, `F16`, `BF16`).
fn is_raw_float(dtype: TensorDType) -> bool {
    matches!(
        dtype,
        TensorDType::F32 | TensorDType::F16 | TensorDType::BF16
    )
}

/// Decodes little-endian `F32`/`F16`/`BF16` elements of `raw` into `out` (same count).
fn decode_raw_into(dtype: TensorDType, raw: &[u8], out: &mut [f32]) {
    match dtype {
        TensorDType::F32 => {
            let (chunks, _) = raw.as_chunks::<4>();
            for (o, c) in out.iter_mut().zip(chunks) {
                *o = f32::from_le_bytes(*c);
            }
        }
        _ => {
            let bf16 = dtype == TensorDType::BF16;
            let (chunks, _) = raw.as_chunks::<2>();
            for (o, c) in out.iter_mut().zip(chunks) {
                let bits = u16::from_le_bytes(*c);
                *o = if bf16 {
                    crate::bf16_bits_to_f32(bits)
                } else {
                    crate::f16_bits_to_f32(bits)
                };
            }
        }
    }
}

/// `out += a * raw` for little-endian `F32`/`F16`/`BF16` elements.
fn axpy_raw(dtype: TensorDType, a: f32, raw: &[u8], out: &mut [f32]) {
    match dtype {
        TensorDType::F32 => {
            let (chunks, _) = raw.as_chunks::<4>();
            for (o, c) in out.iter_mut().zip(chunks) {
                *o += a * f32::from_le_bytes(*c);
            }
        }
        _ => {
            let bf16 = dtype == TensorDType::BF16;
            let (chunks, _) = raw.as_chunks::<2>();
            for (o, c) in out.iter_mut().zip(chunks) {
                let bits = u16::from_le_bytes(*c);
                let w = if bf16 {
                    crate::bf16_bits_to_f32(bits)
                } else {
                    crate::f16_bits_to_f32(bits)
                };
                *o += a * w;
            }
        }
    }
}

/// Row-major `[rows, cols]` int8 matrix (usually a view into the model file) with one `f32`
/// scale per row or per column: `w[r][c] = q[r][c] * scale`.
#[derive(Debug, Clone)]
pub struct Int8Mat {
    rows: usize,
    cols: usize,
    q: SharedBytes,
    per_row: bool,
    scales: Vec<f32>,
}

impl Int8Mat {
    /// Builds the matrix from its int8 bytes and its scale tensor of shape `[rows, 1]` or
    /// `[1, cols]` (as written by `QuantizeOptions::with_int8_embeddings`).
    fn new(
        name: &str,
        rows: usize,
        cols: usize,
        q: SharedBytes,
        scale_shape: &[usize],
        scales: Vec<f32>,
    ) -> Result<Self, SafeTensorError> {
        let bad = |msg: String| {
            Err(SafeTensorError::InvalidModelConfig(format!(
                "'{name}': {msg}"
            )))
        };
        if rows.checked_mul(cols) != Some(q.len()) {
            return bad(format!(
                "int8 data has {} bytes for [{rows}, {cols}]",
                q.len()
            ));
        }
        let per_row = match scale_shape {
            [r, 1] if *r == rows && scales.len() == rows => true,
            [1, c] if *c == cols && scales.len() == cols => false,
            other => {
                return bad(format!(
                    "int8 scale shape {other:?} fits neither [{rows}, 1] nor [1, {cols}]"
                ))
            }
        };
        if let Some(s) = scales.iter().find(|s| !s.is_finite() || **s < 0.0) {
            return bad(format!("invalid int8 scale {s}"));
        }
        Ok(Self {
            rows,
            cols,
            q,
            per_row,
            scales,
        })
    }

    fn row_into(&self, r: usize, out: &mut [f32]) {
        let row = &self.q[r * self.cols..(r + 1) * self.cols];
        if self.per_row {
            let s = self.scales[r];
            for (o, &b) in out.iter_mut().zip(row) {
                *o = f32::from(b as i8) * s;
            }
        } else {
            for ((o, &b), &s) in out.iter_mut().zip(row).zip(&self.scales) {
                *o = f32::from(b as i8) * s;
            }
        }
    }

    /// `out[cols] = x[rows] * W`.
    fn matvec(&self, x: &[f32], out: &mut [f32]) {
        out.fill(0.0);
        for (r, &xr) in x.iter().enumerate() {
            if xr == 0.0 {
                continue;
            }
            let a = if self.per_row {
                xr * self.scales[r]
            } else {
                xr
            };
            let row = &self.q[r * self.cols..(r + 1) * self.cols];
            for (o, &b) in out.iter_mut().zip(row) {
                *o += a * f32::from(b as i8);
            }
        }
        if !self.per_row {
            for (o, &s) in out.iter_mut().zip(&self.scales) {
                *o *= s;
            }
        }
    }

    fn bytes(&self) -> usize {
        self.q.len() + self.scales.len() * 4
    }
}

/// Token embedding table. Tables loaded from `.ahsq` stay in their stored bytes (`F32`,
/// `F16`, `BF16` or int8, usually a view into the model file) and are decoded one row per token.
#[derive(Debug, Clone)]
enum Embedding {
    F32(Vec<f32>),
    Raw {
        dtype: TensorDType,
        raw: SharedBytes,
    },
    Int8(Int8Mat),
}

impl Embedding {
    fn row_into(&self, token: usize, dim: usize, out: &mut [f32]) {
        match self {
            Self::F32(v) => out.copy_from_slice(&v[token * dim..(token + 1) * dim]),
            Self::Raw { dtype, raw } => {
                let w = dtype.byte_size();
                decode_raw_into(*dtype, &raw[token * dim * w..(token + 1) * dim * w], out);
            }
            Self::Int8(m) => m.row_into(token, out),
        }
    }

    fn bytes(&self) -> usize {
        match self {
            Self::F32(v) => v.len() * 4,
            Self::Raw { raw, .. } => raw.len(),
            Self::Int8(m) => m.bytes(),
        }
    }
}

/// Linear projection weight backed by FP32 dense, per-tensor 1.58-bit, or group-scaled 1.58-bit weights.
#[derive(Debug, Clone)]
pub enum LinearWeight {
    /// Full-precision row-major `f32` matrix.
    Dense(DenseMatF32),
    /// Per-tensor 1.58-bit ternary `BitMat158` executed via `matmul_tmac_simd` (its packed
    /// bytes usually a view into the model file).
    T158(BitMat158<SharedBytes>),
    /// Group-wise 1.58-bit ternary weights executed via `group_scaled_matmul`.
    T158Group {
        /// Matrix rows (`in_dim`).
        rows: usize,
        /// Matrix columns (`out_dim`).
        cols: usize,
        /// Quantization group size.
        group_size: usize,
        /// Per-group absmean scales.
        scales: Vec<f32>,
        /// Packed 2-bit ternary weights.
        packed: SharedBytes,
    },
    /// Preserved `F32`/`F16`/`BF16` row-major `[rows, cols]` matrix kept in its stored bytes
    /// (usually a view into the model file) and decoded while multiplying.
    Raw {
        /// Matrix rows (`in_dim`).
        rows: usize,
        /// Matrix columns (`out_dim`).
        cols: usize,
        /// `F32`, `F16` or `BF16`.
        dtype: TensorDType,
        /// Little-endian elements.
        raw: SharedBytes,
    },
    /// Int8 matrix with one scale per row or column (e.g. an LM head stored with
    /// `QuantizeOptions::with_int8_embeddings`), decoded while multiplying.
    Int8(Int8Mat),
    /// 4/8-bit integers with one scale per group of columns (see [`crate::intq`]).
    GroupInt(crate::intq::GroupIntMat),
}

impl LinearWeight {
    /// Computes single-vector `x[rows] * W[rows, cols] -> out[cols]` without cloning weights.
    pub fn linear_forward(&self, x: &[f32], out: &mut [f32]) -> Result<(), SafeTensorError> {
        match self {
            Self::Dense(mat) => Ok(mat.matmul(x, 1, out)?),
            Self::T158(bitmat) => Ok(bitmat.matmul_tmac_simd(x, 1, out)?),
            Self::T158Group {
                rows,
                cols,
                group_size,
                scales,
                packed,
            } => group_scaled_matmul(packed, *rows, *cols, scales, *group_size, x, 1, out),
            Self::Raw {
                rows,
                cols,
                dtype,
                raw,
            } => {
                if x.len() != *rows || out.len() != *cols {
                    return Err(SafeTensorError::InvalidModelConfig(format!(
                        "linear [{rows}, {cols}] got input {} and output {}",
                        x.len(),
                        out.len()
                    )));
                }
                let w = dtype.byte_size();
                out.fill(0.0);
                for (r, &xr) in x.iter().enumerate() {
                    if xr == 0.0 {
                        continue;
                    }
                    axpy_raw(*dtype, xr, &raw[r * cols * w..(r + 1) * cols * w], out);
                }
                Ok(())
            }
            Self::Int8(m) => {
                if x.len() != m.rows || out.len() != m.cols {
                    return Err(SafeTensorError::InvalidModelConfig(format!(
                        "linear [{}, {}] got input {} and output {}",
                        m.rows,
                        m.cols,
                        x.len(),
                        out.len()
                    )));
                }
                m.matvec(x, out);
                Ok(())
            }
            Self::GroupInt(m) => m.matvec(x, out),
        }
    }

    /// Bytes this weight occupies.
    pub fn bytes(&self) -> usize {
        match self {
            Self::Dense(m) => m.data.len() * 4,
            Self::T158(b) => b.packed.len() + 4,
            Self::T158Group { scales, packed, .. } => packed.len() + scales.len() * 4,
            Self::Raw { raw, .. } => raw.len(),
            Self::Int8(m) => m.bytes(),
            Self::GroupInt(m) => m.bytes(),
        }
    }

    /// Takes ownership of the layer's packed weights (no copy).
    fn from_ahsq_layer(layer: AhsqQuantizedLayer) -> Self {
        match layer.group_size {
            None => Self::T158(BitMat158 {
                rows: layer.rows,
                cols: layer.cols,
                scale: layer.scales.first().copied().unwrap_or(0.0),
                packed: layer.packed,
            }),
            Some(group_size) => Self::T158Group {
                rows: layer.rows,
                cols: layer.cols,
                group_size,
                scales: layer.scales,
                packed: layer.packed,
            },
        }
    }
}

#[derive(Debug, Clone)]
struct TransformerLayerWeights {
    input_layernorm: Vec<f32>,
    q_proj: LinearWeight,
    k_proj: LinearWeight,
    v_proj: LinearWeight,
    o_proj: LinearWeight,
    post_attention_layernorm: Vec<f32>,
    gate_proj: LinearWeight,
    up_proj: LinearWeight,
    down_proj: LinearWeight,
}

/// Multi-layer Llama-architecture Transformer inference runner.
#[derive(Debug, Clone)]
pub struct TransformerRunner {
    config: TransformerConfig,
    embed_tokens: Embedding,
    layers: Vec<TransformerLayerWeights>,
    final_norm: Vec<f32>,
    lm_head: LinearWeight,
}

impl TransformerRunner {
    /// Loads all weights from a parsed FP32/F16/BF16 [`SafeTensorFile`].
    pub fn from_safetensors(
        file: &SafeTensorFile<'_>,
        cfg: TransformerConfig,
    ) -> Result<Self, SafeTensorError> {
        cfg.validate()?;

        let embed_tokens = Embedding::F32(load_st_1d_or_2d(
            file,
            "model.embed_tokens.weight",
            &[cfg.vocab_size, cfg.dim],
        )?);
        let final_norm = load_st_1d_or_2d(file, "model.norm.weight", &[cfg.dim])?;
        let lm_head = load_st_linear(file, "lm_head.weight", cfg.dim, cfg.vocab_size)?;

        let mut layers = Vec::with_capacity(cfg.num_layers);
        for l in 0..cfg.num_layers {
            layers.push(TransformerLayerWeights {
                input_layernorm: load_st_1d_or_2d(
                    file,
                    &format!("model.layers.{l}.input_layernorm.weight"),
                    &[cfg.dim],
                )?,
                q_proj: load_st_linear(
                    file,
                    &format!("model.layers.{l}.self_attn.q_proj.weight"),
                    cfg.dim,
                    cfg.dim,
                )?,
                k_proj: load_st_linear(
                    file,
                    &format!("model.layers.{l}.self_attn.k_proj.weight"),
                    cfg.dim,
                    cfg.kv_dim(),
                )?,
                v_proj: load_st_linear(
                    file,
                    &format!("model.layers.{l}.self_attn.v_proj.weight"),
                    cfg.dim,
                    cfg.kv_dim(),
                )?,
                o_proj: load_st_linear(
                    file,
                    &format!("model.layers.{l}.self_attn.o_proj.weight"),
                    cfg.dim,
                    cfg.dim,
                )?,
                post_attention_layernorm: load_st_1d_or_2d(
                    file,
                    &format!("model.layers.{l}.post_attention_layernorm.weight"),
                    &[cfg.dim],
                )?,
                gate_proj: load_st_linear(
                    file,
                    &format!("model.layers.{l}.mlp.gate_proj.weight"),
                    cfg.dim,
                    cfg.hidden_dim,
                )?,
                up_proj: load_st_linear(
                    file,
                    &format!("model.layers.{l}.mlp.up_proj.weight"),
                    cfg.dim,
                    cfg.hidden_dim,
                )?,
                down_proj: load_st_linear(
                    file,
                    &format!("model.layers.{l}.mlp.down_proj.weight"),
                    cfg.hidden_dim,
                    cfg.dim,
                )?,
            });
        }

        Ok(Self {
            config: cfg,
            embed_tokens,
            layers,
            final_norm,
            lm_head,
        })
    }

    /// Loads weights from a quantized [`AhsqModel`], checking both quantized layers and preserved tensors.
    /// The model is copied once; use [`from_ahsq_owned`](Self::from_ahsq_owned) to move it.
    pub fn from_ahsq(model: &AhsqModel, cfg: TransformerConfig) -> Result<Self, SafeTensorError> {
        Self::from_ahsq_owned(model.clone(), cfg)
    }

    /// Like [`from_ahsq`](Self::from_ahsq), taking the model by value: packed ternary weights
    /// and half-precision tensors move into the runner without being copied or widened.
    pub fn from_ahsq_owned(
        model: AhsqModel,
        cfg: TransformerConfig,
    ) -> Result<Self, SafeTensorError> {
        cfg.validate()?;
        let model = &mut AhsqTensors::new(model);
        let embed_tokens =
            load_ahsq_embed(model, "model.embed_tokens.weight", cfg.vocab_size, cfg.dim)?;
        let final_norm = load_ahsq_norm(model, "model.norm.weight", cfg.dim)?;
        let lm_head = load_ahsq_linear(model, "lm_head.weight", cfg.dim, cfg.vocab_size)?;

        let mut layers = Vec::with_capacity(cfg.num_layers);
        for l in 0..cfg.num_layers {
            layers.push(TransformerLayerWeights {
                input_layernorm: load_ahsq_norm(
                    model,
                    &format!("model.layers.{l}.input_layernorm.weight"),
                    cfg.dim,
                )?,
                q_proj: load_ahsq_linear(
                    model,
                    &format!("model.layers.{l}.self_attn.q_proj.weight"),
                    cfg.dim,
                    cfg.dim,
                )?,
                k_proj: load_ahsq_linear(
                    model,
                    &format!("model.layers.{l}.self_attn.k_proj.weight"),
                    cfg.dim,
                    cfg.kv_dim(),
                )?,
                v_proj: load_ahsq_linear(
                    model,
                    &format!("model.layers.{l}.self_attn.v_proj.weight"),
                    cfg.dim,
                    cfg.kv_dim(),
                )?,
                o_proj: load_ahsq_linear(
                    model,
                    &format!("model.layers.{l}.self_attn.o_proj.weight"),
                    cfg.dim,
                    cfg.dim,
                )?,
                post_attention_layernorm: load_ahsq_norm(
                    model,
                    &format!("model.layers.{l}.post_attention_layernorm.weight"),
                    cfg.dim,
                )?,
                gate_proj: load_ahsq_linear(
                    model,
                    &format!("model.layers.{l}.mlp.gate_proj.weight"),
                    cfg.dim,
                    cfg.hidden_dim,
                )?,
                up_proj: load_ahsq_linear(
                    model,
                    &format!("model.layers.{l}.mlp.up_proj.weight"),
                    cfg.dim,
                    cfg.hidden_dim,
                )?,
                down_proj: load_ahsq_linear(
                    model,
                    &format!("model.layers.{l}.mlp.down_proj.weight"),
                    cfg.hidden_dim,
                    cfg.dim,
                )?,
            });
        }

        Ok(Self {
            config: cfg,
            embed_tokens,
            layers,
            final_norm,
            lm_head,
        })
    }

    /// Returns the active [`TransformerConfig`].
    pub fn config(&self) -> &TransformerConfig {
        &self.config
    }

    /// Bytes held by the runner's weights (embeddings, norms, projections, LM head).
    pub fn weight_bytes(&self) -> usize {
        let layers: usize = self
            .layers
            .iter()
            .map(|l| {
                (l.input_layernorm.len() + l.post_attention_layernorm.len()) * 4
                    + [
                        &l.q_proj,
                        &l.k_proj,
                        &l.v_proj,
                        &l.o_proj,
                        &l.gate_proj,
                        &l.up_proj,
                        &l.down_proj,
                    ]
                    .iter()
                    .map(|w| w.bytes())
                    .sum::<usize>()
            })
            .sum();
        self.embed_tokens.bytes() + layers + self.final_norm.len() * 4 + self.lm_head.bytes()
    }

    /// Embedding row of `token` as `f32` (decoded from the stored precision).
    pub fn embedding_row(&self, token: usize) -> Vec<f32> {
        let mut out = vec![0.0; self.config.dim];
        self.embed_tokens.row_into(token, self.config.dim, &mut out);
        out
    }

    /// Executes a single Llama Transformer forward step for `token_id` at sequence position `pos`,
    /// updating `cache` in-place and returning output vocabulary logits `[vocab_size]`.
    pub fn forward_token(
        &self,
        token_id: usize,
        pos: usize,
        cache: &mut KvCache,
    ) -> Result<Vec<f32>, SafeTensorError> {
        let dim = self.config.dim;
        let hidden_dim = self.config.hidden_dim;
        let num_heads = self.config.num_heads;
        let num_kv_heads = self.config.num_kv_heads;
        let head_dim = self.config.head_dim();
        let kv_dim = self.config.kv_dim();
        // Query heads per key/value head.
        let group = num_heads / num_kv_heads;

        if token_id >= self.config.vocab_size {
            return Err(SafeTensorError::InvalidModelConfig(format!(
                "token_id {token_id} out of bounds for vocab_size {}",
                self.config.vocab_size
            )));
        }
        if pos >= self.config.max_seq_len {
            return Err(SafeTensorError::InvalidModelConfig(format!(
                "position {pos} out of bounds for max_seq_len {}",
                self.config.max_seq_len
            )));
        }
        if cache.num_layers != self.config.num_layers
            || cache.kv_dim != kv_dim
            || cache.num_kv_heads != num_kv_heads
            || cache.max_seq_len != self.config.max_seq_len
        {
            return Err(SafeTensorError::InvalidModelConfig(
                "KvCache dimensions do not match TransformerRunner config".into(),
            ));
        }

        let mut x = vec![0.0_f32; dim];
        self.embed_tokens.row_into(token_id, dim, &mut x);

        let mut x_norm = vec![0.0_f32; dim];
        let mut q = vec![0.0_f32; dim];
        let mut k = vec![0.0_f32; kv_dim];
        let mut v = vec![0.0_f32; kv_dim];
        let mut attn_heads = vec![0.0_f32; dim];
        let mut attn_proj = vec![0.0_f32; dim];
        let mut gate = vec![0.0_f32; hidden_dim];
        let mut up = vec![0.0_f32; hidden_dim];
        let mut act = vec![0.0_f32; hidden_dim];
        let mut down = vec![0.0_f32; dim];
        let mut scores = vec![0.0_f32; pos + 1];

        let inv_sqrt_head_dim = 1.0_f32 / (head_dim as f32).sqrt();

        for (layer_idx, layer) in self.layers.iter().enumerate() {
            rms_norm_with_weight(&x, &layer.input_layernorm, self.config.rms_eps, &mut x_norm);

            layer.q_proj.linear_forward(&x_norm, &mut q)?;
            layer.k_proj.linear_forward(&x_norm, &mut k)?;
            layer.v_proj.linear_forward(&x_norm, &mut v)?;

            apply_rope(&mut q, num_heads, head_dim, pos, self.config.rope_theta);
            apply_rope(&mut k, num_kv_heads, head_dim, pos, self.config.rope_theta);

            cache.k[layer_idx].put(pos, &k, num_kv_heads, head_dim);
            cache.v[layer_idx].put(pos, &v, num_kv_heads, head_dim);
            let (k_store, v_store) = (&cache.k[layer_idx], &cache.v[layer_idx]);

            attn_heads.fill(0.0);
            for h in 0..num_heads {
                let h_off = h * head_dim;
                let q_head = &q[h_off..h_off + head_dim];
                let kvh = h / group;

                for (t, score) in scores.iter_mut().enumerate() {
                    *score = k_store.dot(t, kvh, q_head, kv_dim, num_kv_heads) * inv_sqrt_head_dim;
                }

                softmax_in_place(&mut scores);

                let out_head = &mut attn_heads[h_off..h_off + head_dim];
                for (t, &prob) in scores.iter().enumerate() {
                    v_store.axpy(t, kvh, prob, out_head, kv_dim, num_kv_heads);
                }
            }

            layer.o_proj.linear_forward(&attn_heads, &mut attn_proj)?;
            for (xi, &ao) in x.iter_mut().zip(attn_proj.iter()) {
                *xi += ao;
            }

            rms_norm_with_weight(
                &x,
                &layer.post_attention_layernorm,
                self.config.rms_eps,
                &mut x_norm,
            );
            layer.gate_proj.linear_forward(&x_norm, &mut gate)?;
            layer.up_proj.linear_forward(&x_norm, &mut up)?;
            for i in 0..hidden_dim {
                act[i] = silu(gate[i]) * up[i];
            }
            layer.down_proj.linear_forward(&act, &mut down)?;
            for (xi, &dv) in x.iter_mut().zip(down.iter()) {
                *xi += dv;
            }
        }

        cache.seq_len = cache.seq_len.max(pos + 1);

        rms_norm_with_weight(&x, &self.final_norm, self.config.rms_eps, &mut x_norm);
        let mut logits = vec![0.0_f32; self.config.vocab_size];
        self.lm_head.linear_forward(&x_norm, &mut logits)?;
        Ok(logits)
    }

    /// Prefills `prompt` and autoregressively generates `max_new_tokens` tokens using greedy argmax.
    pub fn generate_greedy(
        &self,
        prompt: &[usize],
        max_new_tokens: usize,
    ) -> Result<GenerationResult, SafeTensorError> {
        self.generate_greedy_with(prompt, max_new_tokens, KvPrecision::F32)
    }

    /// [`generate_greedy`](Self::generate_greedy) with the Key/Value cache in `kv_precision`.
    pub fn generate_greedy_with(
        &self,
        prompt: &[usize],
        max_new_tokens: usize,
        kv_precision: KvPrecision,
    ) -> Result<GenerationResult, SafeTensorError> {
        if prompt.is_empty() {
            return Err(SafeTensorError::InvalidModelConfig(
                "prompt must contain at least 1 token".into(),
            ));
        }
        let total_len = prompt.len().saturating_add(max_new_tokens);
        if total_len > self.config.max_seq_len {
            return Err(SafeTensorError::InvalidModelConfig(format!(
                "prompt_len + max_new_tokens ({total_len}) exceeds max_seq_len ({})",
                self.config.max_seq_len
            )));
        }

        let mut cache = KvCache::with_precision(&self.config, kv_precision);
        let prefill_start = Instant::now();
        let mut last_logits = Vec::new();
        for (pos, &tok) in prompt.iter().enumerate() {
            last_logits = self.forward_token(tok, pos, &mut cache)?;
        }
        let ttft_us = prefill_start.elapsed().as_micros() as u64;

        let mut generated_tokens = Vec::with_capacity(max_new_tokens);
        if max_new_tokens == 0 {
            return Ok(GenerationResult {
                prompt_len: prompt.len(),
                generated_tokens,
                ttft_us,
                decode_elapsed_us: 0,
                tokens_per_sec: 0.0,
                kv_precision,
                kv_cache_bytes: cache.allocated_bytes(),
            });
        }

        let decode_start = Instant::now();
        let mut next_tok = argmax_f32(&last_logits);
        generated_tokens.push(next_tok);

        for step in 1..max_new_tokens {
            let pos = prompt.len() + step - 1;
            let logits = self.forward_token(next_tok, pos, &mut cache)?;
            next_tok = argmax_f32(&logits);
            generated_tokens.push(next_tok);
        }

        let decode_elapsed_us = decode_start.elapsed().as_micros() as u64;
        let tokens_per_sec = if decode_elapsed_us == 0 {
            generated_tokens.len() as f64 * 1_000_000.0
        } else {
            generated_tokens.len() as f64 / (decode_elapsed_us as f64 / 1_000_000.0)
        };

        Ok(GenerationResult {
            prompt_len: prompt.len(),
            generated_tokens,
            ttft_us,
            decode_elapsed_us,
            tokens_per_sec,
            kv_precision,
            kv_cache_bytes: cache.allocated_bytes(),
        })
    }
}

/// Generates a deterministic multi-layer Llama-architecture `.safetensors` archive whose
/// attention and MLP projections use BitNet-style ternary-clustered weights (`{-scale, 0, +scale}`
/// plus small ~8% jitter) and whose embeddings, norms, and LM head are stored cleanly in F32.
pub fn write_demo_transformer_safetensors(cfg: &TransformerConfig) -> Vec<u8> {
    let mut seed = 0xA45A_3E00_1234_5678u64;

    let embed_data = gen_dense_f32(cfg.vocab_size * cfg.dim, 0.5, &mut seed);
    let final_norm_data = gen_norm_f32(cfg.dim, &mut seed);
    let lm_head_scale = 0.5 / (cfg.dim as f32).sqrt();
    let lm_head_data = gen_dense_f32(cfg.dim * cfg.vocab_size, lm_head_scale, &mut seed);

    struct OwnedTensor {
        name: String,
        shape: Vec<usize>,
        raw: Vec<u8>,
    }

    let mut owned = Vec::with_capacity(3 + cfg.num_layers * 9);
    owned.push(OwnedTensor {
        name: "model.embed_tokens.weight".into(),
        shape: vec![cfg.vocab_size, cfg.dim],
        raw: encode_f32_le(&embed_data),
    });

    let attn_scale = 1.0 / (cfg.dim as f32).sqrt();
    let mlp_up_scale = 1.0 / (cfg.dim as f32).sqrt();
    let mlp_down_scale = 1.0 / (cfg.hidden_dim as f32).sqrt();

    for l in 0..cfg.num_layers {
        let in_norm = gen_norm_f32(cfg.dim, &mut seed);
        let q = gen_ternary_clustered_f32(cfg.dim * cfg.dim, attn_scale, &mut seed);
        let k = gen_ternary_clustered_f32(cfg.dim * cfg.kv_dim(), attn_scale, &mut seed);
        let v = gen_ternary_clustered_f32(cfg.dim * cfg.kv_dim(), attn_scale, &mut seed);
        let o = gen_ternary_clustered_f32(cfg.dim * cfg.dim, attn_scale, &mut seed);
        let post_norm = gen_norm_f32(cfg.dim, &mut seed);
        let gate = gen_ternary_clustered_f32(cfg.dim * cfg.hidden_dim, mlp_up_scale, &mut seed);
        let up = gen_ternary_clustered_f32(cfg.dim * cfg.hidden_dim, mlp_up_scale, &mut seed);
        let down = gen_ternary_clustered_f32(cfg.hidden_dim * cfg.dim, mlp_down_scale, &mut seed);

        owned.push(OwnedTensor {
            name: format!("model.layers.{l}.input_layernorm.weight"),
            shape: vec![cfg.dim],
            raw: encode_f32_le(&in_norm),
        });
        owned.push(OwnedTensor {
            name: format!("model.layers.{l}.self_attn.q_proj.weight"),
            shape: vec![cfg.dim, cfg.dim],
            raw: encode_f32_le(&q),
        });
        owned.push(OwnedTensor {
            name: format!("model.layers.{l}.self_attn.k_proj.weight"),
            shape: vec![cfg.dim, cfg.kv_dim()],
            raw: encode_f32_le(&k),
        });
        owned.push(OwnedTensor {
            name: format!("model.layers.{l}.self_attn.v_proj.weight"),
            shape: vec![cfg.dim, cfg.kv_dim()],
            raw: encode_f32_le(&v),
        });
        owned.push(OwnedTensor {
            name: format!("model.layers.{l}.self_attn.o_proj.weight"),
            shape: vec![cfg.dim, cfg.dim],
            raw: encode_f32_le(&o),
        });
        owned.push(OwnedTensor {
            name: format!("model.layers.{l}.post_attention_layernorm.weight"),
            shape: vec![cfg.dim],
            raw: encode_f32_le(&post_norm),
        });
        owned.push(OwnedTensor {
            name: format!("model.layers.{l}.mlp.gate_proj.weight"),
            shape: vec![cfg.dim, cfg.hidden_dim],
            raw: encode_f32_le(&gate),
        });
        owned.push(OwnedTensor {
            name: format!("model.layers.{l}.mlp.up_proj.weight"),
            shape: vec![cfg.dim, cfg.hidden_dim],
            raw: encode_f32_le(&up),
        });
        owned.push(OwnedTensor {
            name: format!("model.layers.{l}.mlp.down_proj.weight"),
            shape: vec![cfg.hidden_dim, cfg.dim],
            raw: encode_f32_le(&down),
        });
    }

    owned.push(OwnedTensor {
        name: "model.norm.weight".into(),
        shape: vec![cfg.dim],
        raw: encode_f32_le(&final_norm_data),
    });
    owned.push(OwnedTensor {
        name: "lm_head.weight".into(),
        shape: vec![cfg.dim, cfg.vocab_size],
        raw: encode_f32_le(&lm_head_data),
    });

    let refs: Vec<(&str, TensorDType, &[usize], &[u8])> = owned
        .iter()
        .map(|t| {
            (
                t.name.as_str(),
                TensorDType::F32,
                t.shape.as_slice(),
                t.raw.as_slice(),
            )
        })
        .collect();
    encode_safetensors_with_metadata(&refs, &cfg.safetensors_metadata())
}

/// Comprehensive FP32 vs `.ahsq` quantized inference quality, throughput, and size report.
#[derive(Debug, Clone, PartialEq)]
pub struct InferenceEvalReport {
    /// Next-token perplexity of the FP32 reference runner on `eval_tokens`.
    pub fp32_perplexity: f64,
    /// Next-token perplexity of the `.ahsq` quantized runner on `eval_tokens`.
    pub ahsq_perplexity: f64,
    /// Mean KL-divergence `KL(P_fp32 || P_ahsq)` across evaluation steps.
    pub kl_divergence: f64,
    /// Percentage of evaluation steps where `argmax(fp32) == argmax(ahsq)`.
    pub top1_agreement_pct: f64,
    /// Percentage of evaluation steps where `argmax(fp32)` appears in the `.ahsq` top-5 logits.
    pub top5_agreement_pct: f64,
    /// Mean absolute error across all evaluated logit vectors.
    pub logit_mae: f64,
    /// Root mean squared error across all evaluated logit vectors.
    pub logit_rmse: f64,
    /// Cosine similarity across all evaluated logit vectors.
    pub logit_cosine_sim: f64,
    /// FP32 greedy generation time-to-first-token (microseconds).
    pub fp32_ttft_us: u64,
    /// `.ahsq` greedy generation time-to-first-token (microseconds).
    pub ahsq_ttft_us: u64,
    /// FP32 decode throughput (tokens/sec).
    pub fp32_tokens_per_sec: f64,
    /// `.ahsq` decode throughput (tokens/sec).
    pub ahsq_tokens_per_sec: f64,
    /// Tokens generated greedily by the FP32 runner.
    pub fp32_generated: Vec<usize>,
    /// Tokens generated greedily by the `.ahsq` runner.
    pub ahsq_generated: Vec<usize>,
    /// Input `.safetensors` model byte size.
    pub fp32_model_bytes: usize,
    /// Encoded `.ahsq` archive byte size.
    pub ahsq_model_bytes: usize,
    /// Overall model size compression ratio (`fp32_model_bytes / ahsq_model_bytes`).
    pub compression_ratio: f64,
    /// Number of quantized 2D layers in the `.ahsq` model.
    pub quantized_layers: usize,
    /// Number of verbatim preserved tensors in the `.ahsq` model.
    pub preserved_tensors: usize,
}

/// Quantizes `safetensors_bytes` to `.ahsq` with `opts`, runs next-token evaluation on
/// `eval_tokens` and greedy generation on `prompt`, and compares FP32 vs `.ahsq` parity.
pub fn evaluate_fp32_vs_ahsq(
    safetensors_bytes: &[u8],
    cfg: &TransformerConfig,
    prompt: &[usize],
    eval_tokens: &[usize],
    gen_tokens: usize,
    opts: QuantizeOptions,
) -> Result<InferenceEvalReport, SafeTensorError> {
    cfg.validate()?;
    if eval_tokens.len() < 2 {
        return Err(SafeTensorError::InvalidModelConfig(
            "eval_tokens must contain at least 2 tokens".into(),
        ));
    }
    if eval_tokens.len() - 1 > cfg.max_seq_len {
        return Err(SafeTensorError::InvalidModelConfig(format!(
            "eval_tokens len - 1 ({}) exceeds max_seq_len ({})",
            eval_tokens.len() - 1,
            cfg.max_seq_len
        )));
    }

    let st_file = SafeTensorFile::parse(safetensors_bytes)?;
    let (ahsq_bytes, _q_report) = quantize_safetensors_to_ahsq(safetensors_bytes, opts)?;
    let ahsq_model = AhsqModel::load(&ahsq_bytes)?;

    let fp32_runner = TransformerRunner::from_safetensors(&st_file, cfg.clone())?;
    let ahsq_runner = TransformerRunner::from_ahsq(&ahsq_model, cfg.clone())?;

    let mut fp32_cache = KvCache::new(cfg);
    let mut ahsq_cache = KvCache::new(cfg);

    let steps = eval_tokens.len() - 1;
    let mut sum_nll_fp32 = 0.0_f64;
    let mut sum_nll_ahsq = 0.0_f64;
    let mut sum_kl = 0.0_f64;
    let mut top1_matches = 0usize;
    let mut top5_matches = 0usize;
    let mut all_fp32_logits = Vec::with_capacity(steps * cfg.vocab_size);
    let mut all_ahsq_logits = Vec::with_capacity(steps * cfg.vocab_size);

    for pos in 0..steps {
        let tok = eval_tokens[pos];
        let target = eval_tokens[pos + 1];
        if target >= cfg.vocab_size {
            return Err(SafeTensorError::InvalidModelConfig(format!(
                "eval target token {target} out of bounds for vocab_size {}",
                cfg.vocab_size
            )));
        }

        let logits_fp32 = fp32_runner.forward_token(tok, pos, &mut fp32_cache)?;
        let logits_ahsq = ahsq_runner.forward_token(tok, pos, &mut ahsq_cache)?;

        let p_fp32 = softmax_f64(&logits_fp32);
        let p_ahsq = softmax_f64(&logits_ahsq);

        sum_nll_fp32 += -(p_fp32[target].max(1e-30)).ln();
        sum_nll_ahsq += -(p_ahsq[target].max(1e-30)).ln();

        let mut step_kl = 0.0_f64;
        for (&pf, &pa) in p_fp32.iter().zip(p_ahsq.iter()) {
            if pf > 0.0 {
                step_kl += pf * (pf / pa.max(1e-30)).ln();
            }
        }
        sum_kl += step_kl.max(0.0);

        let fp32_top1 = argmax_f32(&logits_fp32);
        let ahsq_top1 = argmax_f32(&logits_ahsq);
        if fp32_top1 == ahsq_top1 {
            top1_matches += 1;
        }
        if is_in_top_k(&logits_ahsq, fp32_top1, 5) {
            top5_matches += 1;
        }

        all_fp32_logits.extend_from_slice(&logits_fp32);
        all_ahsq_logits.extend_from_slice(&logits_ahsq);
    }

    let steps_f = steps as f64;
    let fp32_perplexity = (sum_nll_fp32 / steps_f).exp();
    let ahsq_perplexity = (sum_nll_ahsq / steps_f).exp();
    let kl_divergence = sum_kl / steps_f;
    let top1_agreement_pct = (top1_matches as f64 / steps_f) * 100.0;
    let top5_agreement_pct = (top5_matches as f64 / steps_f) * 100.0;
    let (logit_cosine_sim, logit_mae, logit_rmse, _) =
        error_metrics(&all_fp32_logits, &all_ahsq_logits);

    let fp32_gen = fp32_runner.generate_greedy(prompt, gen_tokens)?;
    let ahsq_gen = ahsq_runner.generate_greedy(prompt, gen_tokens)?;

    let fp32_model_bytes = safetensors_bytes.len();
    let ahsq_model_bytes = ahsq_bytes.len();
    let compression_ratio = if ahsq_model_bytes == 0 {
        0.0
    } else {
        fp32_model_bytes as f64 / ahsq_model_bytes as f64
    };

    Ok(InferenceEvalReport {
        fp32_perplexity,
        ahsq_perplexity,
        kl_divergence,
        top1_agreement_pct,
        top5_agreement_pct,
        logit_mae,
        logit_rmse,
        logit_cosine_sim,
        fp32_ttft_us: fp32_gen.ttft_us,
        ahsq_ttft_us: ahsq_gen.ttft_us,
        fp32_tokens_per_sec: fp32_gen.tokens_per_sec,
        ahsq_tokens_per_sec: ahsq_gen.tokens_per_sec,
        fp32_generated: fp32_gen.generated_tokens,
        ahsq_generated: ahsq_gen.generated_tokens,
        fp32_model_bytes,
        ahsq_model_bytes,
        compression_ratio,
        quantized_layers: ahsq_model.quantized_layers().len(),
        preserved_tensors: ahsq_model.preserved_tensors().len(),
    })
}

fn ahsq_has_tensor(model: &AhsqModel, name: &str) -> bool {
    model.get_quantized_layer(name).is_some() || model.get_preserved_tensor(name).is_some()
}

fn ahsq_tensor_shape_2d(model: &AhsqModel, name: &str) -> Result<(usize, usize), SafeTensorError> {
    if let Some(q) = model.get_quantized_layer(name) {
        return Ok((q.rows, q.cols));
    }
    if let Some(p) = model.get_preserved_tensor(name) {
        if p.shape.len() != 2 {
            return Err(SafeTensorError::InvalidModelConfig(format!(
                "expected 2D tensor '{name}', got shape {:?}",
                p.shape
            )));
        }
        // A 4-bit weight stores two columns per byte.
        let packed_q4 = model.preserved_tensors().iter().any(|s| {
            crate::intq::parse_group_scale_name(&s.name, name).is_some_and(|(bits, _)| bits == 4)
        });
        return Ok((
            p.shape[0],
            if packed_q4 {
                p.shape[1] * 2
            } else {
                p.shape[1]
            },
        ));
    }
    Err(SafeTensorError::TensorNotFound(name.to_string()))
}

fn load_st_1d_or_2d(
    file: &SafeTensorFile<'_>,
    name: &str,
    expected_shape: &[usize],
) -> Result<Vec<f32>, SafeTensorError> {
    let info = file
        .tensors()
        .iter()
        .find(|t| t.name == name)
        .ok_or_else(|| SafeTensorError::TensorNotFound(name.to_string()))?;
    if info.shape != expected_shape {
        return Err(SafeTensorError::InvalidModelConfig(format!(
            "tensor '{name}' shape mismatch: expected {:?}, got {:?}",
            expected_shape, info.shape
        )));
    }
    file.tensor_as_f32(name)
}

fn load_st_linear(
    file: &SafeTensorFile<'_>,
    name: &str,
    rows: usize,
    cols: usize,
) -> Result<LinearWeight, SafeTensorError> {
    let data = load_st_1d_or_2d(file, name, &[rows, cols])?;
    Ok(LinearWeight::Dense(DenseMatF32::new(rows, cols, data)?))
}

/// Tensors of an [`AhsqModel`] by name, taken (moved) by the loaders below.
struct AhsqTensors {
    quantized: std::collections::HashMap<String, AhsqQuantizedLayer>,
    preserved: std::collections::HashMap<String, crate::ahsq::AhsqPreservedTensor>,
}

impl AhsqTensors {
    fn new(model: AhsqModel) -> Self {
        let (quantized, preserved) = model.into_tensors();
        Self {
            quantized: quantized.into_iter().map(|q| (q.name.clone(), q)).collect(),
            preserved: preserved.into_iter().map(|p| (p.name.clone(), p)).collect(),
        }
    }
}

fn load_ahsq_norm(
    model: &mut AhsqTensors,
    name: &str,
    expected_len: usize,
) -> Result<Vec<f32>, SafeTensorError> {
    let p = model
        .preserved
        .remove(name)
        .ok_or_else(|| SafeTensorError::TensorNotFound(name.to_string()))?;
    if p.shape != [expected_len] {
        return Err(SafeTensorError::InvalidModelConfig(format!(
            "norm tensor '{name}' shape mismatch: expected [{expected_len}], got {:?}",
            p.shape
        )));
    }
    p.try_to_f32()
}

/// If `p` is an int8 tensor, takes its scale tensor from `model` and builds the matrix.
fn take_int8(
    model: &mut AhsqTensors,
    p: &crate::ahsq::AhsqPreservedTensor,
    rows: usize,
    cols: usize,
) -> Result<Option<Int8Mat>, SafeTensorError> {
    if p.dtype != TensorDType::I8 {
        return Ok(None);
    }
    let scale_name = format!("{}{}", p.name, crate::ahsq::INT8_SCALE_SUFFIX);
    let s = model.preserved.remove(&scale_name).ok_or_else(|| {
        SafeTensorError::InvalidModelConfig(format!(
            "int8 tensor '{}' has no scale tensor '{scale_name}'",
            p.name
        ))
    })?;
    Int8Mat::new(
        &p.name,
        rows,
        cols,
        p.raw_bytes.clone(),
        &s.shape,
        s.try_to_f32()?,
    )
    .map(Some)
}

fn load_ahsq_embed(
    model: &mut AhsqTensors,
    name: &str,
    vocab_size: usize,
    dim: usize,
) -> Result<Embedding, SafeTensorError> {
    if let Some(p) = model.preserved.remove(name) {
        if p.shape != [vocab_size, dim] {
            return Err(SafeTensorError::InvalidModelConfig(format!(
                "embedding '{name}' shape mismatch: expected [{vocab_size}, {dim}], got {:?}",
                p.shape
            )));
        }
        if let Some(m) = take_int8(model, &p, vocab_size, dim)? {
            return Ok(Embedding::Int8(m));
        }
        if is_raw_float(p.dtype) && p.raw_bytes.len() == vocab_size * dim * p.dtype.byte_size() {
            return Ok(Embedding::Raw {
                dtype: p.dtype,
                raw: p.raw_bytes,
            });
        }
        return p.try_to_f32().map(Embedding::F32);
    }
    if let Some(q) = model.quantized.remove(name) {
        if q.rows != vocab_size || q.cols != dim {
            return Err(SafeTensorError::InvalidModelConfig(format!(
                "embedding '{name}' shape mismatch: expected [{vocab_size}, {dim}], got [{}, {}]",
                q.rows, q.cols
            )));
        }
        return Ok(Embedding::F32(dequantize_ahsq_layer(&q)));
    }
    Err(SafeTensorError::TensorNotFound(name.to_string()))
}

fn load_ahsq_linear(
    model: &mut AhsqTensors,
    name: &str,
    rows: usize,
    cols: usize,
) -> Result<LinearWeight, SafeTensorError> {
    if let Some(q) = model.quantized.remove(name) {
        if q.rows != rows || q.cols != cols {
            return Err(SafeTensorError::InvalidModelConfig(format!(
                "layer '{name}' shape mismatch: expected [{rows}, {cols}], got [{}, {}]",
                q.rows, q.cols
            )));
        }
        return Ok(LinearWeight::from_ahsq_layer(q));
    }
    let scale_key = model
        .preserved
        .keys()
        .find(|k| crate::intq::parse_group_scale_name(k, name).is_some())
        .cloned();
    if let Some(scale_key) = scale_key {
        let scale = model.preserved.remove(&scale_key).expect("key just found");
        let q = model.preserved.remove(name).ok_or_else(|| {
            SafeTensorError::InvalidModelConfig(format!(
                "scale tensor '{scale_key}' has no weight '{name}'"
            ))
        })?;
        return Ok(LinearWeight::GroupInt(crate::intq::GroupIntMat::new(
            &q, &scale, rows, cols,
        )?));
    }
    if let Some(p) = model.preserved.remove(name) {
        if p.shape != [rows, cols] {
            return Err(SafeTensorError::InvalidModelConfig(format!(
                "preserved layer '{name}' shape mismatch: expected [{rows}, {cols}], got {:?}",
                p.shape
            )));
        }
        if let Some(m) = take_int8(model, &p, rows, cols)? {
            return Ok(LinearWeight::Int8(m));
        }
        if is_raw_float(p.dtype) && p.raw_bytes.len() == rows * cols * p.dtype.byte_size() {
            return Ok(LinearWeight::Raw {
                rows,
                cols,
                dtype: p.dtype,
                raw: p.raw_bytes,
            });
        }
        return Ok(LinearWeight::Dense(DenseMatF32::new(
            rows,
            cols,
            p.try_to_f32()?,
        )?));
    }
    Err(SafeTensorError::TensorNotFound(name.to_string()))
}

fn dequantize_ahsq_layer(layer: &AhsqQuantizedLayer) -> Vec<f32> {
    let bitmat = BitMat158 {
        rows: layer.rows,
        cols: layer.cols,
        scale: 1.0,
        packed: layer.packed.clone(),
    };
    let mut out = Vec::with_capacity(layer.rows * layer.cols);
    for r in 0..layer.rows {
        for c in 0..layer.cols {
            let q = bitmat.get(r, c) as f32;
            let s = match layer.group_size {
                None => layer.scales.first().copied().unwrap_or(0.0),
                Some(g) => layer.scales[(r * layer.cols + c) / g],
            };
            out.push(q * s);
        }
    }
    out
}

#[inline]
fn rms_norm_with_weight(x: &[f32], weight: &[f32], eps: f32, out: &mut [f32]) {
    debug_assert_eq!(x.len(), weight.len());
    debug_assert_eq!(x.len(), out.len());
    let mean_sq = x.iter().map(|&v| v * v).sum::<f32>() / (x.len() as f32);
    let inv_rms = 1.0_f32 / (mean_sq + eps).sqrt();
    for ((o, &xi), &wi) in out.iter_mut().zip(x.iter()).zip(weight.iter()) {
        *o = xi * inv_rms * wi;
    }
}

#[inline]
fn apply_rope(vec: &mut [f32], num_heads: usize, head_dim: usize, pos: usize, rope_theta: f32) {
    let half = head_dim / 2;
    let pos_f = pos as f32;
    for h in 0..num_heads {
        let off = h * head_dim;
        for i in 0..half {
            let freq = 1.0_f32 / rope_theta.powf((2 * i) as f32 / head_dim as f32);
            let (sin_a, cos_a) = (pos_f * freq).sin_cos();
            let idx0 = off + 2 * i;
            let idx1 = idx0 + 1;
            let v0 = vec[idx0];
            let v1 = vec[idx1];
            vec[idx0] = v0 * cos_a - v1 * sin_a;
            vec[idx1] = v0 * sin_a + v1 * cos_a;
        }
    }
}

#[inline]
fn softmax_in_place(scores: &mut [f32]) {
    let max_val = scores.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let mut sum = 0.0_f32;
    for s in scores.iter_mut() {
        *s = (*s - max_val).exp();
        sum += *s;
    }
    let inv = 1.0_f32 / sum;
    for s in scores.iter_mut() {
        *s *= inv;
    }
}

fn softmax_f64(logits: &[f32]) -> Vec<f64> {
    let max_val = logits
        .iter()
        .copied()
        .map(f64::from)
        .fold(f64::NEG_INFINITY, f64::max);
    let mut probs: Vec<f64> = logits
        .iter()
        .map(|&v| (f64::from(v) - max_val).exp())
        .collect();
    let sum: f64 = probs.iter().sum();
    let inv = if sum > 0.0 { 1.0 / sum } else { 0.0 };
    for p in &mut probs {
        *p *= inv;
    }
    probs
}

fn argmax_f32(values: &[f32]) -> usize {
    let mut best_idx = 0usize;
    let mut best_val = f32::NEG_INFINITY;
    for (i, &v) in values.iter().enumerate() {
        if v > best_val {
            best_val = v;
            best_idx = i;
        }
    }
    best_idx
}

fn is_in_top_k(logits: &[f32], target_idx: usize, k: usize) -> bool {
    let target_val = logits[target_idx];
    let strictly_greater = logits.iter().filter(|&&v| v > target_val).count();
    strictly_greater < k
}

#[inline]
fn next_prng_u64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

#[inline]
fn next_prng_unit(state: &mut u64) -> f32 {
    let z = next_prng_u64(state);
    (((z >> 40) as f32) / ((1u32 << 24) as f32)) * 2.0 - 1.0
}

fn gen_dense_f32(len: usize, scale: f32, state: &mut u64) -> Vec<f32> {
    (0..len).map(|_| next_prng_unit(state) * scale).collect()
}

fn gen_norm_f32(len: usize, state: &mut u64) -> Vec<f32> {
    (0..len)
        .map(|_| 1.0 + 0.1 * next_prng_unit(state))
        .collect()
}

fn gen_ternary_clustered_f32(len: usize, scale: f32, state: &mut u64) -> Vec<f32> {
    (0..len)
        .map(|_| {
            let r = next_prng_u64(state);
            let bucket = (r >> 56) % 10;
            let t = if bucket == 0 {
                0.0_f32
            } else if (bucket & 1) == 1 {
                -1.0_f32
            } else {
                1.0_f32
            };
            let jitter = next_prng_unit(state) * (0.06 * scale);
            t * scale + jitter
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Independent full-sequence (non-KV-cached) Llama forward pass returning logits for the last token.
    fn full_sequence_reference_last_logits(
        runner: &TransformerRunner,
        tokens: &[usize],
    ) -> Vec<f32> {
        let cfg = runner.config();
        let seq_len = tokens.len();
        let dim = cfg.dim;
        let hidden_dim = cfg.hidden_dim;
        let num_heads = cfg.num_heads;
        let num_kv_heads = cfg.num_kv_heads;
        let head_dim = dim / num_heads;
        let kv_dim = num_kv_heads * head_dim;
        let inv_sqrt_head_dim = 1.0_f32 / (head_dim as f32).sqrt();

        // Hidden states [seq_len][dim]
        let mut xs: Vec<Vec<f32>> = tokens
            .iter()
            .map(|&tok| runner.embedding_row(tok))
            .collect();

        for layer in &runner.layers {
            let mut qs = vec![vec![0.0_f32; dim]; seq_len];
            let mut ks = vec![vec![0.0_f32; kv_dim]; seq_len];
            let mut vs = vec![vec![0.0_f32; kv_dim]; seq_len];
            let mut x_norm = vec![0.0_f32; dim];

            for pos in 0..seq_len {
                rms_norm_with_weight(&xs[pos], &layer.input_layernorm, cfg.rms_eps, &mut x_norm);
                layer.q_proj.linear_forward(&x_norm, &mut qs[pos]).unwrap();
                layer.k_proj.linear_forward(&x_norm, &mut ks[pos]).unwrap();
                layer.v_proj.linear_forward(&x_norm, &mut vs[pos]).unwrap();
                apply_rope(&mut qs[pos], num_heads, head_dim, pos, cfg.rope_theta);
                apply_rope(&mut ks[pos], num_kv_heads, head_dim, pos, cfg.rope_theta);
            }

            let mut attn_proj = vec![0.0_f32; dim];
            let mut gate = vec![0.0_f32; hidden_dim];
            let mut up = vec![0.0_f32; hidden_dim];
            let mut act = vec![0.0_f32; hidden_dim];
            let mut down = vec![0.0_f32; dim];

            for pos in 0..seq_len {
                let mut attn_heads = vec![0.0_f32; dim];
                for h in 0..num_heads {
                    let h_off = h * head_dim;
                    // Query head h reads key/value head h / (num_heads / num_kv_heads).
                    let kv_off = (h / (num_heads / num_kv_heads)) * head_dim;
                    let q_head = &qs[pos][h_off..h_off + head_dim];
                    let mut scores = vec![0.0_f32; pos + 1];
                    for t in 0..=pos {
                        let k_head = &ks[t][kv_off..kv_off + head_dim];
                        let dot: f32 = q_head
                            .iter()
                            .zip(k_head.iter())
                            .map(|(&qa, &ka)| qa * ka)
                            .sum();
                        scores[t] = dot * inv_sqrt_head_dim;
                    }
                    softmax_in_place(&mut scores);
                    for t in 0..=pos {
                        let v_head = &vs[t][kv_off..kv_off + head_dim];
                        for i in 0..head_dim {
                            attn_heads[h_off + i] += scores[t] * v_head[i];
                        }
                    }
                }
                layer
                    .o_proj
                    .linear_forward(&attn_heads, &mut attn_proj)
                    .unwrap();
                for i in 0..dim {
                    xs[pos][i] += attn_proj[i];
                }

                rms_norm_with_weight(
                    &xs[pos],
                    &layer.post_attention_layernorm,
                    cfg.rms_eps,
                    &mut x_norm,
                );
                layer.gate_proj.linear_forward(&x_norm, &mut gate).unwrap();
                layer.up_proj.linear_forward(&x_norm, &mut up).unwrap();
                for i in 0..hidden_dim {
                    act[i] = silu(gate[i]) * up[i];
                }
                layer.down_proj.linear_forward(&act, &mut down).unwrap();
                for i in 0..dim {
                    xs[pos][i] += down[i];
                }
            }
        }

        let mut x_norm = vec![0.0_f32; dim];
        rms_norm_with_weight(
            xs.last().unwrap(),
            &runner.final_norm,
            cfg.rms_eps,
            &mut x_norm,
        );
        let mut logits = vec![0.0_f32; cfg.vocab_size];
        runner.lm_head.linear_forward(&x_norm, &mut logits).unwrap();
        logits
    }

    #[test]
    fn int8_embedding_and_lm_head_track_the_16_bit_model_at_a_fraction_of_the_size() {
        let cfg = TransformerConfig::demo_micro();
        let st = write_demo_transformer_safetensors(&cfg);
        let base_opts = QuantizeOptions::llm_default();
        let base = AhsqModel::load(
            &quantize_safetensors_to_ahsq(&st, base_opts.clone())
                .unwrap()
                .0,
        )
        .unwrap();
        let int8_file = crate::ahsq::FileImage::from_vec(
            quantize_safetensors_to_ahsq(&st, base_opts.with_int8_embeddings())
                .unwrap()
                .0,
        );
        let int8 = AhsqModel::load_shared(&int8_file).unwrap();

        // Stored as int8 with one scale per token: per row for the table, per column for the head.
        let e = int8
            .get_preserved_tensor("model.embed_tokens.weight")
            .unwrap();
        assert_eq!(
            (e.dtype, e.shape.clone()),
            (TensorDType::I8, vec![cfg.vocab_size, cfg.dim])
        );
        let es = int8
            .get_preserved_tensor("model.embed_tokens.weight.ahsare_int8_scale")
            .unwrap();
        assert_eq!(es.shape, vec![cfg.vocab_size, 1]);
        let hs = int8
            .get_preserved_tensor("lm_head.weight.ahsare_int8_scale")
            .unwrap();
        assert_eq!(hs.shape, vec![1, cfg.vocab_size]);

        // Every stored value is within half a step of the original.
        let orig = SafeTensorFile::parse(&st).unwrap();
        let orig_e = crate::decode_raw_to_f32(
            "e",
            orig.tensor_raw_bytes("model.embed_tokens.weight").unwrap(),
            TensorDType::F32,
        )
        .unwrap();
        let scales = es.try_to_f32().unwrap();
        for (i, (&o, &q)) in orig_e.iter().zip(e.raw_bytes.iter()).enumerate() {
            let s = scales[i / cfg.dim];
            assert!(
                (o - f32::from(q as i8) * s).abs() <= s * 0.5 + 1e-7,
                "element {i}"
            );
        }

        let r16 = TransformerRunner::from_ahsq(&base, cfg.clone()).unwrap();
        let r8 = TransformerRunner::from_ahsq_owned(int8, cfg.clone()).unwrap();
        assert!(matches!(&r8.embed_tokens, Embedding::Int8(m) if m.q.is_view_of(&int8_file)));
        assert!(matches!(&r8.lm_head, LinearWeight::Int8(m) if m.q.is_view_of(&int8_file)));
        let table_and_head = |r: &TransformerRunner| r.embed_tokens.bytes() + r.lm_head.bytes();
        let ratio = table_and_head(&r16) as f64 / table_and_head(&r8) as f64;
        assert!(
            ratio > 3.5,
            "embedding + LM head only {ratio:.2}x smaller than f32"
        );

        let (mut c16, mut c8) = (KvCache::new(&cfg), KvCache::new(&cfg));
        let (mut worst, mut same_top1, mut n) = (1.0_f64, 0, 0);
        for (pos, tok) in (0..32).map(|i| (i * 37 + 11) % cfg.vocab_size).enumerate() {
            let a = r16.forward_token(tok, pos, &mut c16).unwrap();
            let b = r8.forward_token(tok, pos, &mut c8).unwrap();
            let dot: f64 = a
                .iter()
                .zip(&b)
                .map(|(x, y)| f64::from(*x) * f64::from(*y))
                .sum();
            let na: f64 = a.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>().sqrt();
            let nb: f64 = b.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>().sqrt();
            worst = worst.min(dot / (na * nb));
            let argmax = |v: &[f32]| {
                v.iter()
                    .enumerate()
                    .max_by(|x, y| x.1.total_cmp(y.1))
                    .unwrap()
                    .0
            };
            same_top1 += usize::from(argmax(&a) == argmax(&b));
            n += 1;
        }
        eprintln!("int8 embedding/LM head: worst logit cosine {worst:.5}, same top-1 {same_top1}/{n}, {ratio:.2}x smaller");
        // Measured on this random-weight demo (nearly flat logits): cosine 0.998, 27/32.
        assert!(worst > 0.995, "worst cosine {worst}");
        assert!(same_top1 * 10 >= n * 8, "top-1 agreement {same_top1}/{n}");
    }

    #[test]
    fn int8_tensors_without_valid_scales_are_rejected() {
        let cfg = TransformerConfig::demo_micro();
        let st = write_demo_transformer_safetensors(&cfg);
        let bytes = quantize_safetensors_to_ahsq(
            &st,
            QuantizeOptions::llm_default().with_int8_embeddings(),
        )
        .unwrap()
        .0;
        let model = AhsqModel::load(&bytes).unwrap();
        let (quantized, preserved) = model.clone().into_tensors();
        let rebuild = |edit: &dyn Fn(&mut Vec<crate::ahsq::AhsqPreservedTensor>)| {
            let mut p = preserved.clone();
            edit(&mut p);
            let mut tensors = AhsqTensors {
                quantized: quantized
                    .iter()
                    .map(|q| (q.name.clone(), q.clone()))
                    .collect(),
                preserved: p.into_iter().map(|t| (t.name.clone(), t)).collect(),
            };
            let head = tensors.preserved.remove("lm_head.weight").unwrap();
            take_int8(&mut tensors, &head, cfg.dim, cfg.vocab_size)
        };
        assert!(rebuild(&|_| {}).unwrap().is_some());
        let err = rebuild(&|p| p.retain(|t| !t.name.ends_with(crate::ahsq::INT8_SCALE_SUFFIX)))
            .unwrap_err();
        assert!(err.to_string().contains("no scale tensor"), "{err}");
        let err = rebuild(&|p| {
            for t in p.iter_mut() {
                if t.name == "lm_head.weight.ahsare_int8_scale" {
                    t.shape = vec![cfg.vocab_size, 1];
                }
            }
        })
        .unwrap_err();
        assert!(err.to_string().contains("scale shape"), "{err}");
        let err = rebuild(&|p| {
            for t in p.iter_mut() {
                if t.name == "lm_head.weight.ahsare_int8_scale" {
                    let mut raw = t.raw_bytes.to_vec();
                    raw[..4].copy_from_slice(&(-1.0_f32).to_le_bytes());
                    t.raw_bytes = raw.into();
                }
            }
        })
        .unwrap_err();
        assert!(err.to_string().contains("invalid int8 scale"), "{err}");
    }

    #[test]
    fn grouped_query_attention_matches_reference_and_shrinks_the_kv_cache() {
        let tokens = [3usize, 17, 42, 99, 128, 7, 250];
        for (heads, kv_heads) in [(8usize, 2usize), (8, 1), (4, 2)] {
            let mut cfg = TransformerConfig::demo_micro();
            cfg.num_heads = heads;
            cfg.num_kv_heads = kv_heads;
            assert_eq!(cfg.kv_dim(), kv_heads * (cfg.dim / heads));
            let st_bytes = write_demo_transformer_safetensors(&cfg);
            let st = SafeTensorFile::parse(&st_bytes).unwrap();
            assert_eq!(
                st.tensors()
                    .iter()
                    .find(|t| t.name == "model.layers.0.self_attn.k_proj.weight")
                    .unwrap()
                    .shape,
                vec![cfg.dim, cfg.kv_dim()]
            );
            let fp32 = TransformerRunner::from_safetensors(&st, cfg.clone()).unwrap();

            let bytes = quantize_safetensors_to_ahsq(&st_bytes, QuantizeOptions::llm_default())
                .unwrap()
                .0;
            let model = AhsqModel::load(&bytes).unwrap();
            let inferred = TransformerConfig::infer_from_ahsq_with(&model, false).unwrap();
            assert_eq!(inferred, cfg, "config round trip for {heads}/{kv_heads}");
            let ahsq = TransformerRunner::from_ahsq(&model, inferred).unwrap();

            for (label, runner) in [("fp32", &fp32), ("ahsq", &ahsq)] {
                let mut cache = KvCache::new(&cfg);
                for (pos, &tok) in tokens.iter().enumerate() {
                    let got = runner.forward_token(tok, pos, &mut cache).unwrap();
                    let want = full_sequence_reference_last_logits(runner, &tokens[..=pos]);
                    let err = got
                        .iter()
                        .zip(&want)
                        .map(|(a, b)| (a - b).abs())
                        .fold(0.0_f32, f32::max);
                    assert!(err < 1e-4, "{label} {heads}/{kv_heads} pos={pos}: {err}");
                }
                // Only the key/value heads are cached.
                let group = heads / kv_heads;
                let mut mha = cfg.clone();
                mha.num_kv_heads = heads;
                for p in [KvPrecision::F32, KvPrecision::Int8] {
                    assert_eq!(
                        KvCache::bytes_per_position(&cfg, p) * group,
                        KvCache::bytes_per_position(&mha, p)
                    );
                }
                assert_eq!(
                    cache.allocated_bytes(),
                    KvCache::bytes_per_position(&cfg, KvPrecision::F32) * 16,
                    "first growth step holds 16 positions"
                );
            }
            // A cache built for another head layout is refused.
            let mut mha = cfg.clone();
            mha.num_kv_heads = heads;
            if kv_heads != heads {
                let mut wrong = KvCache::new(&mha);
                assert!(fp32.forward_token(1, 0, &mut wrong).is_err());
            }
        }
        let mut bad = TransformerConfig::demo_micro();
        bad.num_kv_heads = 3;
        assert!(bad.validate().is_err());
        bad.num_kv_heads = 0;
        assert!(bad.validate().is_err());
    }

    #[test]
    fn kv_cache_incremental_matches_full_recomputation_parity() {
        let cfg = TransformerConfig::demo_micro();
        let st_bytes = write_demo_transformer_safetensors(&cfg);
        let st_file = SafeTensorFile::parse(&st_bytes).unwrap();
        let fp32_runner = TransformerRunner::from_safetensors(&st_file, cfg.clone()).unwrap();

        let (ahsq_bytes, _) =
            quantize_safetensors_to_ahsq(&st_bytes, QuantizeOptions::llm_default()).unwrap();
        let ahsq_model = AhsqModel::load(&ahsq_bytes).unwrap();
        let ahsq_runner = TransformerRunner::from_ahsq(&ahsq_model, cfg.clone()).unwrap();

        let tokens = [3usize, 17, 42, 99, 128, 7];

        for (label, runner) in [("fp32", &fp32_runner), ("ahsq", &ahsq_runner)] {
            let mut cache = KvCache::new(&cfg);
            assert_eq!(cache.seq_len(), 0);

            let mut last_incremental = Vec::new();
            for (pos, &tok) in tokens.iter().enumerate() {
                last_incremental = runner.forward_token(tok, pos, &mut cache).unwrap();
                assert_eq!(cache.seq_len(), pos + 1);

                let ref_logits = full_sequence_reference_last_logits(runner, &tokens[..=pos]);
                let max_err = last_incremental
                    .iter()
                    .zip(ref_logits.iter())
                    .map(|(a, b)| (a - b).abs())
                    .fold(0.0_f32, f32::max);
                assert!(
                    max_err < 1e-4,
                    "{label} pos={pos}: incremental vs full recomputation max_abs_err={max_err}"
                );
            }

            // Resetting cache and re-running must reproduce identical logits.
            cache.reset();
            assert_eq!(cache.seq_len(), 0);
            let mut rerun = Vec::new();
            for (pos, &tok) in tokens.iter().enumerate() {
                rerun = runner.forward_token(tok, pos, &mut cache).unwrap();
            }
            assert_eq!(last_incremental, rerun);
        }
    }

    #[test]
    fn llm_default_preserves_embeddings_lm_head_and_norms_while_quantizing_projections() {
        let cfg = TransformerConfig::demo_micro();
        let st_bytes = write_demo_transformer_safetensors(&cfg);
        let st_file = SafeTensorFile::parse(&st_bytes).unwrap();
        let opts = QuantizeOptions::llm_default();

        let (ahsq_bytes, report) = quantize_safetensors_to_ahsq(&st_bytes, opts).unwrap();
        let model = AhsqModel::load(&ahsq_bytes).unwrap();

        // 2 layers * 7 projections (q, k, v, o, gate, up, down) = 14 quantized layers.
        assert_eq!(model.quantized_layers().len(), 14);
        assert_eq!(report.layers.len(), 14);
        // Preserved: embed_tokens + lm_head + model.norm + 2 * (input_layernorm + post_attention_layernorm) = 7.
        assert_eq!(model.preserved_tensors().len(), 7);
        assert_eq!(report.preserved_tensors, 7);

        assert!(model
            .get_preserved_tensor("model.embed_tokens.weight")
            .is_some());
        assert!(model.get_preserved_tensor("lm_head.weight").is_some());
        assert!(model.get_preserved_tensor("model.norm.weight").is_some());
        assert!(model
            .get_quantized_layer("model.embed_tokens.weight")
            .is_none());
        assert!(model.get_quantized_layer("lm_head.weight").is_none());

        for l in 0..cfg.num_layers {
            assert!(model
                .get_quantized_layer(&format!("model.layers.{l}.self_attn.q_proj.weight"))
                .is_some());
            assert!(model
                .get_quantized_layer(&format!("model.layers.{l}.mlp.gate_proj.weight"))
                .is_some());
            assert!(model
                .get_preserved_tensor(&format!("model.layers.{l}.input_layernorm.weight"))
                .is_some());
        }

        // Verify preserved_tensor_f32 matches original SafeTensor F32 values exactly.
        assert_eq!(
            model
                .preserved_tensor_f32("model.embed_tokens.weight")
                .unwrap(),
            st_file.tensor_as_f32("model.embed_tokens.weight").unwrap()
        );
        assert_eq!(
            model.preserved_tensor_f32("lm_head.weight").unwrap(),
            st_file.tensor_as_f32("lm_head.weight").unwrap()
        );
    }

    #[test]
    fn evaluate_fp32_vs_ahsq_demo_micro_passes_quality_and_compression_thresholds() {
        let cfg = TransformerConfig::demo_micro();
        let st_bytes = write_demo_transformer_safetensors(&cfg);
        let prompt = [1usize, 5, 19, 42];
        let eval_tokens = [2usize, 8, 15, 23, 44, 67, 89, 101, 140, 200, 12];
        let gen_tokens = 6usize;

        let report = evaluate_fp32_vs_ahsq(
            &st_bytes,
            &cfg,
            &prompt,
            &eval_tokens,
            gen_tokens,
            QuantizeOptions::llm_default(),
        )
        .unwrap();

        assert!(report.fp32_perplexity.is_finite() && report.fp32_perplexity > 0.0);
        assert!(report.ahsq_perplexity.is_finite() && report.ahsq_perplexity > 0.0);
        assert!(report.kl_divergence.is_finite() && report.kl_divergence >= 0.0);
        assert!(
            report.top1_agreement_pct >= 80.0,
            "expected top1_agreement_pct >= 80.0, got {:.2}%",
            report.top1_agreement_pct
        );
        assert!(report.top5_agreement_pct >= report.top1_agreement_pct);
        assert!(
            report.logit_cosine_sim >= 0.90,
            "expected logit_cosine_sim >= 0.90, got {:.4}",
            report.logit_cosine_sim
        );
        assert!(
            report.compression_ratio > 2.0,
            "expected compression_ratio > 2.0, got {:.2}x",
            report.compression_ratio
        );
        assert!(report.logit_mae.is_finite() && report.logit_rmse.is_finite());
        assert_eq!(report.fp32_generated.len(), gen_tokens);
        assert_eq!(report.ahsq_generated.len(), gen_tokens);
        assert_eq!(report.quantized_layers, 14);
        assert_eq!(report.preserved_tensors, 7);

        // Verify TransformerConfig::infer_from_ahsq + TransformerRunner::from_ahsq directly.
        let (ahsq_bytes, _) =
            quantize_safetensors_to_ahsq(&st_bytes, QuantizeOptions::llm_default()).unwrap();
        let model = AhsqModel::load(&ahsq_bytes).unwrap();
        let inferred_cfg = TransformerConfig::infer_from_ahsq(&model).unwrap();
        assert_eq!(inferred_cfg, cfg);

        let direct_runner = TransformerRunner::from_ahsq(&model, inferred_cfg).unwrap();
        let direct_gen = direct_runner.generate_greedy(&prompt, gen_tokens).unwrap();
        assert_eq!(direct_gen.generated_tokens, report.ahsq_generated);

        // Also verify group-wise mixed-precision evaluation works cleanly.
        let mut grp_opts = QuantizeOptions::llm_default();
        grp_opts.group_size = Some(64);
        let grp_report =
            evaluate_fp32_vs_ahsq(&st_bytes, &cfg, &prompt, &eval_tokens, gen_tokens, grp_opts)
                .unwrap();
        assert!(grp_report.logit_cosine_sim >= 0.90);
        assert!(grp_report.top1_agreement_pct >= 80.0);

        // Verify non-trivial vocabulary predictions (at least 2 distinct generated tokens).
        let unique_fp32: std::collections::HashSet<usize> =
            report.fp32_generated.iter().copied().collect();
        assert!(
            unique_fp32.len() >= 2,
            "expected non-trivial generated token diversity, got {:?}",
            report.fp32_generated
        );

        // Verify full-quantized AHSQ (QuantizeOptions::default()) also loads and infers cleanly.
        let (full_ahsq_bytes, _) =
            quantize_safetensors_to_ahsq(&st_bytes, QuantizeOptions::default()).unwrap();
        let full_model = AhsqModel::load(&full_ahsq_bytes).unwrap();
        assert_eq!(full_model.quantized_layers().len(), 16);
        assert_eq!(full_model.preserved_tensors().len(), 5);
        let full_cfg = TransformerConfig::infer_from_ahsq(&full_model).unwrap();
        assert_eq!(full_cfg, cfg);
        let full_runner = TransformerRunner::from_ahsq(&full_model, full_cfg).unwrap();
        let full_gen = full_runner.generate_greedy(&prompt, gen_tokens).unwrap();
        assert_eq!(full_gen.generated_tokens.len(), gen_tokens);
    }

    /// Rewrites a current-format archive as a legacy v1 manifest (no `model_config`).
    fn downgrade_to_v1(bytes: &[u8], keep_config: bool) -> Vec<u8> {
        let manifest_len = u64::from_le_bytes(bytes[8..16].try_into().unwrap()) as usize;
        let manifest_end = 16 + manifest_len;
        let mut root: serde_json::Value = serde_json::from_slice(&bytes[16..manifest_end]).unwrap();
        root["version"] = serde_json::json!(1);
        if !keep_config {
            root.as_object_mut().unwrap().remove("model_config");
        }
        let manifest = serde_json::to_vec(&root).unwrap();
        let mut out = Vec::new();
        out.extend_from_slice(&bytes[..8]);
        out.extend_from_slice(&(manifest.len() as u64).to_le_bytes());
        out.extend_from_slice(&manifest);
        out.extend_from_slice(&bytes[manifest_end..]);
        out
    }

    fn cosine(a: &[f32], b: &[f32]) -> f64 {
        let dot: f64 = a
            .iter()
            .zip(b)
            .map(|(&x, &y)| f64::from(x) * f64::from(y))
            .sum();
        let na: f64 = a.iter().map(|&x| f64::from(x).powi(2)).sum::<f64>().sqrt();
        let nb: f64 = b.iter().map(|&x| f64::from(x).powi(2)).sum::<f64>().sqrt();
        dot / (na * nb)
    }

    #[test]
    fn int8_kv_cache_is_four_times_smaller_and_tracks_f32_logits() {
        let mut cfg = TransformerConfig::demo_micro();
        cfg.max_seq_len = 256;
        let runner = TransformerRunner::from_ahsq_owned(
            AhsqModel::load(&quantized_demo(&cfg)).unwrap(),
            cfg.clone(),
        )
        .unwrap();
        let mut f32_cache = KvCache::with_precision(&cfg, KvPrecision::F32);
        let mut i8_cache = KvCache::with_precision(&cfg, KvPrecision::Int8);
        let tokens: Vec<usize> = (0..64).map(|i| (i * 37 + 11) % cfg.vocab_size).collect();
        let (mut agree, mut worst) = (0, 1.0_f64);
        for (pos, &tok) in tokens.iter().enumerate() {
            let a = runner.forward_token(tok, pos, &mut f32_cache).unwrap();
            let b = runner.forward_token(tok, pos, &mut i8_cache).unwrap();
            worst = worst.min(cosine(&a, &b));
            agree += usize::from(argmax_f32(&a) == argmax_f32(&b));
        }
        eprintln!(
            "int8 KV vs f32 KV: worst logit cosine {worst:.5}, top-1 agreement {agree}/{}",
            tokens.len()
        );
        assert!(worst > 0.995, "worst logit cosine {worst}");
        assert!(
            agree * 100 >= tokens.len() * 90,
            "top-1 agreement {agree}/64"
        );

        // Memory follows the positions written, not max_seq_len, and int8 is ~4x smaller.
        let f32_per = KvCache::bytes_per_position(&cfg, KvPrecision::F32);
        let i8_per = KvCache::bytes_per_position(&cfg, KvPrecision::Int8);
        assert_eq!(f32_per, 2 * cfg.num_layers * cfg.dim * 4);
        assert!(f32_per as f64 / i8_per as f64 > 3.0);
        let used = f32_cache.allocated_bytes();
        assert!(
            used >= 64 * f32_per && used <= 64 * f32_per * 5 / 4,
            "{used}"
        );
        assert!(used < cfg.max_seq_len * f32_per / 3);
        assert!(i8_cache.allocated_bytes() * 3 < used);

        let gen = runner
            .generate_greedy_with(&tokens[..8], 8, KvPrecision::Int8)
            .unwrap();
        assert_eq!(gen.kv_precision, KvPrecision::Int8);
        assert!(gen.kv_cache_bytes > 0 && gen.kv_cache_bytes < 16 * f32_per);
    }

    #[test]
    fn half_precision_embedding_and_lm_head_stay_half_size() {
        let cfg = TransformerConfig::demo_micro();
        let st = write_demo_transformer_safetensors(&cfg);
        let parsed = SafeTensorFile::parse(&st).unwrap();
        // Re-encode every float tensor as BF16.
        let converted: Vec<(String, Vec<usize>, Vec<u8>)> = parsed
            .tensors()
            .iter()
            .map(|t| {
                let vals = parsed.tensor_as_f32(&t.name).unwrap();
                let raw = vals
                    .iter()
                    .flat_map(|&x| crate::f32_to_bf16_bits(x).to_le_bytes())
                    .collect();
                (t.name.clone(), t.shape.clone(), raw)
            })
            .collect();
        let entries: Vec<(&str, TensorDType, &[usize], &[u8])> = converted
            .iter()
            .map(|(n, sh, raw)| (n.as_str(), TensorDType::BF16, sh.as_slice(), raw.as_slice()))
            .collect();
        let bf16_st = encode_safetensors_with_metadata(&entries, parsed.metadata());
        let bf16_ahsq = quantize_safetensors_to_ahsq(&bf16_st, QuantizeOptions::llm_default())
            .unwrap()
            .0;
        let half =
            TransformerRunner::from_ahsq_owned(AhsqModel::load(&bf16_ahsq).unwrap(), cfg.clone())
                .unwrap();
        let full = TransformerRunner::from_ahsq_owned(
            AhsqModel::load(&quantized_demo(&cfg)).unwrap(),
            cfg.clone(),
        )
        .unwrap();
        // Embedding and LM head: 2 bytes per element instead of 4.
        let saved = full.weight_bytes() - half.weight_bytes();
        assert_eq!(saved, 2 * cfg.vocab_size * cfg.dim * 2);
        // The BF16 model's rows decode to the BF16-rounded F32 values.
        let row = half.embedding_row(3);
        let reference = full.embedding_row(3);
        for (&h, &f) in row.iter().zip(&reference) {
            assert_eq!(h, crate::bf16_bits_to_f32(crate::f32_to_bf16_bits(f)));
        }
        let mut c1 = KvCache::new(&cfg);
        let mut c2 = KvCache::new(&cfg);
        let a = half.forward_token(5, 0, &mut c1).unwrap();
        let b = full.forward_token(5, 0, &mut c2).unwrap();
        assert!(cosine(&a, &b) > 0.99, "{}", cosine(&a, &b));
    }

    #[test]
    fn half_linear_matches_dense_on_the_same_values() {
        let (rows, cols) = (5, 7);
        let vals: Vec<f32> = (0..rows * cols).map(|i| (i as f32 * 0.37).sin()).collect();
        let raw: Vec<u8> = vals
            .iter()
            .flat_map(|&x| crate::f32_to_f16_bits(x).to_le_bytes())
            .collect();
        let rounded: Vec<f32> = vals
            .iter()
            .map(|&x| crate::f16_bits_to_f32(crate::f32_to_f16_bits(x)))
            .collect();
        let half = LinearWeight::Raw {
            rows,
            cols,
            dtype: TensorDType::F16,
            raw: raw.into(),
        };
        let dense = LinearWeight::Dense(DenseMatF32::new(rows, cols, rounded).unwrap());
        let x = [0.5, -1.0, 0.0, 2.0, 0.25];
        let (mut a, mut b) = (vec![0.0; cols], vec![0.0; cols]);
        half.linear_forward(&x, &mut a).unwrap();
        dense.linear_forward(&x, &mut b).unwrap();
        for (p, q) in a.iter().zip(&b) {
            assert!((p - q).abs() < 1e-5, "{a:?} {b:?}");
        }
        assert_eq!(half.bytes(), rows * cols * 2);
        assert!(half.linear_forward(&x[..4], &mut a).is_err());
    }

    #[test]
    fn runner_multiplies_straight_from_the_file_image() {
        let cfg = TransformerConfig::demo_micro();
        let file = crate::ahsq::FileImage::from_vec(quantized_demo(&cfg));
        let runner =
            TransformerRunner::from_ahsq_owned(AhsqModel::load_shared(&file).unwrap(), cfg.clone())
                .unwrap();
        let view = |w: &LinearWeight| match w {
            LinearWeight::T158(b) => b.packed.is_view_of(&file),
            LinearWeight::T158Group { packed, .. } => packed.is_view_of(&file),
            LinearWeight::Raw { raw, .. } => raw.is_view_of(&file),
            LinearWeight::Int8(m) => m.q.is_view_of(&file),
            LinearWeight::GroupInt(m) => m.is_view_of(&file),
            LinearWeight::Dense(_) => false,
        };
        for l in &runner.layers {
            for w in [
                &l.q_proj,
                &l.k_proj,
                &l.v_proj,
                &l.o_proj,
                &l.gate_proj,
                &l.up_proj,
                &l.down_proj,
            ] {
                assert!(view(w), "projection copied instead of viewed");
            }
        }
        assert!(view(&runner.lm_head));
        assert!(
            matches!(&runner.embed_tokens, Embedding::Raw { raw, .. } if raw.is_view_of(&file))
        );
        // Only the small norm vectors are decoded copies.
        let copied = runner.final_norm.len() * 4
            + runner
                .layers
                .iter()
                .map(|l| (l.input_layernorm.len() + l.post_attention_layernorm.len()) * 4)
                .sum::<usize>();
        assert!(
            copied * 100 < runner.weight_bytes(),
            "{copied} of {}",
            runner.weight_bytes()
        );
        // Same results as a runner built from a private copy.
        let copy =
            TransformerRunner::from_ahsq(&AhsqModel::load(&file).unwrap(), cfg.clone()).unwrap();
        let (mut c1, mut c2) = (KvCache::new(&cfg), KvCache::new(&cfg));
        assert_eq!(
            runner.forward_token(7, 0, &mut c1).unwrap(),
            copy.forward_token(7, 0, &mut c2).unwrap()
        );
    }

    #[test]
    fn memory_mapped_model_matches_the_read_one_and_rejects_bad_files() {
        let cfg = TransformerConfig::demo_micro();
        let bytes = quantized_demo(&cfg);
        let dir = std::env::temp_dir().join(format!("ahsare_mmap_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("m.ahsq");
        std::fs::write(&path, &bytes).unwrap();

        let image = crate::ahsq::FileImage::map(&path).unwrap();
        assert!(image.is_mapped());
        assert_eq!(&image[..], &bytes[..]);
        let mapped = AhsqModel::load_shared(&image).unwrap();
        assert_eq!(mapped, AhsqModel::load(&bytes).unwrap());
        let runner = TransformerRunner::from_ahsq_owned(mapped, cfg.clone()).unwrap();
        match &runner.layers[0].q_proj {
            LinearWeight::T158(b) => assert!(b.packed.is_view_of(&image)),
            LinearWeight::T158Group { packed, .. } => assert!(packed.is_view_of(&image)),
            other => panic!("unexpected projection {other:?}"),
        }
        let read = TransformerRunner::from_ahsq_owned(
            AhsqModel::load_owned(bytes.clone()).unwrap(),
            cfg.clone(),
        )
        .unwrap();
        let prompt = [1usize, 2, 3, 4];
        assert_eq!(
            runner.generate_greedy(&prompt, 6).unwrap().generated_tokens,
            read.generate_greedy(&prompt, 6).unwrap().generated_tokens
        );
        assert_eq!(
            AhsqModel::load_mmap(&path).unwrap(),
            AhsqModel::load(&bytes).unwrap()
        );

        // A corrupted byte is caught by the checksum, through the mapping too.
        let mut bad = bytes.clone();
        let last = bad.len() - 1;
        bad[last] ^= 0xFF;
        let bad_path = dir.join("bad.ahsq");
        std::fs::write(&bad_path, &bad).unwrap();
        assert!(AhsqModel::load_mmap(&bad_path).is_err());
        // Empty and missing files are errors, not panics.
        let empty = dir.join("empty.ahsq");
        std::fs::write(&empty, b"").unwrap();
        assert!(!crate::ahsq::FileImage::map(&empty).unwrap().is_mapped());
        assert!(AhsqModel::load_mmap(&empty).is_err());
        let missing = AhsqModel::load_mmap(&dir.join("missing.ahsq")).unwrap_err();
        assert!(matches!(missing, SafeTensorError::Io(_)), "{missing:?}");
        drop(runner);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Worst logit cosine and top-1 agreement of `b` against `a` over 32 teacher-forced tokens.
    fn agreement(a: &TransformerRunner, b: &TransformerRunner) -> (f64, usize) {
        let cfg = a.config().clone();
        let (mut ca, mut cb) = (KvCache::new(&cfg), KvCache::new(&cfg));
        let (mut worst, mut same) = (1.0_f64, 0);
        let argmax = |v: &[f32]| {
            v.iter()
                .enumerate()
                .max_by(|x, y| x.1.total_cmp(y.1))
                .unwrap()
                .0
        };
        for (pos, tok) in (0..32).map(|i| (i * 37 + 11) % cfg.vocab_size).enumerate() {
            let x = a.forward_token(tok, pos, &mut ca).unwrap();
            let y = b.forward_token(tok, pos, &mut cb).unwrap();
            let dot: f64 = x
                .iter()
                .zip(&y)
                .map(|(p, q)| f64::from(*p) * f64::from(*q))
                .sum();
            let nx: f64 = x.iter().map(|p| f64::from(*p).powi(2)).sum::<f64>().sqrt();
            let ny: f64 = y.iter().map(|p| f64::from(*p).powi(2)).sum::<f64>().sqrt();
            worst = worst.min(dot / (nx * ny));
            same += usize::from(argmax(&x) == argmax(&y));
        }
        (worst, same)
    }

    #[test]
    fn four_and_eight_bit_weights_track_the_dense_model_far_better_than_ternary() {
        use crate::intq::WeightBits;
        let cfg = TransformerConfig::demo_micro();
        let st = write_demo_transformer_safetensors(&cfg);
        let dense =
            TransformerRunner::from_safetensors(&SafeTensorFile::parse(&st).unwrap(), cfg.clone())
                .unwrap();
        let build = |bits: WeightBits| {
            crate::ahsq::FileImage::from_vec(
                quantize_safetensors_to_ahsq(
                    &st,
                    QuantizeOptions::llm_default().with_weight_bits(bits),
                )
                .unwrap()
                .0,
            )
        };
        let projections = |r: &TransformerRunner| -> usize {
            r.layers
                .iter()
                .map(|l| {
                    [
                        &l.q_proj,
                        &l.k_proj,
                        &l.v_proj,
                        &l.o_proj,
                        &l.gate_proj,
                        &l.up_proj,
                        &l.down_proj,
                    ]
                    .iter()
                    .map(|w| w.bytes())
                    .sum::<usize>()
                })
                .sum()
        };
        let dense_bytes = projections(&dense);
        let mut results = Vec::new();
        for (bits, min_cos, min_top1, min_ratio) in [
            (WeightBits::Int8, 0.9995, 31, 3.7),
            (WeightBits::Int4, 0.98, 27, 7.0),
            (WeightBits::Ternary, 0.0, 0, 7.0),
        ] {
            let file = build(bits);
            let model = AhsqModel::load_shared(&file).unwrap();
            let runner = TransformerRunner::from_ahsq_owned(model, cfg.clone()).unwrap();
            let ratio = dense_bytes as f64 / projections(&runner) as f64;
            let (cos, top1) = agreement(&dense, &runner);
            assert!(
                cos >= min_cos && top1 >= min_top1 && ratio >= min_ratio,
                "{} bits: cosine {cos:.5}, top-1 {top1}/32, {ratio:.2}x smaller",
                bits.name()
            );
            if bits != WeightBits::Ternary {
                for l in &runner.layers {
                    assert!(
                        matches!(&l.up_proj, LinearWeight::GroupInt(m) if m.is_view_of(&file)
                        && m.bits() == bits.int_bits().unwrap() && m.group_size() == 32)
                    );
                }
            }
            results.push(cos);
        }
        // More bits, closer to the dense model.
        assert!(
            results[0] > results[1] && results[1] > results[2],
            "{results:?}"
        );

        // Group size is honoured, and a model without an embedded config still infers its
        // shapes from 4-bit weights (two columns per byte).
        let mut opts = QuantizeOptions::llm_default().with_weight_bits(WeightBits::Int4);
        opts.group_size = Some(16);
        let (bytes, report) = quantize_safetensors_to_ahsq(&st, opts).unwrap();
        assert!(report
            .layers
            .iter()
            .all(|l| l.cosine_sim_tmac_vs_dense > 0.99));
        let model = AhsqModel::load(&bytes).unwrap();
        assert!(model
            .get_preserved_tensor("model.layers.0.mlp.up_proj.weight.ahsare_q4g16_scale")
            .is_some());
        let inferred = TransformerConfig::infer_from_ahsq_with(&model, true).unwrap();
        assert_eq!(
            (inferred.dim, inferred.hidden_dim),
            (cfg.dim, cfg.hidden_dim)
        );

        // A weight whose scale tensor went missing, or a scale without its weight, is refused.
        let mut tensors = AhsqTensors::new(AhsqModel::load(&build(WeightBits::Int8)).unwrap());
        tensors
            .preserved
            .remove("model.layers.0.mlp.up_proj.weight");
        let err = load_ahsq_linear(
            &mut tensors,
            "model.layers.0.mlp.up_proj.weight",
            cfg.dim,
            cfg.hidden_dim,
        )
        .unwrap_err();
        assert!(err.to_string().contains("has no weight"), "{err}");
    }

    fn quantized_demo(cfg: &TransformerConfig) -> Vec<u8> {
        let st = write_demo_transformer_safetensors(cfg);
        quantize_safetensors_to_ahsq(&st, QuantizeOptions::llm_default())
            .unwrap()
            .0
    }

    #[test]
    fn same_width_with_different_heads_round_trips_its_own_head_count() {
        for heads in [2usize, 4, 1] {
            let mut cfg = TransformerConfig::demo_micro();
            cfg.num_heads = heads;
            cfg.num_kv_heads = heads;
            cfg.rope_theta = 500_000.0;
            cfg.rms_eps = 1e-6;
            cfg.max_seq_len = 96;
            assert_eq!(cfg.dim, 64);
            let bytes = quantized_demo(&cfg);
            let model = AhsqModel::load(&bytes).unwrap();
            let mc = model.model_config().expect("config embedded");
            assert_eq!(mc.num_heads, heads);
            assert_eq!(mc.head_dim, 64 / heads);
            assert_eq!(
                TransformerConfig::infer_from_ahsq_with(&model, false).unwrap(),
                cfg
            );
            // Re-encoding keeps the config.
            let again = AhsqModel::load(&model.to_bytes().unwrap()).unwrap();
            assert_eq!(again.model_config(), model.model_config());
        }
    }

    #[test]
    fn legacy_v1_archive_loads_but_inference_config_is_refused_unless_opted_in() {
        let cfg = TransformerConfig::demo_micro();
        let legacy = downgrade_to_v1(&quantized_demo(&cfg), false);
        let model = AhsqModel::load(&legacy).unwrap();
        assert!(model.model_config().is_none());
        let err = TransformerConfig::infer_from_ahsq_with(&model, false).unwrap_err();
        assert!(
            err.to_string().contains("no embedded model config"),
            "{err}"
        );
        let guessed = TransformerConfig::infer_from_ahsq_with(&model, true).unwrap();
        assert_eq!(guessed.num_heads, 4);
        assert!(TransformerRunner::from_ahsq(&model, guessed).is_ok());
    }

    #[test]
    fn model_config_inside_v1_manifest_or_inconsistent_with_dim_is_rejected() {
        let cfg = TransformerConfig::demo_micro();
        let bytes = quantized_demo(&cfg);
        assert!(AhsqModel::load(&downgrade_to_v1(&bytes, true)).is_err());

        let model = AhsqModel::load(&bytes).unwrap();
        let mut mc = cfg.to_ahsq_model_config();
        mc.head_dim = 8; // 4 * 8 != 64
        let bad = model.clone().with_model_config(mc).unwrap();
        assert!(TransformerConfig::infer_from_ahsq_with(&bad, false).is_err());
        // A key/value head count that does not divide the head count is rejected.
        let mut gqa = cfg.to_ahsq_model_config();
        gqa.num_kv_heads = 3;
        assert!(model.clone().with_model_config(gqa).is_err());
        // Declaring GQA for a model whose key projection is full width fails at load.
        let mut gqa = cfg.to_ahsq_model_config();
        gqa.num_kv_heads = 2;
        let gqa_model = model.with_model_config(gqa).unwrap();
        let gqa_cfg = TransformerConfig::infer_from_ahsq_with(&gqa_model, false).unwrap();
        assert_eq!(gqa_cfg.num_kv_heads, 2);
        assert!(TransformerRunner::from_ahsq(&gqa_model, gqa_cfg).is_err());
    }
}
