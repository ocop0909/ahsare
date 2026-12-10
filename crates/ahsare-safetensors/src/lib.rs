//! Phase 4 Hugging Face `.safetensors` Reader, Writer & 1.58-Bit Quantizer for Ahsare v3.0.0.

pub mod ahsq;
pub mod float_conv;
pub mod sharded;
pub mod transformer;

use std::collections::BTreeMap;

use ahsare_matrix::{DenseMatF32, MatrixError};
use serde_json::{json, Value};
use thiserror::Error;

pub use ahsq::{
    quantize_safetensors_to_ahsq, AhsqModel, AhsqPreservedTensor, AhsqQuantizedLayer,
    QuantizeOptions, AHSQ_MAGIC,
};
pub use float_conv::{
    bf16_bits_to_f32, f16_bits_to_f32, f32_to_bf16_bits, f32_to_f16_bits,
};
pub use sharded::{quantize_sharded_safetensors_dir, write_demo_sharded_safetensors_dir};
pub use transformer::{
    evaluate_fp32_vs_ahsq, write_demo_transformer_safetensors, GenerationResult,
    InferenceEvalReport, KvCache, LinearWeight, TransformerConfig, TransformerRunner,
};

/// Maximum permitted `.safetensors` JSON header size (64 MiB).
pub const MAX_HEADER_LEN: u64 = 64 * 1024 * 1024;

/// Errors returned while parsing `.safetensors` archives or quantizing tensors.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum SafeTensorError {
    /// File is smaller than the 8-byte header length prefix or truncated before header end.
    #[error("truncated safetensors header")]
    TruncatedHeader,
    /// Header length is zero or exceeds the 64 MiB safety limit.
    #[error("invalid safetensors header length: {0} bytes")]
    InvalidHeaderLength(u64),
    /// Header bytes are not valid UTF-8.
    #[error("safetensors header is not valid UTF-8")]
    InvalidUtf8,
    /// Header JSON could not be parsed or has invalid structure.
    #[error("invalid safetensors JSON header: {0}")]
    InvalidJson(String),
    /// Tensor uses an unsupported or unknown dtype.
    #[error("unsupported tensor dtype: {0}")]
    UnsupportedDType(String),
    /// Tensor metadata entry is missing required fields or malformed.
    #[error("invalid tensor metadata for '{name}': {detail}")]
    InvalidTensorSpec {
        /// Tensor name.
        name: String,
        /// Validation failure detail.
        detail: String,
    },
    /// Tensor byte offsets exceed payload bounds or have `end < start`.
    #[error("invalid data_offsets [{start}, {end}] for '{name}' (payload len {payload_len})")]
    InvalidOffsets {
        /// Tensor name.
        name: String,
        /// Start byte offset within payload.
        start: usize,
        /// End byte offset within payload.
        end: usize,
        /// Available payload length in bytes.
        payload_len: usize,
    },
    /// Two or more tensors have overlapping byte ranges in the binary payload.
    #[error("overlapping tensor data offsets: {0}")]
    OverlappingOffsets(String),
    /// Byte length `[start..end]` does not match `product(shape) * dtype_size`.
    #[error("byte length mismatch for '{name}': expected {expected}, found {found}")]
    ByteLengthMismatch {
        /// Tensor name.
        name: String,
        /// Expected byte length from `shape * dtype_size`.
        expected: usize,
        /// Actual byte length `end - start`.
        found: usize,
    },
    /// Requested tensor name does not exist in the file.
    #[error("tensor not found: {0}")]
    TensorNotFound(String),
    /// Malformed or unsupported `.ahsq` quantized model archive.
    #[error("invalid AHSQ format: {0}")]
    InvalidAhsqFormat(String),
    /// `.ahsq` payload FNV-1a 64-bit checksum failed verification.
    #[error("AHSQ payload checksum mismatch: expected 0x{expected:016x}, actual 0x{actual:016x}")]
    AhsqChecksumMismatch {
        /// Checksum recorded in the `.ahsq` manifest.
        expected: u64,
        /// Checksum computed over the payload bytes.
        actual: u64,
    },
    /// Invalid quantization option was supplied.
    #[error("invalid quantization option: {0}")]
    InvalidQuantizeOption(String),
    /// Filesystem I/O error.
    #[error("I/O error: {0}")]
    Io(String),
    /// Path traversal or unsafe shard path detected.
    #[error("unsafe shard path blocked: {0}")]
    PathTraversal(String),
    /// Invalid or malformed `model.safetensors.index.json`.
    #[error("invalid sharded SafeTensors index: {0}")]
    InvalidIndex(String),
    /// Invalid transformer configuration or missing/mismatched model dimensions.
    #[error("invalid transformer model config: {0}")]
    InvalidModelConfig(String),
    /// Matrix quantization or validation error.
    #[error("matrix error: {0}")]
    Matrix(#[from] MatrixError),
}

/// Supported Hugging Face `.safetensors` element data types.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TensorDType {
    /// IEEE-754 32-bit float (`"F32"`).
    F32,
    /// IEEE-754 16-bit half float (`"F16"`).
    F16,
    /// Brain floating-point 16-bit (`"BF16"`).
    BF16,
}

impl TensorDType {
    /// Size of a single element in bytes.
    #[inline]
    pub const fn byte_size(self) -> usize {
        match self {
            Self::F32 => 4,
            Self::F16 | Self::BF16 => 2,
        }
    }

