//! Hugging Face `.safetensors` reader and writer, 1.58-bit quantizer and `.ahsq` container.

pub mod ahsq;
pub mod float_conv;
pub mod hf;
pub mod intq;
mod json_keys;
pub mod sharded;
pub mod tokenizer;
pub mod transformer;

use std::collections::BTreeMap;

use ahsare_matrix::{DenseMatF32, MatrixError};
use serde_json::{json, Value};
use thiserror::Error;

pub use ahsq::{
    quantize_safetensors_to_ahsq, AhsqModel, AhsqModelConfig, AhsqPreservedTensor,
    AhsqQuantizedLayer, FileImage, QuantizeOptions, SharedBytes, AHSQ_MAGIC, INT8_SCALE_SUFFIX,
};
pub use float_conv::{bf16_bits_to_f32, f16_bits_to_f32, f32_to_bf16_bits, f32_to_f16_bits};
pub use hf::{
    hf_dir_to_safetensors, is_hf_checkpoint_dir, quantize_hf_dir, write_demo_hf_checkpoint_dir,
    HfLlamaConfig,
};
pub use intq::{GroupIntMat, WeightBits};
pub use sharded::{quantize_sharded_safetensors_dir, write_demo_sharded_safetensors_dir};
pub use tokenizer::{Tokenizer, TokenizerError};
pub use transformer::{
    evaluate_fp32_vs_ahsq, write_demo_transformer_safetensors, GenerationResult,
    InferenceEvalReport, Int8Mat, KvCache, KvPrecision, LinearWeight, TransformerConfig,
    TransformerRunner,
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
    /// A JSON object repeats a key (duplicate tensor name, duplicate field, duplicate shard mapping).
    #[error("duplicate key '{key}' in {context}")]
    DuplicateKey {
        /// Location of the object that repeats the key.
        context: String,
        /// The repeated key.
        key: String,
    },
    /// The tensor byte layout is not the contiguous, hole-free layout required by the
    /// safetensors specification.
    #[error("invalid safetensors layout: {0}")]
    InvalidLayout(String),
    /// A non-floating-point tensor (`BOOL`/integer dtype) was decoded as `f32` or offered for quantization.
    #[error(
        "tensor '{name}' has non-float dtype {dtype}: it cannot be decoded as f32 or quantized"
    )]
    NonFloatTensor {
        /// Tensor name (empty when the caller only had raw bytes).
        name: String,
        /// Canonical dtype string of the tensor.
        dtype: String,
    },
    /// A weight matrix contains `NaN` or infinite values and cannot be quantized.
    #[error("tensor '{name}' contains a non-finite weight at element {index}")]
    NonFiniteWeight {
        /// Tensor name.
        name: String,
        /// Row-major element index of the first non-finite value.
        index: usize,
    },
}

/// Hugging Face `.safetensors` element data types (every dtype defined by the specification).
///
/// Only [`TensorDType::F16`], [`TensorDType::BF16`], [`TensorDType::F32`] and [`TensorDType::F64`]
/// can be decoded to `f32` or quantized; the remaining dtypes are parsed and carried verbatim.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TensorDType {
    /// IEEE-754 32-bit float (`"F32"`).
    F32,
    /// IEEE-754 16-bit half float (`"F16"`).
    F16,
    /// Brain floating-point 16-bit (`"BF16"`).
    BF16,
    /// IEEE-754 64-bit float (`"F64"`).
    F64,
    /// Boolean stored as one byte (`"BOOL"`).
    Bool,
    /// Unsigned 8-bit integer (`"U8"`).
    U8,
    /// Signed 8-bit integer (`"I8"`).
    I8,
    /// Unsigned 16-bit integer (`"U16"`).
    U16,
    /// Signed 16-bit integer (`"I16"`).
    I16,
    /// Unsigned 32-bit integer (`"U32"`).
    U32,
    /// Signed 32-bit integer (`"I32"`).
    I32,
    /// Unsigned 64-bit integer (`"U64"`).
    U64,
    /// Signed 64-bit integer (`"I64"`).
    I64,
}

impl TensorDType {
    /// Every dtype defined by the safetensors specification.
    pub const ALL: [TensorDType; 13] = [
        Self::Bool,
        Self::U8,
        Self::I8,
        Self::I16,
        Self::U16,
        Self::I32,
        Self::U32,
        Self::I64,
        Self::U64,
        Self::F16,
        Self::BF16,
        Self::F32,
        Self::F64,
    ];

    /// Size of a single element in bytes.
    #[inline]
    pub const fn byte_size(self) -> usize {
        match self {
            Self::Bool | Self::U8 | Self::I8 => 1,
            Self::F16 | Self::BF16 | Self::U16 | Self::I16 => 2,
            Self::F32 | Self::U32 | Self::I32 => 4,
            Self::F64 | Self::U64 | Self::I64 => 8,
        }
    }

    /// Returns `true` for the floating-point dtypes (`F16`, `BF16`, `F32`, `F64`).
    #[inline]
    pub const fn is_float(self) -> bool {
        matches!(self, Self::F16 | Self::BF16 | Self::F32 | Self::F64)
    }

    /// Canonical Hugging Face SafeTensors dtype string.
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Bool => "BOOL",
            Self::U8 => "U8",
            Self::I8 => "I8",
            Self::I16 => "I16",
            Self::U16 => "U16",
            Self::I32 => "I32",
            Self::U32 => "U32",
            Self::I64 => "I64",
            Self::U64 => "U64",
            Self::F16 => "F16",
            Self::BF16 => "BF16",
            Self::F32 => "F32",
            Self::F64 => "F64",
        }
    }

    /// Parses a SafeTensors dtype string (`"BOOL"`, `"U8"`, ..., `"F32"`, `"F64"`).
    pub fn from_str_name(s: &str) -> Result<Self, SafeTensorError> {
        Self::ALL
            .iter()
            .copied()
            .find(|d| d.as_str() == s)
            .ok_or_else(|| SafeTensorError::UnsupportedDType(s.to_string()))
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
    metadata: BTreeMap<String, String>,
}

impl<'a> SafeTensorFile<'a> {
    /// Parses and strictly validates a `.safetensors` binary buffer.
    ///
    /// Beyond JSON well-formedness this enforces the safetensors layout rules: no duplicate
    /// keys, `__metadata__` is a string-to-string object, tensor entries carry exactly
    /// `dtype`/`shape`/`data_offsets`, every byte length equals `product(shape) * dtype size`
    /// (checked arithmetic), and the tensors tile the data buffer contiguously with no
    /// overlap, hole or trailing unused byte.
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
        let entries = root.as_object().ok_or_else(|| {
            SafeTensorError::InvalidJson("header root must be a JSON object".into())
        })?;
        if let Some(dup) = json_keys::find_duplicate_key(header_bytes) {
            return Err(SafeTensorError::DuplicateKey {
                context: dup.context,
                key: dup.key,
            });
        }

        let mut tensors = Vec::with_capacity(entries.len());
        let mut metadata = BTreeMap::new();

        for (name, val) in entries {
            if name == "__metadata__" {
                validate_metadata(val)?;
                if let Some(map) = val.as_object() {
                    for (k, v) in map {
                        if let Some(text) = v.as_str() {
                            metadata.insert(k.clone(), text.to_string());
                        }
                    }
                }
                continue;
            }

            let info = parse_tensor_entry(name, val, payload.len())?;
            tensors.push(info);
        }

        // Tensors are ordered by payload offset (matches encode_safetensors insertion order).
        tensors.sort_by_key(|t| (t.data_offsets.0, t.data_offsets.1));

