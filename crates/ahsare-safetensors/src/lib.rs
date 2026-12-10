//! Phase 4 Hugging Face `.safetensors` Reader, Writer & 1.58-Bit Quantizer for Ahsare v3.0.0.

pub mod float_conv;

use std::collections::BTreeMap;

use ahsare_matrix::{BitMat158, DenseMatF32, MatrixError};
use serde_json::{json, Value};
use thiserror::Error;

pub use float_conv::{
    bf16_bits_to_f32, f16_bits_to_f32, f32_to_bf16_bits, f32_to_f16_bits,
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

        Ok(Self { tensors, payload })
    }

    /// Returns metadata descriptors for all tensors in header order.
    pub fn tensors(&self) -> &[TensorInfo] {
        &self.tensors
    }

    /// Decodes the named tensor into a row-major `Vec<f32>`.
    pub fn tensor_as_f32(&self, name: &str) -> Result<Vec<f32>, SafeTensorError> {
        let info = self
            .tensors
            .iter()
            .find(|t| t.name == name)
            .ok_or_else(|| SafeTensorError::TensorNotFound(name.to_string()))?;
        let raw = &self.payload[info.data_offsets.0..info.data_offsets.1];
        let elem_count = raw.len() / info.dtype.byte_size();
        let mut out = Vec::with_capacity(elem_count);

        match info.dtype {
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
        Ok(out)
    }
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
    /// Quantized `BitMat158` packed footprint in bytes.
    pub t158_bytes: usize,
    /// Memory compression factor relative to `f32` (`fp32_bytes / t158_bytes`).
    pub ram_reduction_vs_fp32: f64,
    /// Cosine similarity between `BitMat158::matmul_tmac_simd` and `DenseMatF32::matmul` on a `batch = 4` probe.
    pub cosine_sim_tmac_vs_dense: f64,
}

/// Model-wide summary produced by [`quantize_safetensors_to_t158`].
#[derive(Debug, Clone, PartialEq)]
pub struct QuantizedModelReport {
    /// Per-layer quantization and cosine similarity metrics.
    pub layers: Vec<QuantizedLayerStats>,
    /// Total original tensor payload bytes across quantized 2D layers.
    pub total_source_bytes: usize,
    /// Total equivalent `f32` bytes across quantized 2D layers.
    pub total_fp32_bytes: usize,
    /// Total `BitMat158` packed bytes across quantized 2D layers.
    pub total_t158_bytes: usize,
    /// Aggregate memory compression factor (`total_fp32_bytes / total_t158_bytes`).
    pub overall_ram_reduction_vs_fp32: f64,
    /// Minimum cosine similarity observed across all quantized 2D layers.
    pub min_cosine_sim: f64,
}

/// Quantizes every 2D tensor `[rows, cols]` in a `.safetensors` buffer into [`BitMat158`]
/// and validates T-MAC SIMD output against `DenseMatF32` using a deterministic `batch = 4` probe.
pub fn quantize_safetensors_to_t158(bytes: &[u8]) -> Result<QuantizedModelReport, SafeTensorError> {
    let file = SafeTensorFile::parse(bytes)?;
    let mut layers = Vec::new();
    let mut total_source_bytes = 0usize;
    let mut total_fp32_bytes = 0usize;
    let mut total_t158_bytes = 0usize;
    let mut min_cosine_sim = f64::INFINITY;

    const VAL_BATCH: usize = 4;

    for (idx, info) in file.tensors().iter().enumerate() {
        if info.shape.len() != 2 {
            continue;
        }
        let rows = info.shape[0];
        let cols = info.shape[1];
        let f32_weights = file.tensor_as_f32(&info.name)?;
        let dense = DenseMatF32::new(rows, cols, f32_weights)?;
        let bitmat = BitMat158::from_f32_absmean(&dense.data, rows, cols)?;

        let x = DenseMatF32::deterministic_init(
            VAL_BATCH,
            rows,
            0x5A17_0001u64.wrapping_add(idx as u64),
        )
        .data;
        let mut y_dense = vec![0.0_f32; VAL_BATCH * cols];
        let mut y_tmac = vec![0.0_f32; VAL_BATCH * cols];
        dense.matmul(&x, VAL_BATCH, &mut y_dense)?;
        bitmat.matmul_tmac_simd(&x, VAL_BATCH, &mut y_tmac)?;

        let cosine_sim_tmac_vs_dense = cosine_similarity(&y_dense, &y_tmac);
        let source_bytes = info.data_offsets.1 - info.data_offsets.0;
        let fp32_bytes = dense.memory_bytes();
        let t158_bytes = bitmat.memory_bytes();
        let ram_reduction_vs_fp32 = if t158_bytes == 0 {
            0.0
        } else {
            fp32_bytes as f64 / t158_bytes as f64
        };

        total_source_bytes += source_bytes;
        total_fp32_bytes += fp32_bytes;
        total_t158_bytes += t158_bytes;
        if cosine_sim_tmac_vs_dense < min_cosine_sim {
            min_cosine_sim = cosine_sim_tmac_vs_dense;
        }

        layers.push(QuantizedLayerStats {
            name: info.name.clone(),
            shape: info.shape.clone(),
            source_dtype: info.dtype,
            source_bytes,
            fp32_bytes,
            t158_bytes,
            ram_reduction_vs_fp32,
            cosine_sim_tmac_vs_dense,
        });
    }

    if layers.is_empty() {
        min_cosine_sim = 1.0;
    }

    let overall_ram_reduction_vs_fp32 = if total_t158_bytes == 0 {
        0.0
    } else {
        total_fp32_bytes as f64 / total_t158_bytes as f64
    };

    Ok(QuantizedModelReport {
        layers,
        total_source_bytes,
        total_fp32_bytes,
        total_t158_bytes,
        overall_ram_reduction_vs_fp32,
        min_cosine_sim,
    })
}

/// Generates a realistic LLaMA/Qwen-style MLP `.safetensors` archive with mixed `F32`, `BF16`, and `F16` weights.
pub fn write_demo_safetensors(dim: usize, hidden: usize) -> Vec<u8> {
    let gate_f32 = DenseMatF32::deterministic_init(dim, hidden, 1001).data;
    let up_f32 = DenseMatF32::deterministic_init(dim, hidden, 2002).data;
    let down_f32 = DenseMatF32::deterministic_init(hidden, dim, 3003).data;

    let gate_bytes = encode_f32_le(&gate_f32);
    let up_bytes = encode_bf16_le(&up_f32);
    let down_bytes = encode_f16_le(&down_f32);

    let shape_dh = [dim, hidden];
    let shape_hd = [hidden, dim];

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
    ])
}

fn encode_f32_le(values: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(values.len() * 4);
    for &v in values {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

fn encode_bf16_le(values: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(values.len() * 2);
    for &v in values {
        out.extend_from_slice(&f32_to_bf16_bits(v).to_le_bytes());
    }
    out
}

fn encode_f16_le(values: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(values.len() * 2);
    for &v in values {
        out.extend_from_slice(&f32_to_f16_bits(v).to_le_bytes());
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
        assert!(
            report.min_cosine_sim >= 0.70,
            "expected min_cosine_sim >= 0.70 on random FFN weights, got {:.6}",
            report.min_cosine_sim
        );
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
        assert!(
            report.min_cosine_sim >= 0.99,
            "expected >= 0.99 cosine on ternary-clustered F16 weights, got {:.6}",
            report.min_cosine_sim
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
}