    /// Canonical Hugging Face SafeTensors dtype string.
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::F32 => "F32",
            Self::F16 => "F16",
            Self::BF16 => "BF16",
        }
    }

    /// Parses a SafeTensors dtype string (`"F32"`, `"F16"`, or `"BF16"`).
    pub fn from_str_name(s: &str) -> Result<Self, SafeTensorError> {
        match s {
            "F32" => Ok(Self::F32),
            "F16" => Ok(Self::F16),
            "BF16" => Ok(Self::BF16),
            other => Err(SafeTensorError::UnsupportedDType(other.to_string())),
        }
    }
}

/// Metadata descriptor for a single tensor inside a `.safetensors` file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TensorInfo {
    /// Fully qualified tensor name (e.g., `"model.layers.0.mlp.gate_proj.weight"`).
    pub name: String,
    /// Element storage data type.
    pub dtype: TensorDType,
    /// Tensor dimensions.
    pub shape: Vec<usize>,
    /// Inclusive start and exclusive end byte offsets relative to the binary payload start.
    pub data_offsets: (usize, usize),
}

/// Zero-copy parsed view over an in-memory `.safetensors` archive.
#[derive(Debug, Clone)]
pub struct SafeTensorFile<'a> {
    tensors: Vec<TensorInfo>,
    payload: &'a [u8],
}

impl<'a> SafeTensorFile<'a> {
    /// Parses and strictly validates a `.safetensors` binary buffer.
    pub fn parse(bytes: &'a [u8]) -> Result<Self, SafeTensorError> {
        if bytes.len() < 8 {
            return Err(SafeTensorError::TruncatedHeader);
        }
        let header_len_u64 = u64::from_le_bytes([
            bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
        ]);
        if header_len_u64 == 0 || header_len_u64 > MAX_HEADER_LEN {
            return Err(SafeTensorError::InvalidHeaderLength(header_len_u64));
        }
        let header_len = usize::try_from(header_len_u64)
            .map_err(|_| SafeTensorError::InvalidHeaderLength(header_len_u64))?;
        let data_start = 8usize
            .checked_add(header_len)
            .ok_or(SafeTensorError::InvalidHeaderLength(header_len_u64))?;
        if data_start > bytes.len() {
            return Err(SafeTensorError::TruncatedHeader);
        }

        let header_bytes = &bytes[8..data_start];
        let payload = &bytes[data_start..];
        if std::str::from_utf8(header_bytes).is_err() {
            return Err(SafeTensorError::InvalidUtf8);
        }
        let root: Value = serde_json::from_slice::<Value>(header_bytes)
            .map_err(|e| SafeTensorError::InvalidJson(e.to_string()))?;
        let entries = root
            .as_object()
            .ok_or_else(|| SafeTensorError::InvalidJson("header root must be a JSON object".into()))?;

        let mut tensors = Vec::with_capacity(entries.len());

        for (name, val) in entries {
            if name == "__metadata__" {
                if !val.is_object() {
                    return Err(SafeTensorError::InvalidJson(
                        "__metadata__ must be a JSON object".into(),
                    ));
                }
                continue;
            }

            let info = parse_tensor_entry(name, val, payload.len())?;
            tensors.push(info);
        }

        // Preserve payload offset ordering (matches encode_safetensors insertion order).
        tensors.sort_by_key(|t| (t.data_offsets.0, t.data_offsets.1));

        for pair in tensors.windows(2) {
            let prev = &pair[0];
            let next = &pair[1];
            if prev.data_offsets.1 > next.data_offsets.0 {
                return Err(SafeTensorError::OverlappingOffsets(format!(
                    "'{}' [{}, {}] overlaps '{}' [{}, {}]",
                    prev.name,
                    prev.data_offsets.0,
                    prev.data_offsets.1,
                    next.name,
                    next.data_offsets.0,
                    next.data_offsets.1,
                )));
            }
        }

        Ok(Self { tensors, payload })
    }

    /// Returns metadata descriptors for all tensors in header order.
    pub fn tensors(&self) -> &[TensorInfo] {
        &self.tensors
    }

    /// Returns a zero-copy slice of the raw little-endian payload bytes for `name`.
    pub fn tensor_raw_bytes(&self, name: &str) -> Result<&'a [u8], SafeTensorError> {
        let info = self
            .tensors
            .iter()
            .find(|t| t.name == name)
            .ok_or_else(|| SafeTensorError::TensorNotFound(name.to_string()))?;
        Ok(&self.payload[info.data_offsets.0..info.data_offsets.1])
    }

    /// Decodes the named tensor into a row-major `Vec<f32>`.
    pub fn tensor_as_f32(&self, name: &str) -> Result<Vec<f32>, SafeTensorError> {
        let info = self
            .tensors
            .iter()
            .find(|t| t.name == name)
            .ok_or_else(|| SafeTensorError::TensorNotFound(name.to_string()))?;
        let raw = &self.payload[info.data_offsets.0..info.data_offsets.1];
        Ok(decode_raw_to_f32(raw, info.dtype))
    }
}