        // The sorted tensors must tile the payload exactly: no overlap, no hole, no trailing bytes.
        let mut expected_start = 0usize;
        let mut prev: Option<&TensorInfo> = None;
        for t in &tensors {
            let (start, end) = t.data_offsets;
            if start < expected_start {
                let p = prev.unwrap_or(t);
                return Err(SafeTensorError::OverlappingOffsets(format!(
                    "'{}' [{}, {}] overlaps '{}' [{}, {}]",
                    p.name, p.data_offsets.0, p.data_offsets.1, t.name, start, end,
                )));
            }
            if start > expected_start {
                return Err(SafeTensorError::InvalidLayout(format!(
                    "hole of {} bytes in the data buffer before '{}' (expected offset {}, found {})",
                    start - expected_start,
                    t.name,
                    expected_start,
                    start,
                )));
            }
            expected_start = end;
            prev = Some(t);
        }
        if expected_start != payload.len() {
            return Err(SafeTensorError::InvalidLayout(format!(
                "{} trailing bytes in the data buffer are not covered by any tensor (tensors end at {}, buffer holds {})",
                payload.len() - expected_start,
                expected_start,
                payload.len(),
            )));
        }

        Ok(Self {
            tensors,
            payload,
            metadata,
        })
    }

    /// Returns the string-to-string `__metadata__` entries of the archive (empty if absent).
    pub fn metadata(&self) -> &BTreeMap<String, String> {
        &self.metadata
    }

    /// Returns metadata descriptors for all tensors, ordered by their payload offset.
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
        self.payload
            .get(info.data_offsets.0..info.data_offsets.1)
            .ok_or_else(|| SafeTensorError::InvalidOffsets {
                name: name.to_string(),
                start: info.data_offsets.0,
                end: info.data_offsets.1,
                payload_len: self.payload.len(),
            })
    }

    /// Decodes the named tensor into a row-major `Vec<f32>`.
    ///
    /// Supported for `F32`, `F16`, `BF16` and `F64` (narrowed to `f32`); integer and `BOOL`
    /// tensors yield [`SafeTensorError::NonFloatTensor`].
    pub fn tensor_as_f32(&self, name: &str) -> Result<Vec<f32>, SafeTensorError> {
        let info = self
            .tensors
            .iter()
            .find(|t| t.name == name)
            .ok_or_else(|| SafeTensorError::TensorNotFound(name.to_string()))?;
        let raw = self.tensor_raw_bytes(name)?;
        decode_raw_to_f32(name, raw, info.dtype)
    }
}

/// Decodes little-endian `raw` bytes of a floating-point `dtype` into `f32` values.
///
/// `F64` values are narrowed to `f32` (out-of-range magnitudes become infinite). Non-float
/// dtypes and byte lengths that are not a multiple of the element size are errors.
pub(crate) fn decode_raw_to_f32(
    name: &str,
    raw: &[u8],
    dtype: TensorDType,
) -> Result<Vec<f32>, SafeTensorError> {
    let non_float = || SafeTensorError::NonFloatTensor {
        name: name.to_string(),
        dtype: dtype.as_str().to_string(),
    };
    if !dtype.is_float() {
        return Err(non_float());
    }
    let elem_size = dtype.byte_size();
    if !raw.len().is_multiple_of(elem_size) {
        return Err(SafeTensorError::InvalidTensorSpec {
            name: name.to_string(),
            detail: format!(
                "{} raw bytes are not a multiple of the {} element size {elem_size}",
                raw.len(),
                dtype.as_str()
            ),
        });
    }
    let mut out = Vec::with_capacity(raw.len() / elem_size);

    match dtype {
        TensorDType::F32 => {
            let (chunks, _) = raw.as_chunks::<4>();
            out.extend(chunks.iter().map(|c| f32::from_le_bytes(*c)));
        }
        TensorDType::F16 => {
            let (chunks, _) = raw.as_chunks::<2>();
            out.extend(
                chunks
                    .iter()
                    .map(|c| f16_bits_to_f32(u16::from_le_bytes(*c))),
            );
        }
        TensorDType::BF16 => {
            let (chunks, _) = raw.as_chunks::<2>();
            out.extend(
                chunks
                    .iter()
                    .map(|c| bf16_bits_to_f32(u16::from_le_bytes(*c))),
            );
        }
        TensorDType::F64 => {
            let (chunks, _) = raw.as_chunks::<8>();
            out.extend(chunks.iter().map(|c| f64::from_le_bytes(*c) as f32));
        }
        _ => return Err(non_float()),
    }
    Ok(out)
}

/// Checks that `__metadata__` is a JSON object whose values are all strings.
fn validate_metadata(val: &Value) -> Result<(), SafeTensorError> {
    let obj = val
        .as_object()
        .ok_or_else(|| SafeTensorError::InvalidJson("__metadata__ must be a JSON object".into()))?;
    for (key, v) in obj {
        if !v.is_string() {
            return Err(SafeTensorError::InvalidJson(format!(
                "__metadata__ value for '{key}' must be a string"
            )));
        }
    }
    Ok(())
}

fn offset_field(name: &str, val: &Value, field: &str) -> Result<usize, SafeTensorError> {
    val.as_u64()
        .and_then(|n| usize::try_from(n).ok())
        .ok_or_else(|| SafeTensorError::InvalidTensorSpec {
            name: name.to_string(),
            detail: format!("{field} must be a non-negative integer"),
        })
}

fn parse_tensor_entry(
    name: &str,
    val: &Value,
    payload_len: usize,
) -> Result<TensorInfo, SafeTensorError> {
    let obj = val
        .as_object()
        .ok_or_else(|| SafeTensorError::InvalidTensorSpec {
            name: name.to_string(),
            detail: "tensor entry must be a JSON object".into(),
        })?;
    if let Some(unknown) = obj
        .keys()
        .find(|k| !matches!(k.as_str(), "dtype" | "shape" | "data_offsets"))
    {
        return Err(SafeTensorError::InvalidTensorSpec {
            name: name.to_string(),
            detail: format!("unknown field '{unknown}'"),
        });
    }

    let dtype_str = obj.get("dtype").and_then(Value::as_str).ok_or_else(|| {
        SafeTensorError::InvalidTensorSpec {
            name: name.to_string(),
            detail: "missing or non-string 'dtype'".into(),
        }
    })?;
    let dtype = TensorDType::from_str_name(dtype_str)?;

    let shape_arr = obj.get("shape").and_then(Value::as_array).ok_or_else(|| {
        SafeTensorError::InvalidTensorSpec {
            name: name.to_string(),
            detail: "missing or non-array 'shape'".into(),
        }
    })?;
    let mut shape = Vec::with_capacity(shape_arr.len());
    for item in shape_arr {
        shape.push(offset_field(name, item, "shape dimensions")?);
    }

    let offsets_arr = obj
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
    let start = offset_field(name, &offsets_arr[0], "data_offsets[0]")?;
    let end = offset_field(name, &offsets_arr[1], "data_offsets[1]")?;

    if end < start || end > payload_len {
        return Err(SafeTensorError::InvalidOffsets {
            name: name.to_string(),
            start,
            end,
            payload_len,
        });
    }

    let numel = shape
        .iter()
        .try_fold(1usize, |acc, &d| acc.checked_mul(d))
        .ok_or_else(|| SafeTensorError::InvalidTensorSpec {
            name: name.to_string(),
            detail: "shape product overflows usize".into(),
        })?;
    let expected_bytes =
        numel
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
/// The output satisfies every rule enforced by [`SafeTensorFile::parse`] for all [`TensorDType`]s.
///
/// # Panics
/// Panics if any tensor's raw byte length does not equal `product(shape) * dtype.byte_size()`,
/// if two tensors share a name, or if a tensor is named `__metadata__`.
pub fn encode_safetensors(tensors: &[(&str, TensorDType, &[usize], &[u8])]) -> Vec<u8> {
    encode_safetensors_with_metadata(tensors, &BTreeMap::new())
}

/// Like [`encode_safetensors`] but also writes a string-to-string `__metadata__` header entry
/// (omitted when `metadata` is empty).
///
/// # Panics
/// Same conditions as [`encode_safetensors`].
pub fn encode_safetensors_with_metadata(
    tensors: &[(&str, TensorDType, &[usize], &[u8])],
    metadata: &BTreeMap<String, String>,
) -> Vec<u8> {
    let mut header_map = BTreeMap::new();
    if !metadata.is_empty() {
        header_map.insert("__metadata__", json!(metadata));
    }
    let mut offset = 0usize;
    let mut payload_len = 0usize;

    for &(name, dtype, shape, raw) in tensors {
        assert_ne!(
            name, "__metadata__",
            "'__metadata__' is not a valid tensor name"
        );
        assert!(
            !header_map.contains_key(name),
            "duplicate tensor name '{name}'"
        );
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
        let end = start
            .checked_add(raw.len())
            .expect("safetensors payload length overflows usize");
        offset = end;
        payload_len = end;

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

/// Returns the process peak resident set size (high-water mark) in bytes.
///
/// On Linux this is `VmHWM` from `/proc/self/status`; on other platforms, or if the value
/// cannot be read, it returns `None`.
pub fn peak_rss_bytes() -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let status = std::fs::read_to_string("/proc/self/status").ok()?;
        parse_vm_hwm_bytes(&status)
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

/// Extracts the `VmHWM:` line (reported in kibibytes) from `/proc/self/status` text as bytes.
#[cfg_attr(not(target_os = "linux"), cfg(test))]
fn parse_vm_hwm_bytes(status: &str) -> Option<u64> {
    let line = status.lines().find(|l| l.starts_with("VmHWM:"))?;
    let mut fields = line["VmHWM:".len()..].split_whitespace();
    let kib: u64 = fields.next()?.parse().ok()?;
    match fields.next() {
        Some("kB") | Some("KB") | Some("kb") => kib.checked_mul(1024),
        _ => None,
    }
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
    let norm_f32: Vec<f32> = (0..dim).map(|i| 0.75 + (i % 16) as f32 * 0.03125).collect();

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

        // Unsupported dtype (I64 is a valid safetensors dtype, FP8 is not handled)
        let bad_dtype = r#"{"w":{"dtype":"F8_E4M3","shape":[1],"data_offsets":[0,8]}}"#;
        let mut bad_dtype_buf = Vec::new();
        bad_dtype_buf.extend_from_slice(&(bad_dtype.len() as u64).to_le_bytes());
        bad_dtype_buf.extend_from_slice(bad_dtype.as_bytes());
        bad_dtype_buf.extend_from_slice(&[0u8; 8]);
        assert_eq!(
            SafeTensorFile::parse(&bad_dtype_buf).unwrap_err(),
            SafeTensorError::UnsupportedDType("F8_E4M3".into())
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
        let report =
            quantize_safetensors_to_t158(&bytes).expect("demo quantization should succeed");

        assert_eq!(report.layers.len(), 3);
        assert_eq!(report.layers[0].name, "model.layers.0.mlp.gate_proj.weight");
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
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let ternary = match (state >> 62) % 3 {
                0 => -1.0_f32,
                1 => 0.0_f32,
                _ => 1.0_f32,
            };
            weights.push(ternary * scale);
        }

        let raw_f16 = encode_f16_le(&weights);
        let shape = [rows, cols];
        let safetensors =
            encode_safetensors(&[("bitnet.layer0.weight", TensorDType::F16, &shape, &raw_f16)]);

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
        assert_eq!(preserved.raw_bytes.to_vec(), expected_norm_bytes);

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
            model
                .forward_linear("nonexistent.weight", &x, 2)
                .unwrap_err(),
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

    /// Builds a `.safetensors` buffer from a raw JSON header string and payload bytes.
    fn st_with_header(header: &str, payload: &[u8]) -> Vec<u8> {
        let mut buf = Vec::new();
        buf.extend_from_slice(&(header.len() as u64).to_le_bytes());
        buf.extend_from_slice(header.as_bytes());
        buf.extend_from_slice(payload);
        buf
    }

    fn sample_bytes(dtype: TensorDType, numel: usize) -> Vec<u8> {
        (0..numel * dtype.byte_size())
            .map(|i| match dtype {
                // Keep float payloads finite: fill with small exponents / benign patterns.
                TensorDType::F16 | TensorDType::BF16 | TensorDType::F32 | TensorDType::F64 => {
                    if i % dtype.byte_size() == dtype.byte_size() - 1 {
                        0x3F
                    } else {
                        (i * 7 + 3) as u8
                    }
                }
                _ => (i * 31 + 5) as u8,
            })
            .collect()
    }

    #[test]
    fn dtype_table_has_correct_sizes_names_and_float_flags() {
        let expected = [
            ("BOOL", 1, false),
            ("U8", 1, false),
            ("I8", 1, false),
            ("I16", 2, false),
            ("U16", 2, false),
            ("I32", 4, false),
            ("U32", 4, false),
            ("I64", 8, false),
            ("U64", 8, false),
            ("F16", 2, true),
            ("BF16", 2, true),
            ("F32", 4, true),
            ("F64", 8, true),
        ];
        assert_eq!(TensorDType::ALL.len(), expected.len());
        for (name, size, is_float) in expected {
            let dtype = TensorDType::from_str_name(name).unwrap();
            assert_eq!(dtype.as_str(), name);
            assert_eq!(dtype.byte_size(), size, "{name}");
            assert_eq!(dtype.is_float(), is_float, "{name}");
        }
        assert_eq!(
            TensorDType::from_str_name("F8_E5M2").unwrap_err(),
            SafeTensorError::UnsupportedDType("F8_E5M2".into())
        );
        assert_eq!(
            TensorDType::from_str_name("f32").unwrap_err(),
            SafeTensorError::UnsupportedDType("f32".into())
        );
    }

    #[test]
    fn every_dtype_encodes_parses_and_roundtrips_bytes() {
        let owned: Vec<(String, TensorDType, Vec<u8>)> = TensorDType::ALL
            .iter()
            .map(|&d| (format!("t.{}", d.as_str()), d, sample_bytes(d, 6)))
            .collect();
        let shape = [2usize, 3];
        let refs: Vec<(&str, TensorDType, &[usize], &[u8])> = owned
            .iter()
            .map(|(n, d, raw)| (n.as_str(), *d, &shape[..], raw.as_slice()))
            .collect();
        let bytes = encode_safetensors(&refs);
        let parsed = SafeTensorFile::parse(&bytes).expect("every dtype must parse");
        assert_eq!(parsed.tensors().len(), TensorDType::ALL.len());
        for (name, dtype, raw) in &owned {
            let info = parsed.tensors().iter().find(|t| &t.name == name).unwrap();
            assert_eq!(info.dtype, *dtype);
            assert_eq!(info.shape, vec![2, 3]);
            assert_eq!(parsed.tensor_raw_bytes(name).unwrap(), raw.as_slice());
        }
    }

    #[test]
    fn float_decoding_supports_f64_and_rejects_integer_and_bool_tensors() {
        let f64_vals = [1.5_f64, -2.25, 1e300, 0.0];
        let mut raw64 = Vec::new();
        for v in f64_vals {
            raw64.extend_from_slice(&v.to_le_bytes());
        }
        let ints: Vec<u8> = vec![7, 0, 0, 0, 0, 0, 0, 0, 9, 0, 0, 0, 0, 0, 0, 0];
        let bools = [1u8, 0, 1, 1];
        let bytes = encode_safetensors(&[
            ("d", TensorDType::F64, &[4], &raw64),
            ("ids", TensorDType::I64, &[2], &ints),
            ("mask", TensorDType::Bool, &[4], &bools),
        ]);
        let parsed = SafeTensorFile::parse(&bytes).unwrap();
        let d = parsed.tensor_as_f32("d").unwrap();
        assert_eq!(&d[..2], &[1.5, -2.25]);
        assert_eq!(d[2], f32::INFINITY, "out-of-range f64 narrows to inf");
        assert_eq!(d[3], 0.0);

        for (name, dtype) in [("ids", "I64"), ("mask", "BOOL")] {
            assert_eq!(
                parsed.tensor_as_f32(name).unwrap_err(),
                SafeTensorError::NonFloatTensor {
                    name: name.into(),
                    dtype: dtype.into()
                }
            );
        }
        for dtype in TensorDType::ALL.into_iter().filter(|d| !d.is_float()) {
            assert!(matches!(
                decode_raw_to_f32("x", &[0u8; 16], dtype),
                Err(SafeTensorError::NonFloatTensor { .. })
            ));
        }
        // Misaligned raw buffers are an error, not silently truncated.
        assert!(matches!(
            decode_raw_to_f32("x", &[0u8; 7], TensorDType::F32),
            Err(SafeTensorError::InvalidTensorSpec { .. })
        ));
        assert_eq!(
            decode_raw_to_f32("x", &[], TensorDType::F64).unwrap(),
            Vec::<f32>::new()
        );
    }

    #[test]
    fn mixed_integer_and_float_file_quantizes_floats_and_preserves_integers_verbatim() {
        let w = encode_f32_le(&DenseMatF32::deterministic_init(16, 32, 11).data);
        let position_ids: Vec<u8> = (0..32u64).flat_map(|v| v.to_le_bytes()).collect();
        let attention_mask = vec![1u8; 32];
        let token_types: Vec<u8> = (0..8u32)
            .flat_map(|v| (v as i32 - 3).to_le_bytes())
            .collect();
        // A 2D integer tensor must never be quantized even though it has a matrix shape.
        let table: Vec<u8> = (0..4 * 8u16).flat_map(|v| v.to_le_bytes()).collect();
        let bytes = encode_safetensors(&[
            ("layer.weight", TensorDType::F32, &[16, 32], &w),
            ("position_ids", TensorDType::I64, &[1, 32], &position_ids),
            ("attention_mask", TensorDType::Bool, &[32], &attention_mask),
            ("token_type_ids", TensorDType::I32, &[8], &token_types),
            ("int_table", TensorDType::U16, &[4, 8], &table),
        ]);

        for opts in [
            QuantizeOptions::default(),
            QuantizeOptions::with_group_size(Some(64)),
        ] {
            let (ahsq_bytes, report) = quantize_safetensors_to_ahsq(&bytes, opts).unwrap();
            assert_eq!(report.layers.len(), 1);
            assert_eq!(report.layers[0].name, "layer.weight");
            assert_eq!(report.preserved_tensors, 4);
            assert_eq!(
                report.total_source_bytes,
                bytes.len() - 8 - { u64::from_le_bytes(bytes[..8].try_into().unwrap()) as usize }
            );
            assert!(report.min_cosine_sim.unwrap() > 0.5);
            assert!(report.quantized_coverage_pct > 0.0 && report.quantized_coverage_pct < 100.0);

            let model = AhsqModel::load(&ahsq_bytes).unwrap();
            assert_eq!(model.quantized_layers().len(), 1);
            let parsed = SafeTensorFile::parse(&bytes).unwrap();
            for (name, dtype) in [
                ("position_ids", TensorDType::I64),
                ("attention_mask", TensorDType::Bool),
                ("token_type_ids", TensorDType::I32),
                ("int_table", TensorDType::U16),
            ] {
                let p = model.get_preserved_tensor(name).unwrap();
                assert_eq!(p.dtype, dtype);
                assert_eq!(&p.raw_bytes[..], parsed.tensor_raw_bytes(name).unwrap());
                assert_eq!(
                    p.shape,
                    parsed
                        .tensors()
                        .iter()
                        .find(|t| t.name == name)
                        .unwrap()
                        .shape
                );
                assert!(matches!(
                    model.preserved_tensor_f32(name),
                    Err(SafeTensorError::NonFloatTensor { .. })
                ));
                assert!(p.try_to_f32().is_err());
                assert!(
                    p.to_f32().is_empty(),
                    "to_f32 must never decode integers as floats"
                );
            }
        }

        // The one-shot report API accepts the same file.
        assert_eq!(
            quantize_safetensors_to_t158(&bytes).unwrap().layers.len(),
            1
        );
    }

    #[test]
    fn file_of_only_integer_tensors_quantizes_to_pure_preserved_archive() {
        let ids: Vec<u8> = (0..6u32).flat_map(|v| v.to_le_bytes()).collect();
        let bytes = encode_safetensors(&[("ids", TensorDType::U32, &[2, 3], &ids)]);
        let (ahsq, report) =
            quantize_safetensors_to_ahsq(&bytes, QuantizeOptions::default()).unwrap();
        assert!(report.layers.is_empty());
        assert_eq!(report.min_cosine_sim, None);
        assert_eq!(report.quantized_coverage_pct, 0.0);
        let model = AhsqModel::load(&ahsq).unwrap();
        assert_eq!(model.preserved_tensors()[0].raw_bytes.to_vec(), ids);
    }

    #[test]
    fn f64_matrix_is_quantized_like_other_float_dtypes() {
        let vals: Vec<f64> = DenseMatF32::deterministic_init(8, 16, 5)
            .data
            .iter()
            .map(|&v| f64::from(v))
            .collect();
        let raw: Vec<u8> = vals.iter().flat_map(|v| v.to_le_bytes()).collect();
        let bytes = encode_safetensors(&[("w", TensorDType::F64, &[8, 16], &raw)]);
        let report = quantize_safetensors_to_t158(&bytes).unwrap();
        assert_eq!(report.layers.len(), 1);
        assert_eq!(report.layers[0].source_dtype, TensorDType::F64);
        assert_eq!(report.layers[0].source_bytes, 8 * 16 * 8);
    }

    #[test]
    fn scalar_zero_sized_and_overflowing_shapes_are_handled_exactly() {
        // Scalar: shape [] holds exactly one element.
        let scalar = encode_safetensors(&[("s", TensorDType::F32, &[], &1.25f32.to_le_bytes())]);
        let parsed = SafeTensorFile::parse(&scalar).unwrap();
        assert_eq!(parsed.tensors()[0].shape, Vec::<usize>::new());
        assert_eq!(parsed.tensor_as_f32("s").unwrap(), vec![1.25]);

        // A scalar with zero bytes is a length mismatch.
        let bad = st_with_header(
            r#"{"s":{"dtype":"F32","shape":[],"data_offsets":[0,0]}}"#,
            &[],
        );
        assert_eq!(
            SafeTensorFile::parse(&bad).unwrap_err(),
            SafeTensorError::ByteLengthMismatch {
                name: "s".into(),
                expected: 4,
                found: 0
            }
        );

        // Zero in the shape means zero bytes.
        let empty = encode_safetensors(&[("e", TensorDType::I64, &[3, 0, 2], &[])]);
        let parsed = SafeTensorFile::parse(&empty).unwrap();
        assert_eq!(parsed.tensor_raw_bytes("e").unwrap().len(), 0);

        // Shape product overflowing usize is rejected, never wrapped.
        let huge = st_with_header(
            r#"{"w":{"dtype":"U8","shape":[4294967296,4294967296,4],"data_offsets":[0,0]}}"#,
            &[],
        );
        assert!(matches!(
            SafeTensorFile::parse(&huge).unwrap_err(),
            SafeTensorError::InvalidTensorSpec { .. }
        ));
        // numel fits but numel * dtype size overflows.
        let huge_bytes = st_with_header(
            r#"{"w":{"dtype":"F64","shape":[2305843009213693952],"data_offsets":[0,0]}}"#,
            &[],
        );
        assert!(matches!(
            SafeTensorFile::parse(&huge_bytes).unwrap_err(),
            SafeTensorError::InvalidTensorSpec { .. }
        ));
        // Offsets beyond usize / u64 range.
        let big_off = st_with_header(
            r#"{"w":{"dtype":"U8","shape":[1],"data_offsets":[0,18446744073709551616]}}"#,
            &[0],
        );
        assert!(matches!(
            SafeTensorFile::parse(&big_off).unwrap_err(),
            SafeTensorError::InvalidTensorSpec { .. }
        ));
        let max_off = st_with_header(
            r#"{"w":{"dtype":"U8","shape":[1],"data_offsets":[18446744073709551615,18446744073709551615]}}"#,
            &[0],
        );
        assert!(SafeTensorFile::parse(&max_off).is_err());
    }

    #[test]
    fn layout_must_be_contiguous_without_holes_overlaps_or_trailing_bytes() {
        // Hole: first tensor starts at 4 instead of 0.
        let hole = st_with_header(
            r#"{"a":{"dtype":"U8","shape":[4],"data_offsets":[4,8]}}"#,
            &[0u8; 8],
        );
        assert!(matches!(
            SafeTensorFile::parse(&hole).unwrap_err(),
            SafeTensorError::InvalidLayout(m) if m.contains("hole")
        ));
        // Hole between two tensors.
        let gap = st_with_header(
            r#"{"a":{"dtype":"U8","shape":[2],"data_offsets":[0,2]},"b":{"dtype":"U8","shape":[2],"data_offsets":[4,6]}}"#,
            &[0u8; 6],
        );
        assert!(matches!(
            SafeTensorFile::parse(&gap).unwrap_err(),
            SafeTensorError::InvalidLayout(m) if m.contains("hole of 2 bytes")
        ));
        // Trailing unused bytes.
        let trailing = st_with_header(
            r#"{"a":{"dtype":"U8","shape":[2],"data_offsets":[0,2]}}"#,
            &[0u8; 5],
        );
        assert!(matches!(
            SafeTensorFile::parse(&trailing).unwrap_err(),
            SafeTensorError::InvalidLayout(m) if m.contains("3 trailing bytes")
        ));
        // Payload with no tensor at all.
        let orphan = st_with_header(r#"{"__metadata__":{"k":"v"}}"#, &[1, 2, 3]);
        assert!(matches!(
            SafeTensorFile::parse(&orphan).unwrap_err(),
            SafeTensorError::InvalidLayout(_)
        ));
        // Empty file with metadata only is valid.
        let none = st_with_header(r#"{"__metadata__":{"k":"v"}}"#, &[]);
        assert!(SafeTensorFile::parse(&none).unwrap().tensors().is_empty());
        let none = st_with_header("{}", &[]);
        assert!(SafeTensorFile::parse(&none).unwrap().tensors().is_empty());

        // Adjacent tensors in any header order, with zero-length tensors at boundaries, are fine.
        let adjacent = st_with_header(
            concat!(
                r#"{"z_last":{"dtype":"U8","shape":[3],"data_offsets":[2,5]},"#,
                r#""a_first":{"dtype":"U8","shape":[2],"data_offsets":[0,2]},"#,
                r#""empty_mid":{"dtype":"U8","shape":[0],"data_offsets":[2,2]},"#,
                r#""empty_start":{"dtype":"F32","shape":[0,4],"data_offsets":[0,0]},"#,
                r#""empty_end":{"dtype":"U8","shape":[0],"data_offsets":[5,5]}}"#
            ),
            &[1, 2, 3, 4, 5],
        );
        let parsed = SafeTensorFile::parse(&adjacent).unwrap();
        assert_eq!(parsed.tensors().len(), 5);
        assert_eq!(parsed.tensor_raw_bytes("z_last").unwrap(), &[3, 4, 5]);
        assert_eq!(parsed.tensor_raw_bytes("a_first").unwrap(), &[1, 2]);

        // A zero-length tensor strictly inside another tensor overlaps it.
        let inside = st_with_header(
            r#"{"a":{"dtype":"U8","shape":[4],"data_offsets":[0,4]},"e":{"dtype":"U8","shape":[0],"data_offsets":[2,2]}}"#,
            &[0u8; 4],
        );
        assert!(matches!(
            SafeTensorFile::parse(&inside).unwrap_err(),
            SafeTensorError::OverlappingOffsets(_)
        ));
        // Two identical non-empty ranges overlap even when a zero-length tensor sorts between.
        let dup_ranges = st_with_header(
            r#"{"a":{"dtype":"U8","shape":[2],"data_offsets":[0,2]},"b":{"dtype":"U8","shape":[2],"data_offsets":[0,2]},"c":{"dtype":"U8","shape":[0],"data_offsets":[1,1]}}"#,
            &[0u8; 2],
        );
        assert!(matches!(
            SafeTensorFile::parse(&dup_ranges).unwrap_err(),
            SafeTensorError::OverlappingOffsets(_)
        ));
    }

    #[test]
    fn duplicate_keys_are_rejected_instead_of_last_one_winning() {
        // Duplicate tensor name: the second entry would silently hide the first.
        let dup_tensor = st_with_header(
            r#"{"w":{"dtype":"U8","shape":[2],"data_offsets":[0,2]},"w":{"dtype":"U8","shape":[2],"data_offsets":[2,4]}}"#,
            &[0u8; 4],
        );
        assert_eq!(
            SafeTensorFile::parse(&dup_tensor).unwrap_err(),
            SafeTensorError::DuplicateKey {
                context: "the top-level object".into(),
                key: "w".into()
            }
        );
        // Duplicate name spelled through an escape sequence.
        let dup_escaped = st_with_header(
            r#"{"w":{"dtype":"U8","shape":[2],"data_offsets":[0,2]},"w":{"dtype":"U8","shape":[2],"data_offsets":[2,4]}}"#,
            &[0u8; 4],
        );
        assert!(matches!(
            SafeTensorFile::parse(&dup_escaped).unwrap_err(),
            SafeTensorError::DuplicateKey { .. }
        ));
        // Duplicate field inside one tensor entry.
        let dup_field = st_with_header(
            r#"{"w":{"dtype":"U8","dtype":"F32","shape":[2],"data_offsets":[0,2]}}"#,
            &[0u8; 2],
        );
        assert_eq!(
            SafeTensorFile::parse(&dup_field).unwrap_err(),
            SafeTensorError::DuplicateKey {
                context: "the object at 'w'".into(),
                key: "dtype".into()
            }
        );
        // Duplicate key inside __metadata__.
        let dup_meta = st_with_header(r#"{"__metadata__":{"a":"1","a":"2"}}"#, &[]);
        assert_eq!(
            SafeTensorFile::parse(&dup_meta).unwrap_err(),
            SafeTensorError::DuplicateKey {
                context: "the object at '__metadata__'".into(),
                key: "a".into()
            }
        );
        // Duplicate __metadata__ itself.
        let dup_meta_root = st_with_header(r#"{"__metadata__":{},"__metadata__":{}}"#, &[]);
        assert!(matches!(
            SafeTensorFile::parse(&dup_meta_root).unwrap_err(),
            SafeTensorError::DuplicateKey { .. }
        ));
    }

    #[test]
    fn metadata_must_be_string_to_string_and_entries_reject_unknown_fields() {
        for bad_meta in [
            r#"{"__metadata__":"x"}"#,
            r#"{"__metadata__":[]}"#,
            r#"{"__metadata__":null}"#,
            r#"{"__metadata__":{"k":1}}"#,
            r#"{"__metadata__":{"k":{"n":"v"}}}"#,
            r#"{"__metadata__":{"k":null}}"#,
        ] {
            assert!(
                matches!(
                    SafeTensorFile::parse(&st_with_header(bad_meta, &[])).unwrap_err(),
                    SafeTensorError::InvalidJson(_)
                ),
                "{bad_meta}"
            );
        }
        let unknown = st_with_header(
            r#"{"w":{"dtype":"U8","shape":[1],"data_offsets":[0,1],"extra":1}}"#,
            &[0],
        );
        assert!(matches!(
            SafeTensorFile::parse(&unknown).unwrap_err(),
            SafeTensorError::InvalidTensorSpec { name, detail }
                if name == "w" && detail.contains("unknown field 'extra'")
        ));
        // Non-object header roots and trailing garbage.
        for bad in ["[]", "1", "\"s\"", "null", "{} x", "{}{}"] {
            assert!(
                matches!(
                    SafeTensorFile::parse(&st_with_header(bad, &[])).unwrap_err(),
                    SafeTensorError::InvalidJson(_)
                ),
                "{bad}"
            );
        }
        // Entry that is not an object.
        assert!(matches!(
            SafeTensorFile::parse(&st_with_header(r#"{"w":[]}"#, &[])).unwrap_err(),
            SafeTensorError::InvalidTensorSpec { .. }
        ));
    }

    #[test]
    fn header_length_is_validated_against_file_size_before_use() {
        // Claims a 1 MiB header in a 16-byte file.
        let mut lie = Vec::new();
        lie.extend_from_slice(&(1u64 << 20).to_le_bytes());
        lie.extend_from_slice(&[b' '; 8]);
        assert_eq!(
            SafeTensorFile::parse(&lie).unwrap_err(),
            SafeTensorError::TruncatedHeader
        );
        // u64::MAX and header_len that would overflow `8 + len`.
        for len in [u64::MAX, u64::MAX - 7, MAX_HEADER_LEN + 1] {
            assert_eq!(
                SafeTensorFile::parse(&len.to_le_bytes()).unwrap_err(),
                SafeTensorError::InvalidHeaderLength(len)
            );
        }
        // Header length exactly at the end of file with no payload is fine when empty.
        assert!(SafeTensorFile::parse(&st_with_header("{}", &[])).is_ok());
    }

    #[test]
    fn encoder_output_passes_strict_parser_for_every_dtype_and_shape_kind() {
        // Empty archive.
        let empty = encode_safetensors(&[]);
        assert!(SafeTensorFile::parse(&empty).unwrap().tensors().is_empty());
        // Scalars, empty tensors and regular tensors of every dtype, in non-alphabetical order.
        let mut owned: Vec<(String, TensorDType, Vec<usize>, Vec<u8>)> = Vec::new();
        for (i, &d) in TensorDType::ALL.iter().rev().enumerate() {
            for (kind, shape) in [
                ("scalar", vec![]),
                ("empty", vec![0, 3]),
                ("mat", vec![3, 2]),
            ] {
                let numel: usize = shape.iter().product();
                owned.push((format!("{i}.{kind}"), d, shape, sample_bytes(d, numel)));
            }
        }
        let refs: Vec<(&str, TensorDType, &[usize], &[u8])> = owned
            .iter()
            .map(|(n, d, sh, raw)| (n.as_str(), *d, sh.as_slice(), raw.as_slice()))
            .collect();
        let parsed_bytes = encode_safetensors(&refs);
        let parsed = SafeTensorFile::parse(&parsed_bytes).unwrap();
        assert_eq!(parsed.tensors().len(), owned.len());
        for (n, d, sh, raw) in &owned {
            let info = parsed.tensors().iter().find(|t| &t.name == n).unwrap();
            assert_eq!((info.dtype, &info.shape), (*d, sh));
            assert_eq!(parsed.tensor_raw_bytes(n).unwrap(), raw.as_slice());
        }
    }

    #[test]
    #[should_panic(expected = "duplicate tensor name")]
    fn encoder_refuses_duplicate_tensor_names() {
        let _ = encode_safetensors(&[
            ("a", TensorDType::U8, &[1], &[1]),
            ("a", TensorDType::U8, &[1], &[2]),
        ]);
    }

    #[test]
    fn demo_writers_emit_strictly_valid_files() {
        let demo = write_demo_safetensors(16, 32);
        assert!(SafeTensorFile::parse(&demo).is_ok());
        let cfg = TransformerConfig::demo_micro();
        let tf = write_demo_transformer_safetensors(&cfg);
        assert!(SafeTensorFile::parse(&tf).is_ok());
        let dir = std::env::temp_dir().join(format!("ahsare_demo_strict_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let index = write_demo_sharded_safetensors_dir(&dir, 8, 16).unwrap();
        assert!(index.exists());
        for shard in [
            "model-00001-of-00002.safetensors",
            "model-00002-of-00002.safetensors",
        ] {
            let bytes = std::fs::read(dir.join(shard)).unwrap();
            assert!(SafeTensorFile::parse(&bytes).is_ok(), "{shard}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn non_finite_weights_are_rejected_for_per_tensor_and_groupwise_quantization() {
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let mut weights = DenseMatF32::deterministic_init(4, 8, 3).data;
            weights[13] = bad;
            let raw = encode_f32_le(&weights);
            let bytes = encode_safetensors(&[("w", TensorDType::F32, &[4, 8], &raw)]);
            for opts in [
                QuantizeOptions::default(),
                QuantizeOptions::with_group_size(Some(4)),
                QuantizeOptions::with_group_size(Some(1000)),
            ] {
                assert_eq!(
                    quantize_safetensors_to_ahsq(&bytes, opts).unwrap_err(),
                    SafeTensorError::NonFiniteWeight {
                        name: "w".into(),
                        index: 13
                    },
                    "{bad}"
                );
            }
        }
        // F16 infinity (decoded to f32 inf) and a preserved (1D) NaN tensor behave sensibly.
        let raw16 = encode_f16_le(&[1.0, f32::INFINITY, 0.5, 0.25]);
        let bytes = encode_safetensors(&[("h", TensorDType::F16, &[2, 2], &raw16)]);
        assert!(matches!(
            quantize_safetensors_to_t158(&bytes).unwrap_err(),
            SafeTensorError::NonFiniteWeight { .. }
        ));
        let nan_norm = encode_f32_le(&[f32::NAN, 1.0]);
        let ok = encode_safetensors(&[("norm", TensorDType::F32, &[2], &nan_norm)]);
        let (ahsq, _) = quantize_safetensors_to_ahsq(&ok, QuantizeOptions::default()).unwrap();
        let model = AhsqModel::load(&ahsq).unwrap();
        assert_eq!(model.preserved_tensors()[0].raw_bytes.to_vec(), nan_norm);
    }

    #[test]
    fn dense_probe_overflow_is_an_error_not_nan_statistics() {
        // Finite weights whose dense probe output overflows f32 must not yield NaN metrics.
        let big = vec![f32::MAX; 4 * 8];
        let raw = encode_f32_le(&big);
        let bytes = encode_safetensors(&[("w", TensorDType::F32, &[4, 8], &raw)]);
        assert!(matches!(
            quantize_safetensors_to_t158(&bytes).unwrap_err(),
            SafeTensorError::Matrix(_)
        ));
    }

    #[test]
    fn group_size_edge_cases_larger_than_tensor_one_and_zero() {
        let weights = DenseMatF32::deterministic_init(6, 10, 21).data;
        let raw = encode_f32_le(&weights);
        let bytes = encode_safetensors(&[("w", TensorDType::F32, &[6, 10], &raw)]);

        // Group larger than the tensor behaves as a single group covering everything.
        let (ahsq, report) = quantize_safetensors_to_ahsq(
            &bytes,
            QuantizeOptions::with_group_size(Some(usize::MAX)),
        )
        .unwrap();
        assert_eq!(report.layers.len(), 1);
        let model = AhsqModel::load(&ahsq).unwrap();
        assert_eq!(model.quantized_layers()[0].scales.len(), 1);
        let x = DenseMatF32::deterministic_init(2, 6, 4).data;
        assert_eq!(model.forward_linear("w", &x, 2).unwrap().len(), 20);

        // Group size 1 gives one scale per element.
        let (ahsq1, _) =
            quantize_safetensors_to_ahsq(&bytes, QuantizeOptions::with_group_size(Some(1)))
                .unwrap();
        let m1 = AhsqModel::load(&ahsq1).unwrap();
        assert_eq!(m1.quantized_layers()[0].scales.len(), 60);
        assert!(m1.forward_linear("w", &x, 2).is_ok());

        // Group size 0 is rejected on every public entry point.
        let zero = QuantizeOptions::with_group_size(Some(0));
        assert!(matches!(
            quantize_safetensors_to_ahsq(&bytes, zero.clone()).unwrap_err(),
            SafeTensorError::InvalidQuantizeOption(_)
        ));
        let file = SafeTensorFile::parse(&bytes).unwrap();
        assert!(matches!(
            ahsq::quantize_and_validate_layer(&file, &file.tensors()[0], 0, &zero).unwrap_err(),
            SafeTensorError::InvalidQuantizeOption(_)
        ));
    }

    #[test]
    fn zero_element_and_zero_axis_tensors_are_classified_and_budgeted_without_allocation() {
        let real = encode_f32_le(&DenseMatF32::deterministic_init(4, 8, 3).data);
        let bytes = encode_safetensors(&[
            ("empty", TensorDType::F32, &[0, 8], &[]),
            ("empty_cols", TensorDType::F32, &[8, 0], &[]),
            ("ints", TensorDType::I32, &[0, 0], &[]),
            ("w", TensorDType::F32, &[4, 8], &real),
        ]);
        let file = SafeTensorFile::parse(&bytes).unwrap();
        let opts = QuantizeOptions::default();
        assert!(ahsq::is_quantizable(&file.tensors()[0], &opts));
        assert!(ahsq::is_quantizable(&file.tensors()[1], &opts));
        assert!(!ahsq::is_quantizable(&file.tensors()[2], &opts));
        assert!(ahsq::is_quantizable(&file.tensors()[3], &opts));
        // Zero axes cost almost nothing and pass even a small budget; a budget of 0 still rejects
        // the real tensor before it is decoded.
        assert!(ahsq::check_layer_budget("e", 0, 8, None, 1024).is_ok());
        assert!(ahsq::check_layer_budget("e", 8, 0, Some(3), 1024).is_ok());
        assert!(ahsq::check_layer_budget("w", 4, 8, None, 0).is_err());
        let (_, report) = quantize_safetensors_to_ahsq(&bytes, opts).unwrap();
        assert_eq!(report.layers.len(), 3);
        assert_eq!(report.preserved_tensors, 1);
    }

    #[test]
    fn asymmetric_shapes_quantize_and_are_budgeted_per_axis() {
        for (rows, cols) in [(1usize, 4096usize), (4096, 1), (3, 1000)] {
            let raw = encode_f32_le(&DenseMatF32::deterministic_init(rows, cols, 5).data);
            let bytes = encode_safetensors(&[("w", TensorDType::F32, &[rows, cols], &raw)]);
            let (ahsq, report) =
                quantize_safetensors_to_ahsq(&bytes, QuantizeOptions::default()).unwrap();
            assert_eq!(report.layers.len(), 1, "{rows}x{cols}");
            assert!(AhsqModel::load(&ahsq).is_ok());
        }
        // The validation input scales with `rows` and the outputs with `cols`, so a tall and a
        // wide tensor with the same element count have different working sets.
        let tall = ahsq::layer_working_bytes(1 << 20, 1, None).unwrap();
        let wide = ahsq::layer_working_bytes(1, 1 << 20, None).unwrap();
        assert_ne!(tall, wide);
    }

    #[test]
    fn over_budget_layer_is_rejected_before_any_allocation() {
        // Pure arithmetic: shapes whose buffers could never exist are rejected instantly.
        let huge = ahsq::check_layer_budget("w", 1 << 40, 1 << 40, None, usize::MAX);
        assert!(matches!(
            huge,
            Err(SafeTensorError::InvalidTensorSpec { .. })
        ));
        assert!(ahsq::layer_working_bytes(usize::MAX, 2, None).is_none());
        assert!(ahsq::check_layer_budget("w", 1 << 20, 1 << 20, Some(1), 1 << 30).is_err());
        assert!(ahsq::check_layer_budget("w", 64, 64, Some(8), 1 << 30).is_ok());

        // End to end with a real tensor and a one-byte budget: refused before decoding.
        let raw = encode_f32_le(&DenseMatF32::deterministic_init(8, 8, 1).data);
        let bytes = encode_safetensors(&[("w", TensorDType::F32, &[8, 8], &raw)]);
        let file = SafeTensorFile::parse(&bytes).unwrap();
        let err = ahsq::quantize_and_validate_layer_with_budget(
            &file,
            &file.tensors()[0],
            0,
            &QuantizeOptions::default(),
            1,
        )
        .unwrap_err();
        assert!(err.to_string().contains("budget"), "{err}");
    }

    #[test]
    fn subnormal_group_scales_do_not_collapse_weights_to_plus_minus_one() {
        // absmean of this group is subnormal, so 1/absmean overflows to infinity.
        let tiny = f32::from_bits(1); // smallest positive subnormal
        let mut weights = vec![0.0_f32; 8];
        weights[0] = tiny * 30.0;
        weights[1] = tiny;
        weights[2] = -tiny;
        let raw = encode_f32_le(&weights);
        let bytes = encode_safetensors(&[("w", TensorDType::F32, &[2, 4], &raw)]);
        let (ahsq, _) =
            quantize_safetensors_to_ahsq(&bytes, QuantizeOptions::with_group_size(Some(8)))
                .unwrap();
        let model = AhsqModel::load(&ahsq).unwrap();
        let layer = &model.quantized_layers()[0];
        let bm = ahsare_matrix::BitMat158 {
            rows: 2,
            cols: 4,
            scale: 1.0,
            packed: layer.packed.clone(),
        };
        // absmean = 32 * tiny / 8 = 4 * tiny: ratios 7.5, 0.25, -0.25.
        assert_eq!(bm.get(0, 0), 1);
        assert_eq!(
            bm.get(0, 1),
            0,
            "tiny/absmean must round to 0, not saturate to +1"
        );
        assert_eq!(
            bm.get(0, 2),
            0,
            "-tiny/absmean must round to 0, not saturate to -1"
        );
        assert_eq!(bm.get(0, 3), 0);
    }

    #[test]
    fn zero_sized_matrices_quantize_and_roundtrip() {
        for shape in [[0usize, 5], [5, 0], [0, 0]] {
            let bytes = encode_safetensors(&[("z", TensorDType::F32, &shape, &[])]);
            for opts in [
                QuantizeOptions::default(),
                QuantizeOptions::with_group_size(Some(3)),
            ] {
                let (ahsq, report) = quantize_safetensors_to_ahsq(&bytes, opts).unwrap();
                assert_eq!(report.layers.len(), 1, "{shape:?}");
                let model = AhsqModel::load(&ahsq).unwrap();
                let layer = &model.quantized_layers()[0];
                assert_eq!((layer.rows, layer.cols), (shape[0], shape[1]));
                let x = vec![0.0_f32; shape[0] * 2];
                assert_eq!(
                    model.forward_linear("z", &x, 2).unwrap(),
                    vec![0.0_f32; 2 * shape[1]]
                );
            }
        }
    }

    #[test]
    fn peak_rss_reports_a_plausible_high_water_mark_on_linux_and_none_elsewhere() {
        let first = peak_rss_bytes();
        if cfg!(target_os = "linux") {
            let before = first.expect("VmHWM must be readable on Linux");
            assert!(before > 0);
            // Touch 48 MiB of non-zero pages; the high-water mark can only grow.
            let big: Vec<u8> = (0..48usize << 20).map(|i| (i % 251) as u8 | 1).collect();
            let checksum: u64 = big.iter().step_by(4096).map(|&b| u64::from(b)).sum();
            assert!(checksum > 0);
            let after = peak_rss_bytes().unwrap();
            assert!(after >= before);
            assert!(
                after >= 48 << 20,
                "peak {after} must cover the touched 48 MiB"
            );
            drop(big);
            let freed = peak_rss_bytes().unwrap();
            // The kernel batches RSS accounting, so allow tiny jitter but the peak must survive the free.
            assert!(
                freed >= 48 << 20,
                "peak fell from {after} to {freed} after freeing"
            );
        } else {
            assert_eq!(first, None);
        }
    }

    #[test]
    fn vm_hwm_line_parsing_handles_units_and_garbage() {
        let status = "Name:\tcat\nVmPeak:\t  999 kB\nVmHWM:\t   12345 kB\nVmRSS:\t 1 kB\n";
        assert_eq!(parse_vm_hwm_bytes(status), Some(12345 * 1024));
        assert_eq!(parse_vm_hwm_bytes("VmRSS: 5 kB\n"), None);
        assert_eq!(parse_vm_hwm_bytes("VmHWM: abc kB\n"), None);
        assert_eq!(parse_vm_hwm_bytes("VmHWM: 5 MB\n"), None);
        assert_eq!(parse_vm_hwm_bytes("VmHWM: 5\n"), None);
        assert_eq!(parse_vm_hwm_bytes("VmHWM: 18446744073709551615 kB\n"), None);
        assert_eq!(parse_vm_hwm_bytes(""), None);
    }

    /// Runs `f` and fails the test if it panics, naming the mutation in the message.
    fn assert_no_panic<R>(what: impl std::fmt::Display, f: impl FnOnce() -> R) -> R {
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
            Ok(r) => r,
            Err(_) => panic!("panicked on {what}"),
        }
    }

    /// Exercises every public read path on a successfully parsed archive.
    fn exercise_safetensors(bytes: &[u8]) {
        if let Ok(file) = SafeTensorFile::parse(bytes) {
            for t in file.tensors() {
                let _ = file.tensor_raw_bytes(&t.name);
                let _ = file.tensor_as_f32(&t.name);
            }
        }
        let _ = quantize_safetensors_to_ahsq(bytes, QuantizeOptions::default());
    }

    /// Exercises every public read path on a successfully loaded `.ahsq` model.
    fn exercise_ahsq(bytes: &[u8]) {
        if let Ok(model) = AhsqModel::load(bytes) {
            let _ = model.inspect_summary();
            for l in model.quantized_layers() {
                if l.rows <= 1 << 12 {
                    let x = vec![0.5_f32; l.rows];
                    let _ = model.forward_linear(&l.name, &x, 1);
                }
            }
            for p in model.preserved_tensors() {
                let _ = model.preserved_tensor_f32(&p.name);
                let _ = p.to_f32();
            }
        }
    }

    #[test]
    fn exhaustive_truncation_and_byte_flip_fuzz_never_panics() {
        let w16 = encode_f16_le(&DenseMatF32::deterministic_init(4, 6, 1).data);
        let w32 = encode_f32_le(&DenseMatF32::deterministic_init(5, 3, 2).data);
        let ids: Vec<u8> = (0..4u64).flat_map(|v| v.to_le_bytes()).collect();
        let st = encode_safetensors(&[
            ("a.weight", TensorDType::F16, &[4, 6], &w16),
            ("b.weight", TensorDType::F32, &[5, 3], &w32),
            ("ids", TensorDType::I64, &[4], &ids),
            ("flag", TensorDType::Bool, &[], &[1]),
        ]);
        let (ahsq_bytes, _) =
            quantize_safetensors_to_ahsq(&st, QuantizeOptions::with_group_size(Some(5))).unwrap();
        let (ahsq_pt, _) = quantize_safetensors_to_ahsq(&st, QuantizeOptions::default()).unwrap();

        for (label, base) in [
            ("safetensors", &st),
            ("ahsq-group", &ahsq_bytes),
            ("ahsq", &ahsq_pt),
        ] {
            let is_st = *label == *"safetensors";
            let run = |buf: &[u8]| {
                if is_st {
                    exercise_safetensors(buf)
                } else {
                    exercise_ahsq(buf)
                }
            };

            // (a) truncate at every length.
            for len in 0..=base.len() {
                assert_no_panic(format!("{label} truncated to {len}"), || run(&base[..len]));
            }

            // (b) flip every byte of the header/manifest region and a sample of payload bytes.
            let header_end = if is_st {
                8 + u64::from_le_bytes(base[..8].try_into().unwrap()) as usize
            } else {
                16 + u64::from_le_bytes(base[8..16].try_into().unwrap()) as usize + 8
            };
            let sample_step = ((base.len() - header_end) / 64).max(1);
            let positions: Vec<usize> = (0..header_end)
                .chain((header_end..base.len()).step_by(sample_step))
                .collect();
            for pos in positions {
                for mask in [0x01u8, 0x80, 0xFF] {
                    let mut buf = base.to_vec();
                    buf[pos] ^= mask;
                    assert_no_panic(format!("{label} byte {pos} ^ {mask:#x}"), || run(&buf));
                }
            }
        }
    }
}