pub(crate) fn decode_raw_to_f32(raw: &[u8], dtype: TensorDType) -> Vec<f32> {
    let elem_count = raw.len() / dtype.byte_size();
    let mut out = Vec::with_capacity(elem_count);

    match dtype {
        TensorDType::F32 => {
            for chunk in raw.chunks_exact(4) {
                out.push(f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
            }
        }
        TensorDType::F16 => {
            for chunk in raw.chunks_exact(2) {
                out.push(f16_bits_to_f32(u16::from_le_bytes([chunk[0], chunk[1]])));
            }
        }
        TensorDType::BF16 => {
            for chunk in raw.chunks_exact(2) {
                out.push(bf16_bits_to_f32(u16::from_le_bytes([chunk[0], chunk[1]])));
            }
        }
    }
    out
}

fn parse_tensor_entry(
    name: &str,
    val: &Value,
    payload_len: usize,
) -> Result<TensorInfo, SafeTensorError> {
    if !val.is_object() {
        return Err(SafeTensorError::InvalidTensorSpec {
            name: name.to_string(),
            detail: "tensor entry must be a JSON object".into(),
        });
    }

    let dtype_str = val
        .get("dtype")
        .and_then(Value::as_str)
        .ok_or_else(|| SafeTensorError::InvalidTensorSpec {
            name: name.to_string(),
            detail: "missing or non-string 'dtype'".into(),
        })?;
    let dtype = TensorDType::from_str_name(dtype_str)?;

    let shape_arr = val
        .get("shape")
        .and_then(Value::as_array)
        .ok_or_else(|| SafeTensorError::InvalidTensorSpec {
            name: name.to_string(),
            detail: "missing or non-array 'shape'".into(),
        })?;
    let mut shape = Vec::with_capacity(shape_arr.len());
    for item in shape_arr {
        let dim = item
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .ok_or_else(|| SafeTensorError::InvalidTensorSpec {
                name: name.to_string(),
                detail: "shape dimensions must be non-negative integers".into(),
            })?;
        shape.push(dim);
    }

    let offsets_arr = val
        .get("data_offsets")
        .and_then(Value::as_array)
        .ok_or_else(|| SafeTensorError::InvalidTensorSpec {
            name: name.to_string(),
            detail: "missing or non-array 'data_offsets'".into(),
        })?;
    if offsets_arr.len() != 2 {
        return Err(SafeTensorError::InvalidTensorSpec {
            name: name.to_string(),
            detail: "'data_offsets' must have length 2".into(),
        });
    }
    let start = offsets_arr[0]
        .as_u64()
        .and_then(|n| usize::try_from(n).ok())
        .ok_or_else(|| SafeTensorError::InvalidTensorSpec {
            name: name.to_string(),
            detail: "data_offsets[0] must be a non-negative integer".into(),
        })?;
    let end = offsets_arr[1]
        .as_u64()
        .and_then(|n| usize::try_from(n).ok())
        .ok_or_else(|| SafeTensorError::InvalidTensorSpec {
            name: name.to_string(),
            detail: "data_offsets[1] must be a non-negative integer".into(),
        })?;

    if end < start || end > payload_len {
        return Err(SafeTensorError::InvalidOffsets {
            name: name.to_string(),
            start,
            end,
            payload_len,
        });
    }

    let numel = shape.iter().try_fold(1usize, |acc, &d| acc.checked_mul(d)).ok_or_else(|| {
        SafeTensorError::InvalidTensorSpec {
            name: name.to_string(),
            detail: "shape product overflows usize".into(),
        }
    })?;
    let expected_bytes = numel
        .checked_mul(dtype.byte_size())
        .ok_or_else(|| SafeTensorError::InvalidTensorSpec {
            name: name.to_string(),
            detail: "tensor byte size overflows usize".into(),
        })?;
    let found_bytes = end - start;
    if found_bytes != expected_bytes {
        return Err(SafeTensorError::ByteLengthMismatch {
            name: name.to_string(),
            expected: expected_bytes,
            found: found_bytes,
        });
    }

    Ok(TensorInfo {
        name: name.to_string(),
        dtype,
        shape,
        data_offsets: (start, end),
    })
}

/// Encodes tensors into a valid Hugging Face `.safetensors` archive with an 8-byte aligned JSON header.
///
/// # Panics
/// Panics if any tensor's raw byte length does not equal `product(shape) * dtype.byte_size()`.
pub fn encode_safetensors(tensors: &[(&str, TensorDType, &[usize], &[u8])]) -> Vec<u8> {
    let mut header_map = BTreeMap::new();
    let mut offset = 0usize;
    let mut payload_len = 0usize;

    for &(name, dtype, shape, raw) in tensors {
        let numel = shape
            .iter()
            .try_fold(1usize, |acc, &d| acc.checked_mul(d))
            .expect("tensor shape product overflows usize");
        let expected_bytes = numel
            .checked_mul(dtype.byte_size())
            .expect("tensor byte length overflows usize");
        assert_eq!(
            raw.len(),
            expected_bytes,
            "tensor '{name}' byte length mismatch: expected {expected_bytes}, got {}",
            raw.len()
        );

        let start = offset;
        let end = offset + raw.len();
        offset = end;
        payload_len += raw.len();

        header_map.insert(
            name,
            json!({
                "dtype": dtype.as_str(),
                "shape": shape,
                "data_offsets": [start, end],
            }),
        );
    }

    let mut header =
        serde_json::to_vec(&header_map).expect("SafeTensors JSON header serialization failed");

    // Pad JSON header with spaces so header length is a positive multiple of 8 bytes.
    let padded_header_len = ((header.len() + 7) & !7).max(8);
    header.resize(padded_header_len, b' ');

    let mut out = Vec::with_capacity(8 + padded_header_len + payload_len);
    out.extend_from_slice(&(padded_header_len as u64).to_le_bytes());
    out.extend_from_slice(&header);
    for &(_, _, _, raw) in tensors {
        out.extend_from_slice(raw);
    }
    out
}

/// Per-layer statistics from quantizing a 2D `.safetensors` weight tensor into `BitMat158`.
#[derive(Debug, Clone, PartialEq)]
pub struct QuantizedLayerStats {
    /// Tensor name.
    pub name: String,
    /// Tensor shape `[rows, cols]`.
    pub shape: Vec<usize>,
    /// Original weight dtype in the `.safetensors` file.
    pub source_dtype: TensorDType,
    /// Original byte footprint in the `.safetensors` payload.
    pub source_bytes: usize,
    /// Equivalent `f32` dense weight footprint in bytes.
    pub fp32_bytes: usize,
    /// Quantized `BitMat158` packed footprint in bytes (including scale(s)).
    pub t158_bytes: usize,
    /// Memory compression factor relative to `f32` (`fp32_bytes / t158_bytes`).
    pub ram_reduction_vs_fp32: f64,
    /// Cosine similarity between quantized forward output and `DenseMatF32::matmul` on a `batch = 4` probe.
    pub cosine_sim_tmac_vs_dense: f64,
    /// Mean absolute error between quantized forward output and `DenseMatF32::matmul` on the probe.
    pub mae: f64,
    /// Root mean squared error between quantized forward output and `DenseMatF32::matmul` on the probe.
    pub rmse: f64,
    /// Maximum absolute error between quantized forward output and `DenseMatF32::matmul` on the probe.
    pub max_abs_err: f64,
}

/// Model-wide summary produced by [`quantize_safetensors_to_ahsq`] and [`quantize_safetensors_to_t158`].
#[derive(Debug, Clone, PartialEq)]
pub struct QuantizedModelReport {
    /// Per-layer quantization and accuracy metrics.
    pub layers: Vec<QuantizedLayerStats>,
    /// Total original tensor payload bytes across all tensors in the archive.
    pub total_source_bytes: usize,
    /// Total equivalent `f32` bytes across quantized 2D layers.
    pub total_fp32_bytes: usize,
    /// Total quantized packed bytes (including scale(s)) across quantized 2D layers.
    pub total_t158_bytes: usize,
    /// Aggregate memory compression factor (`total_fp32_bytes / total_t158_bytes`), or `0.0` if empty.
    pub overall_ram_reduction_vs_fp32: f64,
    /// Minimum cosine similarity observed across quantized 2D layers (`None` if 0 layers quantized).
    pub min_cosine_sim: Option<f64>,
    /// Mean absolute error averaged across quantized 2D layers (`None` if 0 layers quantized).
    pub mae: Option<f64>,
    /// Root mean squared error averaged across quantized 2D layers (`None` if 0 layers quantized).
    pub rmse: Option<f64>,
    /// Worst-case maximum absolute error across quantized 2D layers (`None` if 0 layers quantized).
    pub max_abs_err: Option<f64>,
    /// Percentage of total source tensor bytes covered by 2D quantized layers (`0.0` if empty).
    pub quantized_coverage_pct: f64,
    /// Number of non-2D tensors preserved verbatim in the `.ahsq` archive.
    pub preserved_tensors: usize,
    /// Estimated peak live RAM working set in bytes during layer-by-layer streaming quantization.
    pub estimated_peak_ram_bytes: usize,
}

/// Quantizes every 2D tensor `[rows, cols]` in a `.safetensors` buffer into [`ahsare_matrix::BitMat158`]
/// using default per-tensor absmean scaling and validates output against `DenseMatF32` on a `batch = 4` probe.
pub fn quantize_safetensors_to_t158(bytes: &[u8]) -> Result<QuantizedModelReport, SafeTensorError> {
    quantize_safetensors_to_ahsq(bytes, QuantizeOptions::default()).map(|(_, report)| report)
}

/// Generates a realistic LLaMA/Qwen-style MLP `.safetensors` archive with mixed `F32`, `BF16`, and `F16` weights
/// plus a 1D `F32` layernorm weight tensor.
pub fn write_demo_safetensors(dim: usize, hidden: usize) -> Vec<u8> {
    let gate_f32 = DenseMatF32::deterministic_init(dim, hidden, 1001).data;
    let up_f32 = DenseMatF32::deterministic_init(dim, hidden, 2002).data;
    let down_f32 = DenseMatF32::deterministic_init(hidden, dim, 3003).data;
    let norm_f32: Vec<f32> = (0..dim)
        .map(|i| 0.75 + (i % 16) as f32 * 0.03125)
        .collect();

    let gate_bytes = encode_f32_le(&gate_f32);
    let up_bytes = encode_bf16_le(&up_f32);
    let down_bytes = encode_f16_le(&down_f32);
    let norm_bytes = encode_f32_le(&norm_f32);

    let shape_dh = [dim, hidden];
    let shape_hd = [hidden, dim];
    let shape_norm = [dim];

    encode_safetensors(&[
        (
            "model.layers.0.mlp.gate_proj.weight",
            TensorDType::F32,
            &shape_dh,
            &gate_bytes,
        ),
        (
            "model.layers.0.mlp.up_proj.weight",
            TensorDType::BF16,
            &shape_dh,
            &up_bytes,
        ),
        (
            "model.layers.0.mlp.down_proj.weight",
            TensorDType::F16,
            &shape_hd,
            &down_bytes,
        ),
        (
            "model.layers.0.post_attention_layernorm.weight",
            TensorDType::F32,
            &shape_norm,
            &norm_bytes,
        ),
    ])
}

pub(crate) fn encode_f32_le(values: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(values.len() * 4);
    for &v in values {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

pub(crate) fn encode_bf16_le(values: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(values.len() * 2);
    for &v in values {
        out.extend_from_slice(&f32_to_bf16_bits(v).to_le_bytes());
    }
    out
}

pub(crate) fn encode_f16_le(values: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(values.len() * 2);
    for &v in values {
        out.extend_from_slice(&f32_to_f16_bits(v).to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_encode_and_parse_mixed_dtypes() {
        let f32_vals = [1.5_f32, -2.25, 0.0, 3.75];
        let f16_vals = [0.5_f32, -1.0, 2.0, -0.25, 65504.0, 2.0_f32.powi(-20)];
        let bf16_vals = [100.0_f32, -0.125];

        let raw_f32 = encode_f32_le(&f32_vals);
        let raw_f16 = encode_f16_le(&f16_vals);
        let raw_bf16 = encode_bf16_le(&bf16_vals);

        let bytes = encode_safetensors(&[
            ("a.f32", TensorDType::F32, &[2, 2], &raw_f32),
            ("b.f16", TensorDType::F16, &[2, 3], &raw_f16),
            ("c.bf16", TensorDType::BF16, &[1, 2], &raw_bf16),
        ]);

        // Header length prefix must be 8-byte aligned.
        let header_len = u64::from_le_bytes(bytes[..8].try_into().unwrap());
        assert_eq!(header_len % 8, 0);

        let parsed = SafeTensorFile::parse(&bytes).expect("valid safetensors should parse");
        assert_eq!(parsed.tensors().len(), 3);
        assert_eq!(parsed.tensors()[0].dtype, TensorDType::F32);
        assert_eq!(parsed.tensors()[1].dtype, TensorDType::F16);
        assert_eq!(parsed.tensors()[2].dtype, TensorDType::BF16);

        assert_eq!(parsed.tensor_as_f32("a.f32").unwrap(), f32_vals);
        let dec_f16 = parsed.tensor_as_f32("b.f16").unwrap();
        for (got, expected) in dec_f16.iter().zip(f16_vals.iter()) {
            assert!((got - expected).abs() <= 1e-6);
        }
        assert_eq!(parsed.tensor_as_f32("c.bf16").unwrap(), bf16_vals);
        assert!(matches!(
            parsed.tensor_as_f32("missing"),
            Err(SafeTensorError::TensorNotFound(_))
        ));
    }

    #[test]
    fn parses_header_with_metadata_and_rejects_corrupted_headers() {
        // Metadata + valid tensor
        let header = r#"{"__metadata__":{"format":"pt"},"w":{"dtype":"F32","shape":[1,2],"data_offsets":[0,8]}}"#;
        let mut buf = Vec::new();
        buf.extend_from_slice(&(header.len() as u64).to_le_bytes());
        buf.extend_from_slice(header.as_bytes());
        buf.extend_from_slice(&encode_f32_le(&[42.0, -7.0]));
        let parsed = SafeTensorFile::parse(&buf).unwrap();
        assert_eq!(parsed.tensors().len(), 1);
        assert_eq!(parsed.tensor_as_f32("w").unwrap(), vec![42.0, -7.0]);

        // Truncated < 8 bytes
        assert_eq!(
            SafeTensorFile::parse(&[1, 2, 3]).unwrap_err(),
            SafeTensorError::TruncatedHeader
        );

        // Zero header_len
        assert_eq!(
            SafeTensorFile::parse(&0u64.to_le_bytes()).unwrap_err(),
            SafeTensorError::InvalidHeaderLength(0)
        );

        // Exceeds 64 MiB limit
        assert_eq!(
            SafeTensorFile::parse(&(MAX_HEADER_LEN + 1).to_le_bytes()).unwrap_err(),
            SafeTensorError::InvalidHeaderLength(MAX_HEADER_LEN + 1)
        );

        // Truncated header payload
        let mut trunc = Vec::new();
        trunc.extend_from_slice(&32u64.to_le_bytes());
        trunc.extend_from_slice(b"{\"a\":1}");
        assert_eq!(
            SafeTensorFile::parse(&trunc).unwrap_err(),
            SafeTensorError::TruncatedHeader
        );

        // Invalid UTF-8
        let mut bad_utf8 = Vec::new();
        bad_utf8.extend_from_slice(&4u64.to_le_bytes());
        bad_utf8.extend_from_slice(&[0xFF, 0xFE, 0xFD, 0xFC]);
        assert_eq!(
            SafeTensorFile::parse(&bad_utf8).unwrap_err(),
            SafeTensorError::InvalidUtf8
        );

        // Unsupported dtype
        let bad_dtype = r#"{"w":{"dtype":"I64","shape":[1],"data_offsets":[0,8]}}"#;
        let mut bad_dtype_buf = Vec::new();
        bad_dtype_buf.extend_from_slice(&(bad_dtype.len() as u64).to_le_bytes());
        bad_dtype_buf.extend_from_slice(bad_dtype.as_bytes());
        bad_dtype_buf.extend_from_slice(&[0u8; 8]);
        assert_eq!(
            SafeTensorFile::parse(&bad_dtype_buf).unwrap_err(),
            SafeTensorError::UnsupportedDType("I64".into())
        );

        // Out-of-bounds offsets
        let bad_off = r#"{"w":{"dtype":"F32","shape":[2],"data_offsets":[0,8]}}"#;
        let mut bad_off_buf = Vec::new();
        bad_off_buf.extend_from_slice(&(bad_off.len() as u64).to_le_bytes());
        bad_off_buf.extend_from_slice(bad_off.as_bytes());
        bad_off_buf.extend_from_slice(&[0u8; 4]);
        assert!(matches!(
            SafeTensorFile::parse(&bad_off_buf).unwrap_err(),
            SafeTensorError::InvalidOffsets { .. }
        ));

        // Reversed offsets (end < start)
        let rev_off = r#"{"w":{"dtype":"F32","shape":[1],"data_offsets":[4,0]}}"#;
        let mut rev_off_buf = Vec::new();
        rev_off_buf.extend_from_slice(&(rev_off.len() as u64).to_le_bytes());
        rev_off_buf.extend_from_slice(rev_off.as_bytes());
        rev_off_buf.extend_from_slice(&[0u8; 8]);
        assert!(matches!(
            SafeTensorFile::parse(&rev_off_buf).unwrap_err(),
            SafeTensorError::InvalidOffsets { .. }
        ));

        // Byte-length mismatch vs shape * dtype_size
        let len_mis = r#"{"w":{"dtype":"F32","shape":[2,2],"data_offsets":[0,8]}}"#;
        let mut len_mis_buf = Vec::new();
        len_mis_buf.extend_from_slice(&(len_mis.len() as u64).to_le_bytes());
        len_mis_buf.extend_from_slice(len_mis.as_bytes());
        len_mis_buf.extend_from_slice(&[0u8; 8]);
        assert_eq!(
            SafeTensorFile::parse(&len_mis_buf).unwrap_err(),
            SafeTensorError::ByteLengthMismatch {
                name: "w".into(),
                expected: 16,
                found: 8,
            }
        );
    }

    #[test]
    fn quantize_demo_safetensors_achieves_16x_ram_reduction_and_high_cosine() {
        let bytes = write_demo_safetensors(128, 256);
        let report = quantize_safetensors_to_t158(&bytes).expect("demo quantization should succeed");

        assert_eq!(report.layers.len(), 3);
        assert_eq!(
            report.layers[0].name,
            "model.layers.0.mlp.gate_proj.weight"
        );
        assert_eq!(report.layers[0].source_dtype, TensorDType::F32);
        assert_eq!(report.layers[1].source_dtype, TensorDType::BF16);
        assert_eq!(report.layers[2].source_dtype, TensorDType::F16);

        assert!(
            report.overall_ram_reduction_vs_fp32 >= 15.9,
            "expected >= 15.9x RAM reduction, got {:.4}",
            report.overall_ram_reduction_vs_fp32
        );
        let min_cos = report.min_cosine_sim.expect("expected quantized layers");
        assert!(
            min_cos >= 0.70,
            "expected min_cosine_sim >= 0.70 on random FFN weights, got {:.6}",
            min_cos
        );
        assert_eq!(report.preserved_tensors, 1);
        assert!(report.quantized_coverage_pct > 99.0 && report.quantized_coverage_pct < 100.0);
        assert!(report.mae.is_some() && report.rmse.is_some() && report.max_abs_err.is_some());
        assert!(report.estimated_peak_ram_bytes > bytes.len());
    }

    #[test]
    fn quantize_bitnet_ternary_clustered_f16_weights_exceeds_099_cosine() {
        let rows = 128;
        let cols = 256;
        let scale = 0.25_f32;
        let mut weights = Vec::with_capacity(rows * cols);
        let mut state = 0xDEAD_BEEF_CAFE_BABEu64;
        for _ in 0..(rows * cols) {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let ternary = match (state >> 62) % 3 {
                0 => -1.0_f32,
                1 => 0.0_f32,
                _ => 1.0_f32,
            };
            weights.push(ternary * scale);
        }

        let raw_f16 = encode_f16_le(&weights);
        let shape = [rows, cols];
        let safetensors = encode_safetensors(&[(
            "bitnet.layer0.weight",
            TensorDType::F16,
            &shape,
            &raw_f16,
        )]);

        let report = quantize_safetensors_to_t158(&safetensors).unwrap();
        assert_eq!(report.layers.len(), 1);
        let min_cos = report.min_cosine_sim.expect("expected quantized layer");
        assert!(
            min_cos >= 0.99,
            "expected >= 0.99 cosine on ternary-clustered F16 weights, got {:.6}",
            min_cos
        );
    }

    #[test]
    fn rejects_invalid_json_headers_and_roundtrips_escaped_names() {
        // Malformed JSON
        let bad_json = b"{not valid json";
        let mut buf = Vec::new();
        buf.extend_from_slice(&(bad_json.len() as u64).to_le_bytes());
        buf.extend_from_slice(bad_json);
        assert!(matches!(
            SafeTensorFile::parse(&buf).unwrap_err(),
            SafeTensorError::InvalidJson(_)
        ));

        // Non-object __metadata__
        let bad_meta = br#"{"__metadata__":"invalid"}"#;
        let mut meta_buf = Vec::new();
        meta_buf.extend_from_slice(&(bad_meta.len() as u64).to_le_bytes());
        meta_buf.extend_from_slice(bad_meta);
        assert!(matches!(
            SafeTensorFile::parse(&meta_buf).unwrap_err(),
            SafeTensorError::InvalidJson(_)
        ));

        // Escaped special characters in tensor name
        let raw = encode_f32_le(&[1.0, -2.0]);
        let special_name = "layer.\"0\"\n\\weight";
        let encoded = encode_safetensors(&[(special_name, TensorDType::F32, &[2], &raw)]);
        let parsed = SafeTensorFile::parse(&encoded).unwrap();
        assert_eq!(parsed.tensors()[0].name, special_name);
        assert_eq!(parsed.tensor_as_f32(special_name).unwrap(), vec![1.0, -2.0]);
    }

    #[test]
    fn rejects_overlapping_payload_offsets() {
        // Partial overlap: [0, 8] and [4, 12]
        let header = r#"{"a":{"dtype":"F32","shape":[2],"data_offsets":[0,8]},"b":{"dtype":"F32","shape":[2],"data_offsets":[4,12]}}"#;
        let mut buf = Vec::new();
        buf.extend_from_slice(&(header.len() as u64).to_le_bytes());
        buf.extend_from_slice(header.as_bytes());
        buf.extend_from_slice(&[0u8; 12]);
        assert!(matches!(
            SafeTensorFile::parse(&buf).unwrap_err(),
            SafeTensorError::OverlappingOffsets(_)
        ));

        // Identical non-empty range: [0, 8] and [0, 8]
        let header_dup = r#"{"a":{"dtype":"F32","shape":[2],"data_offsets":[0,8]},"b":{"dtype":"F32","shape":[2],"data_offsets":[0,8]}}"#;
        let mut dup_buf = Vec::new();
        dup_buf.extend_from_slice(&(header_dup.len() as u64).to_le_bytes());
        dup_buf.extend_from_slice(header_dup.as_bytes());
        dup_buf.extend_from_slice(&[0u8; 8]);
        assert!(matches!(
            SafeTensorFile::parse(&dup_buf).unwrap_err(),
            SafeTensorError::OverlappingOffsets(_)
        ));
    }

    #[test]
    fn empty_2d_layers_with_1d_tensors_reports_none_and_zero_coverage() {
        let norm1 = encode_f32_le(&[1.0, 2.0, 3.0, 4.0]);
        let norm2 = encode_bf16_le(&[0.5, -0.5]);
        let bytes = encode_safetensors(&[
            ("model.norm.weight", TensorDType::F32, &[4], &norm1),
            ("model.bias", TensorDType::BF16, &[2], &norm2),
        ]);

        let (ahsq_bytes, report) =
            quantize_safetensors_to_ahsq(&bytes, QuantizeOptions::default()).unwrap();
        assert!(report.layers.is_empty());
        assert_eq!(report.min_cosine_sim, None);
        assert_eq!(report.mae, None);
        assert_eq!(report.rmse, None);
        assert_eq!(report.max_abs_err, None);
        assert_eq!(report.overall_ram_reduction_vs_fp32, 0.0);
        assert_eq!(report.quantized_coverage_pct, 0.0);
        assert_eq!(report.preserved_tensors, 2);
        assert_eq!(report.estimated_peak_ram_bytes, bytes.len());

        let model = AhsqModel::load(&ahsq_bytes).unwrap();
        assert!(model.quantized_layers().is_empty());
        assert_eq!(model.preserved_tensors().len(), 2);
    }

    #[test]
    fn ahsq_roundtrip_tamper_detection_preserved_tensors_and_forward_linear() {
        let demo = write_demo_safetensors(128, 256);
        let orig_file = SafeTensorFile::parse(&demo).unwrap();
        let expected_norm_bytes = orig_file
            .tensor_raw_bytes("model.layers.0.post_attention_layernorm.weight")
            .unwrap()
            .to_vec();

        let (ahsq_bytes, report) =
            quantize_safetensors_to_ahsq(&demo, QuantizeOptions::default()).unwrap();
        assert_eq!(&ahsq_bytes[..8], AHSQ_MAGIC);
        assert_eq!(report.layers.len(), 3);
        assert_eq!(report.preserved_tensors, 1);

        // Tampering with payload bytes must fail checksum verification.
        let mut tampered = ahsq_bytes.clone();
        let last = tampered.len() - 1;
        tampered[last] ^= 0x01;
        assert!(matches!(
            AhsqModel::load(&tampered).unwrap_err(),
            SafeTensorError::AhsqChecksumMismatch { .. }
        ));

        // Tampering with magic must fail format validation.
        let mut bad_magic = ahsq_bytes.clone();
        bad_magic[0] = b'X';
        assert!(matches!(
            AhsqModel::load(&bad_magic).unwrap_err(),
            SafeTensorError::InvalidAhsqFormat(_)
        ));

        let model = AhsqModel::load(&ahsq_bytes).unwrap();
        assert_eq!(model.quantized_layers().len(), 3);
        assert_eq!(model.preserved_tensors().len(), 1);
        let preserved = &model.preserved_tensors()[0];
        assert_eq!(
            preserved.name,
            "model.layers.0.post_attention_layernorm.weight"
        );
        assert_eq!(preserved.dtype, TensorDType::F32);
        assert_eq!(preserved.shape, vec![128]);
        assert_eq!(preserved.raw_bytes, expected_norm_bytes);

        let summary = model.inspect_summary();
        assert!(summary.contains("model.layers.0.mlp.gate_proj.weight"));
        assert!(summary.contains("model.layers.0.post_attention_layernorm.weight"));

        // Verify forward_linear matches BitMat158::matmul_tmac_simd bit-for-bit.
        let layer_name = "model.layers.0.mlp.gate_proj.weight";
        let x = DenseMatF32::deterministic_init(2, 128, 7777).data;
        let out = model.forward_linear(layer_name, &x, 2).unwrap();
        let q_layer = &model.quantized_layers()[0];
        let bm = ahsare_matrix::BitMat158 {
            rows: q_layer.rows,
            cols: q_layer.cols,
            scale: q_layer.scales[0],
            packed: q_layer.packed.clone(),
        };
        let mut expected_out = vec![0.0_f32; 2 * 256];
        bm.matmul_tmac_simd(&x, 2, &mut expected_out).unwrap();
        assert_eq!(out, expected_out);

        assert!(matches!(
            model.forward_linear("nonexistent.weight", &x, 2).unwrap_err(),
            SafeTensorError::TensorNotFound(_)
        ));
    }

    #[test]
    fn groupwise_quantization_beats_or_matches_per_tensor_and_validates_options() {
        let demo = write_demo_safetensors(128, 256);

        // group_size == Some(0) must be rejected.
        assert!(matches!(
            quantize_safetensors_to_ahsq(&demo, QuantizeOptions::with_group_size(Some(0)))
                .unwrap_err(),
            SafeTensorError::InvalidQuantizeOption(_)
        ));

        // Realistic weight matrix with heterogeneous group scales (e.g. outlier channels / varying row norms).
        let rows = 128usize;
        let cols = 256usize;
        let base = DenseMatF32::deterministic_init(rows, cols, 4242).data;
        let scaled_weights: Vec<f32> = base
            .iter()
            .enumerate()
            .map(|(i, &w)| {
                let grp = i / 64;
                let grp_scale = if grp % 8 == 0 { 8.0_f32 } else { 0.25_f32 };
                w * grp_scale
            })
            .collect();
        let raw_scaled = encode_f32_le(&scaled_weights);
        let shape = [rows, cols];
        let multi_scale_st = encode_safetensors(&[(
            "model.layers.0.attn.q_proj.weight",
            TensorDType::F32,
            &shape,
            &raw_scaled,
        )]);

        let (_, per_tensor) =
            quantize_safetensors_to_ahsq(&multi_scale_st, QuantizeOptions::default()).unwrap();
        let (grouped_bytes, grouped) = quantize_safetensors_to_ahsq(
            &multi_scale_st,
            QuantizeOptions::with_group_size(Some(64)),
        )
        .unwrap();

        let cos_pt = per_tensor.min_cosine_sim.unwrap();
        let cos_grp = grouped.min_cosine_sim.unwrap();
        assert!(
            cos_grp >= cos_pt,
            "expected group_size=64 min_cosine_sim ({cos_grp:.6}) >= per-tensor ({cos_pt:.6})"
        );

        let rmse_pt = per_tensor.rmse.unwrap();
        let rmse_grp = grouped.rmse.unwrap();
        assert!(
            rmse_grp < rmse_pt,
            "expected group_size=64 rmse ({rmse_grp:.6}) < per-tensor ({rmse_pt:.6})"
        );

        let model = AhsqModel::load(&grouped_bytes).unwrap();
        assert_eq!(model.quantized_layers()[0].group_size, Some(64));
        assert_eq!(
            model.quantized_layers()[0].scales.len(),
            (rows * cols).div_ceil(64)
        );
        let x = DenseMatF32::deterministic_init(3, rows, 9999).data;
        let out = model
            .forward_linear("model.layers.0.attn.q_proj.weight", &x, 3)
            .unwrap();
        assert_eq!(out.len(), 3 * cols);

        // Also verify group_size=64 works end-to-end on demo weights.
        let (demo_grp_bytes, demo_grp_report) =
            quantize_safetensors_to_ahsq(&demo, QuantizeOptions::with_group_size(Some(64)))
                .unwrap();
        assert!(demo_grp_report.min_cosine_sim.unwrap() >= 0.90);
        let demo_grp_model = AhsqModel::load(&demo_grp_bytes).unwrap();
        assert_eq!(demo_grp_model.preserved_tensors().len(), 1);
    }

    #[test]
    fn deterministic_binary_fuzz_safetensors_and_ahsq_never_panic() {
        let base_st = write_demo_safetensors(16, 32);
        let (base_ahsq, _) =
            quantize_safetensors_to_ahsq(&base_st, QuantizeOptions::default()).unwrap();

        let mut state = 0x5EED_F00D_CAFE_1234u64;
        let mut next_u64 = || {
            state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = state;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^ (z >> 31)
        };

        for iter in 0..150usize {
            let mut st_mut = base_st.clone();
            let mut ahsq_mut = base_ahsq.clone();

            match iter % 5 {
                0 => {
                    // Truncate at random offset.
                    let st_len = (next_u64() as usize) % (st_mut.len() + 1);
                    st_mut.truncate(st_len);
                    let ahsq_len = (next_u64() as usize) % (ahsq_mut.len() + 1);
                    ahsq_mut.truncate(ahsq_len);
                }
                1 => {
                    // Mutate 1..8 random bytes across header/manifest/payload.
                    let flips = 1 + (next_u64() as usize % 8);
                    for _ in 0..flips {
                        if !st_mut.is_empty() {
                            let idx = (next_u64() as usize) % st_mut.len();
                            st_mut[idx] ^= (next_u64() as u8).max(1);
                        }
                        if !ahsq_mut.is_empty() {
                            let idx = (next_u64() as usize) % ahsq_mut.len();
                            ahsq_mut[idx] ^= (next_u64() as u8).max(1);
                        }
                    }
                }
                2 => {
                    // Corrupt length prefixes.
                    let fake_len = next_u64();
                    if st_mut.len() >= 8 {
                        st_mut[..8].copy_from_slice(&fake_len.to_le_bytes());
                    }
                    if ahsq_mut.len() >= 16 {
                        ahsq_mut[8..16].copy_from_slice(&fake_len.to_le_bytes());
                    }
                }
                3 => {
                    // Pure pseudo-random garbage buffer.
                    let len = (next_u64() as usize) % 512;
                    st_mut = (0..len).map(|_| next_u64() as u8).collect();
                    ahsq_mut = (0..len).map(|_| next_u64() as u8).collect();
                }
                _ => {
                    // Corrupt JSON bytes in header/manifest region specifically.
                    if st_mut.len() > 24 {
                        let idx = 8 + ((next_u64() as usize) % 16);
                        st_mut[idx] = b'{';
                    }
                    if ahsq_mut.len() > 32 {
                        let idx = 16 + ((next_u64() as usize) % 16);
                        ahsq_mut[idx] = b'[';
                    }
                }
            }

            let _ = SafeTensorFile::parse(&st_mut);
            let _ = AhsqModel::load(&ahsq_mut);
        }
    }
}
