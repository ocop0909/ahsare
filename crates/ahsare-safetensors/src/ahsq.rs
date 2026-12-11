//! Persistent `.ahsq` quantized model format for Ahsare 1.58-bit ternary weights
//! and verbatim preserved non-2D tensors.

use std::collections::{BTreeMap, HashSet};
use std::fmt::Write as _;

use ahsare_matrix::{BitMat158, DenseMatF32, MatrixError};
use serde_json::{json, Value};

use crate::{
    QuantizedLayerStats, QuantizedModelReport, SafeTensorError, SafeTensorFile, TensorDType,
    TensorInfo, MAX_HEADER_LEN,
};

/// 8-byte magic header identifying an Ahsare `.ahsq` quantized model archive.
pub const AHSQ_MAGIC: &[u8; 8] = b"AHSQ\x01\x00\x00\x00";

const VAL_BATCH: usize = 4;

/// Manifest version written by this crate (adds the optional `model_config` section).
pub const AHSQ_MANIFEST_VERSION: u64 = 2;

/// Version of the embedded [`AhsqModelConfig`] layout.
pub const AHSQ_MODEL_CONFIG_VERSION: u32 = 1;

const CFG_KEYS: [&str; 8] = [
    "ahsare.config_version",
    "ahsare.num_heads",
    "ahsare.num_kv_heads",
    "ahsare.head_dim",
    "ahsare.rope_theta",
    "ahsare.rms_eps",
    "ahsare.max_seq_len",
    "ahsare.dim",
];

/// Explicit attention/positional configuration embedded in an `.ahsq` model (manifest v2).
///
/// The same hidden width fits many attention layouts, so the head layout is recorded rather
/// than guessed from tensor shapes.
#[derive(Debug, Clone, PartialEq)]
pub struct AhsqModelConfig {
    /// Layout version of this config block ([`AHSQ_MODEL_CONFIG_VERSION`]).
    pub config_version: u32,
    /// Number of query attention heads.
    pub num_heads: usize,
    /// Number of key/value heads (equal to `num_heads` for plain multi-head attention).
    pub num_kv_heads: usize,
    /// Per-head dimension (`dim / num_heads`).
    pub head_dim: usize,
    /// RoPE rotary base frequency.
    pub rope_theta: f32,
    /// RMSNorm epsilon.
    pub rms_eps: f32,
    /// Maximum sequence length the KV-cache is sized for.
    pub max_seq_len: usize,
}

impl AhsqModelConfig {
    /// Checks the structural invariants of the config (independent of any tensor shapes).
    pub fn validate(&self) -> Result<(), SafeTensorError> {
        let bad = |m: String| Err(SafeTensorError::InvalidModelConfig(m));
        if self.config_version != AHSQ_MODEL_CONFIG_VERSION {
            return bad(format!(
                "unsupported model config version {}",
                self.config_version
            ));
        }
        if self.num_heads == 0 || self.num_kv_heads == 0 || self.head_dim == 0 {
            return bad("num_heads, num_kv_heads and head_dim must be positive".into());
        }
        if self.num_kv_heads > self.num_heads || !self.num_heads.is_multiple_of(self.num_kv_heads) {
            return bad(format!(
                "num_heads ({}) must be a multiple of num_kv_heads ({})",
                self.num_heads, self.num_kv_heads
            ));
        }
        if self.max_seq_len == 0 {
            return bad("max_seq_len must be positive".into());
        }
        if !self.rope_theta.is_finite() || self.rope_theta <= 0.0 {
            return bad(format!("invalid rope_theta: {}", self.rope_theta));
        }
        if !self.rms_eps.is_finite() || self.rms_eps <= 0.0 {
            return bad(format!("invalid rms_eps: {}", self.rms_eps));
        }
        Ok(())
    }

    /// Serializes the config as the manifest `model_config` JSON object.
    pub fn to_json(&self) -> Value {
        json!({
            "config_version": self.config_version,
            "num_heads": self.num_heads,
            "num_kv_heads": self.num_kv_heads,
            "head_dim": self.head_dim,
            "rope_theta": self.rope_theta,
            "rms_eps": self.rms_eps,
            "max_seq_len": self.max_seq_len,
        })
    }

    /// Parses and validates a manifest `model_config` JSON object.
    pub fn from_json(value: &Value) -> Result<Self, SafeTensorError> {
        let obj = value.as_object().ok_or_else(|| {
            SafeTensorError::InvalidModelConfig("model_config must be a JSON object".into())
        })?;
        let uint = |k: &str| -> Result<usize, SafeTensorError> {
            obj.get(k)
                .and_then(Value::as_u64)
                .and_then(|v| usize::try_from(v).ok())
                .ok_or_else(|| {
                    SafeTensorError::InvalidModelConfig(format!(
                        "model_config.{k} missing or not an unsigned integer"
                    ))
                })
        };
        let float = |k: &str| -> Result<f32, SafeTensorError> {
            obj.get(k)
                .and_then(Value::as_f64)
                .map(|v| v as f32)
                .ok_or_else(|| {
                    SafeTensorError::InvalidModelConfig(format!(
                        "model_config.{k} missing or not a number"
                    ))
                })
        };
        let cfg = Self {
            config_version: u32::try_from(uint("config_version")?).map_err(|_| {
                SafeTensorError::InvalidModelConfig("config_version out of range".into())
            })?,
            num_heads: uint("num_heads")?,
            num_kv_heads: uint("num_kv_heads")?,
            head_dim: uint("head_dim")?,
            rope_theta: float("rope_theta")?,
            rms_eps: float("rms_eps")?,
            max_seq_len: uint("max_seq_len")?,
        };
        cfg.validate()?;
        Ok(cfg)
    }

    /// Encodes the config as `ahsare.*` safetensors `__metadata__` string entries.
    ///
    /// `dim` (the hidden width) is carried so a loader can cross-check it against tensor shapes.
    pub fn to_metadata(&self, dim: usize) -> BTreeMap<String, String> {
        let mut m = BTreeMap::new();
        m.insert(
            "ahsare.config_version".into(),
            self.config_version.to_string(),
        );
        m.insert("ahsare.num_heads".into(), self.num_heads.to_string());
        m.insert("ahsare.num_kv_heads".into(), self.num_kv_heads.to_string());
        m.insert("ahsare.head_dim".into(), self.head_dim.to_string());
        m.insert("ahsare.rope_theta".into(), self.rope_theta.to_string());
        m.insert("ahsare.rms_eps".into(), self.rms_eps.to_string());
        m.insert("ahsare.max_seq_len".into(), self.max_seq_len.to_string());
        m.insert("ahsare.dim".into(), dim.to_string());
        m
    }

    /// Reads a config from `ahsare.*` safetensors metadata. `Ok(None)` when no `ahsare.*`
    /// key is present; an error when the block is present but incomplete or invalid.
    pub fn from_metadata(meta: &BTreeMap<String, String>) -> Result<Option<Self>, SafeTensorError> {
        if !CFG_KEYS.iter().any(|k| meta.contains_key(*k)) {
            return Ok(None);
        }
        let get = |k: &str| -> Result<&String, SafeTensorError> {
            meta.get(k).ok_or_else(|| {
                SafeTensorError::InvalidModelConfig(format!("metadata key '{k}' is missing"))
            })
        };
        let parse_err = |k: &str| {
            SafeTensorError::InvalidModelConfig(format!("metadata key '{k}' is not a valid number"))
        };
        let uint = |k: &str| -> Result<usize, SafeTensorError> {
            get(k)?.parse::<usize>().map_err(|_| parse_err(k))
        };
        let float = |k: &str| -> Result<f32, SafeTensorError> {
            get(k)?.parse::<f32>().map_err(|_| parse_err(k))
        };
        let cfg = Self {
            config_version: u32::try_from(uint("ahsare.config_version")?).map_err(|_| {
                SafeTensorError::InvalidModelConfig("config_version out of range".into())
            })?,
            num_heads: uint("ahsare.num_heads")?,
            num_kv_heads: uint("ahsare.num_kv_heads")?,
            head_dim: uint("ahsare.head_dim")?,
            rope_theta: float("ahsare.rope_theta")?,
            rms_eps: float("ahsare.rms_eps")?,
            max_seq_len: uint("ahsare.max_seq_len")?,
        };
        cfg.validate()?;
        if let Some(dim) = meta.get("ahsare.dim") {
            let dim: usize = dim.parse().map_err(|_| parse_err("ahsare.dim"))?;
            if cfg.num_heads.checked_mul(cfg.head_dim) != Some(dim) {
                return Err(SafeTensorError::InvalidModelConfig(format!(
                    "num_heads ({}) * head_dim ({}) does not equal dim ({dim})",
                    cfg.num_heads, cfg.head_dim
                )));
            }
        }
        Ok(Some(cfg))
    }
}

/// Options controlling 1.58-bit quantization into `.ahsq`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct QuantizeOptions {
    /// Optional group size along row/weight elements for group-wise absmean scaling (`None` = per-tensor).
    pub group_size: Option<usize>,
    /// Case-insensitive tensor name substrings to preserve verbatim instead of quantizing.
    pub preserve_patterns: Vec<String>,
    /// Case-insensitive name substrings of 2-D float tensors to store as int8 with one `f32`
    /// scale per token instead (see [`INT8_SCALE_SUFFIX`]); takes priority over the other
    /// patterns. Empty by default; [`QuantizeOptions::with_int8_embeddings`] sets it.
    pub int8_patterns: Vec<String>,
    /// Width of quantized weights: ternary (default) or 4/8-bit integers in groups of
    /// `group_size` columns ([`crate::intq::DEFAULT_INT_GROUP_SIZE`] when unset).
    pub weight_bits: crate::intq::WeightBits,
}

/// Name suffix of the `f32` scale tensor stored next to an int8 tensor `name`: shape
/// `[rows, 1]` (one scale per row) or `[1, cols]` (one per column).
pub const INT8_SCALE_SUFFIX: &str = ".ahsare_int8_scale";

fn name_matches(patterns: &[String], tensor_name: &str) -> bool {
    let lower = tensor_name.to_ascii_lowercase();
    patterns
        .iter()
        .any(|p| !p.is_empty() && lower.contains(&p.to_ascii_lowercase()))
}

impl QuantizeOptions {
    /// Creates options with the given `group_size` and empty `preserve_patterns`.
    pub fn with_group_size(group_size: Option<usize>) -> Self {
        Self {
            group_size,
            preserve_patterns: Vec::new(),
            int8_patterns: Vec::new(),
            weight_bits: crate::intq::WeightBits::Ternary,
        }
    }

    /// Creates mixed-precision LLM defaults preserving embeddings, LM head, and norm tensors.
    pub fn llm_default() -> Self {
        Self {
            group_size: None,
            preserve_patterns: vec![
                "embed_tokens".into(),
                "lm_head".into(),
                "norm".into(),
                "layernorm".into(),
            ],
            int8_patterns: Vec::new(),
            weight_bits: crate::intq::WeightBits::Ternary,
        }
    }

    /// These options with quantized weights stored at `bits` (ternary, 8-bit or 4-bit).
    pub fn with_weight_bits(mut self, bits: crate::intq::WeightBits) -> Self {
        self.weight_bits = bits;
        self
    }

    /// These options with the token embedding table and LM head stored as int8 with one
    /// scale per token (a quarter of `f32`, half of `F16`/`BF16`).
    pub fn with_int8_embeddings(mut self) -> Self {
        self.int8_patterns = vec!["embed_tokens".into(), "lm_head".into()];
        self
    }

    /// Returns `true` if `tensor_name` matches any pattern in `int8_patterns` (case-insensitive).
    pub fn should_int8(&self, tensor_name: &str) -> bool {
        name_matches(&self.int8_patterns, tensor_name)
    }

    /// Returns `true` if `tensor_name` matches any pattern in `preserve_patterns` (case-insensitive).
    pub fn should_preserve(&self, tensor_name: &str) -> bool {
        name_matches(&self.preserve_patterns, tensor_name)
    }
}

/// Where the bytes of a loaded `.ahsq` file live: read into memory, or mapped from the file.
enum Backing {
    Owned(Vec<u8>),
    Mapped(memmap2::Mmap),
}

/// A whole model file image shared by every tensor loaded from it. It is either read into
/// memory ([`FileImage::from_vec`]) or memory-mapped ([`FileImage::map`]): a mapped image is
/// paged in from the file on demand, counts as reclaimable page cache rather than private
/// memory, and is shared by every process that maps the same file.
#[derive(Clone)]
pub struct FileImage(std::sync::Arc<Backing>);

impl FileImage {
    /// An image held in memory.
    pub fn from_vec(bytes: Vec<u8>) -> Self {
        Self(std::sync::Arc::new(Backing::Owned(bytes)))
    }

    /// Maps the file at `path` read-only. Empty files are read instead (they cannot be
    /// mapped on every platform). The file must not be truncated or rewritten while the
    /// image is alive: `.ahsq` files are written atomically (temp file + rename), which
    /// leaves an existing mapping untouched.
    pub fn map(path: &std::path::Path) -> std::io::Result<Self> {
        let file = std::fs::File::open(path)?;
        if file.metadata()?.len() == 0 {
            return Ok(Self::from_vec(Vec::new()));
        }
        // SAFETY: the mapping is read-only and only ever read as `&[u8]`; the documented
        // contract above (no in-place modification while mapped) rules out the data changing
        // underneath the borrow.
        let map = unsafe { memmap2::Mmap::map(&file)? };
        Ok(Self(std::sync::Arc::new(Backing::Mapped(map))))
    }

    /// `true` when the image is memory-mapped from a file.
    pub fn is_mapped(&self) -> bool {
        matches!(*self.0, Backing::Mapped(_))
    }
}

impl std::ops::Deref for FileImage {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        match &*self.0 {
            Backing::Owned(v) => v,
            Backing::Mapped(m) => m,
        }
    }
}

/// Bytes that are either owned or a range of a shared [`FileImage`], so tensors loaded from
/// one file share it instead of each holding a copy.
#[derive(Clone)]
pub struct SharedBytes {
    image: FileImage,
    start: usize,
    end: usize,
}

impl SharedBytes {
    /// Bytes `start..end` of `image` (panics if the range is out of bounds).
    pub fn range(image: &FileImage, start: usize, end: usize) -> Self {
        assert!(
            start <= end && end <= image.len(),
            "SharedBytes range out of bounds"
        );
        Self {
            image: image.clone(),
            start,
            end,
        }
    }

    /// `true` when these bytes are a view into `image` (no copy of their own).
    pub fn is_view_of(&self, image: &FileImage) -> bool {
        std::sync::Arc::ptr_eq(&self.image.0, &image.0)
    }
}

impl From<Vec<u8>> for SharedBytes {
    fn from(v: Vec<u8>) -> Self {
        let end = v.len();
        Self {
            image: FileImage::from_vec(v),
            start: 0,
            end,
        }
    }
}

impl std::ops::Deref for SharedBytes {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        &self.image[self.start..self.end]
    }
}

impl PartialEq for SharedBytes {
    fn eq(&self, other: &Self) -> bool {
        **self == **other
    }
}

impl Eq for SharedBytes {}

impl std::fmt::Debug for SharedBytes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        (**self).fmt(f)
    }
}

/// A 2D weight matrix quantized into 1.58-bit ternary `{-1, 0, +1}` format inside an [`AhsqModel`].
#[derive(Debug, Clone, PartialEq)]
pub struct AhsqQuantizedLayer {
    /// Fully qualified tensor name.
    pub name: String,
    /// Number of matrix rows (`M`).
    pub rows: usize,
    /// Number of matrix columns (`N`).
    pub cols: usize,
    /// Optional group size used for per-group scaling (`None` = single per-tensor scale).
    pub group_size: Option<usize>,
    /// Dequantization scales (`len == 1` when `group_size == None`, else `(rows * cols).div_ceil(g)`).
    pub scales: Vec<f32>,
    /// Packed 2-bit weights in `BitMat158` 64-col-blocked K-pair nibble layout.
    pub packed: SharedBytes,
}

/// A tensor (non-2D or preserved mixed-precision layer) stored verbatim in `.ahsq`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AhsqPreservedTensor {
    /// Fully qualified tensor name.
    pub name: String,
    /// Original element data type.
    pub dtype: TensorDType,
    /// Original tensor shape.
    pub shape: Vec<usize>,
    /// Verbatim raw little-endian payload bytes.
    pub raw_bytes: SharedBytes,
}

impl AhsqPreservedTensor {
    /// Decodes the preserved raw bytes (`F32`, `F16`, `BF16`, or `F64`) into row-major `Vec<f32>`.
    ///
    /// Integer and `BOOL` tensors (and byte buffers whose length is not a multiple of the
    /// element size) are never reinterpreted as floats: this method returns an empty vector
    /// for them. Use [`AhsqPreservedTensor::try_to_f32`] to receive the reason as an error.
    pub fn to_f32(&self) -> Vec<f32> {
        self.try_to_f32().unwrap_or_default()
    }

    /// Fallible variant of [`AhsqPreservedTensor::to_f32`].
    ///
    /// Returns [`SafeTensorError::NonFloatTensor`] for `BOOL`/integer dtypes.
    pub fn try_to_f32(&self) -> Result<Vec<f32>, SafeTensorError> {
        crate::decode_raw_to_f32(&self.name, &self.raw_bytes, self.dtype)
    }
}

/// Loaded persistent `.ahsq` quantized model supporting inspection and linear forward execution.
#[derive(Debug, Clone, PartialEq)]
pub struct AhsqModel {
    quantized: Vec<AhsqQuantizedLayer>,
    preserved: Vec<AhsqPreservedTensor>,
    payload_fnv64: u64,
    model_config: Option<AhsqModelConfig>,
}

impl AhsqModel {
    /// Explicit model config embedded in the archive (`None` for legacy v1 archives or
    /// archives quantized without one).
    pub fn model_config(&self) -> Option<&AhsqModelConfig> {
        self.model_config.as_ref()
    }

    /// Returns this model with `config` embedded (validated).
    pub fn with_model_config(mut self, config: AhsqModelConfig) -> Result<Self, SafeTensorError> {
        config.validate()?;
        self.model_config = Some(config);
        Ok(self)
    }

    /// Re-encodes this model as an `.ahsq` archive (current manifest version).
    pub fn to_bytes(&self) -> Result<Vec<u8>, SafeTensorError> {
        encode_ahsq(&self.quantized, &self.preserved, self.model_config.as_ref())
    }

    /// Parses, checksum-verifies, and validates an `.ahsq` binary buffer (the tensors are
    /// copied out of `bytes` into one buffer they share).
    pub fn load(bytes: &[u8]) -> Result<Self, SafeTensorError> {
        Self::load_owned(bytes.to_vec())
    }

    /// Like [`load`](Self::load), taking the file image by value: every tensor is a view into
    /// it, so the loaded model costs no memory beyond the file itself.
    pub fn load_owned(file: Vec<u8>) -> Result<Self, SafeTensorError> {
        Self::load_shared(&FileImage::from_vec(file))
    }

    /// Memory-maps the `.ahsq` file at `path` and loads it with every tensor a view into
    /// the mapping (see [`FileImage::map`]). The checksum is still verified.
    pub fn load_mmap(path: &std::path::Path) -> Result<Self, SafeTensorError> {
        let image = FileImage::map(path)
            .map_err(|e| SafeTensorError::Io(format!("{}: {e}", path.display())))?;
        Self::load_shared(&image)
    }

    /// Like [`load_owned`](Self::load_owned) for a file image the caller keeps a handle to.
    pub fn load_shared(file: &FileImage) -> Result<Self, SafeTensorError> {
        let bytes: &[u8] = file;
        if bytes.len() < 8 {
            return Err(SafeTensorError::InvalidAhsqFormat(
                "truncated AHSQ magic header".into(),
            ));
        }
        if &bytes[..8] != AHSQ_MAGIC {
            return Err(SafeTensorError::InvalidAhsqFormat(
                "invalid AHSQ magic bytes".into(),
            ));
        }
        if bytes.len() < 16 {
            return Err(SafeTensorError::InvalidAhsqFormat(
                "truncated AHSQ manifest length".into(),
            ));
        }

        let manifest_len_u64 = u64::from_le_bytes(bytes[8..16].try_into().expect("8 bytes"));
        if manifest_len_u64 == 0 || manifest_len_u64 > MAX_HEADER_LEN {
            return Err(SafeTensorError::InvalidHeaderLength(manifest_len_u64));
        }
        let manifest_len = usize::try_from(manifest_len_u64)
            .map_err(|_| SafeTensorError::InvalidHeaderLength(manifest_len_u64))?;
        let manifest_end = 16usize
            .checked_add(manifest_len)
            .ok_or(SafeTensorError::InvalidHeaderLength(manifest_len_u64))?;
        let payload_len_end = manifest_end
            .checked_add(8)
            .ok_or_else(|| SafeTensorError::InvalidAhsqFormat("manifest length overflow".into()))?;
        if payload_len_end > bytes.len() {
            return Err(SafeTensorError::InvalidAhsqFormat(
                "truncated AHSQ manifest or payload length".into(),
            ));
        }

        let manifest_bytes = &bytes[16..manifest_end];
        if std::str::from_utf8(manifest_bytes).is_err() {
            return Err(SafeTensorError::InvalidUtf8);
        }
        let root: Value = serde_json::from_slice(manifest_bytes)
            .map_err(|e| SafeTensorError::InvalidJson(e.to_string()))?;
        let obj = root.as_object().ok_or_else(|| {
            SafeTensorError::InvalidAhsqFormat("AHSQ manifest root must be a JSON object".into())
        })?;
        if let Some(dup) = crate::json_keys::find_duplicate_key(manifest_bytes) {
            return Err(SafeTensorError::DuplicateKey {
                context: dup.context,
                key: dup.key,
            });
        }

        if obj.get("format").and_then(Value::as_str) != Some("ahsq") {
            return Err(SafeTensorError::InvalidAhsqFormat(
                "missing or invalid manifest 'format'".into(),
            ));
        }
        let manifest_version = obj.get("version").and_then(Value::as_u64);
        if !matches!(manifest_version, Some(1) | Some(AHSQ_MANIFEST_VERSION)) {
            return Err(SafeTensorError::InvalidAhsqFormat(
                "unsupported AHSQ manifest version".into(),
            ));
        }
        let model_config = match obj.get("model_config") {
            None => None,
            Some(_) if manifest_version == Some(1) => {
                return Err(SafeTensorError::InvalidAhsqFormat(
                    "model_config is not allowed in a version 1 manifest".into(),
                ));
            }
            Some(v) => Some(AhsqModelConfig::from_json(v)?),
        };

        let payload_len_u64 = u64::from_le_bytes(
            bytes[manifest_end..payload_len_end]
                .try_into()
                .expect("8 bytes"),
        );
        let payload_len = usize::try_from(payload_len_u64).map_err(|_| {
            SafeTensorError::InvalidAhsqFormat("payload length overflows usize".into())
        })?;
        let expected_total = payload_len_end.checked_add(payload_len).ok_or_else(|| {
            SafeTensorError::InvalidAhsqFormat("AHSQ total length overflows usize".into())
        })?;
        if expected_total != bytes.len() {
            return Err(SafeTensorError::InvalidAhsqFormat(format!(
                "payload length mismatch: expected total {expected_total} bytes, got {}",
                bytes.len()
            )));
        }

        let payload = &bytes[payload_len_end..];
        let expected_fnv64 = obj
            .get("payload_fnv64")
            .and_then(Value::as_u64)
            .ok_or_else(|| {
                SafeTensorError::InvalidAhsqFormat("missing or invalid 'payload_fnv64'".into())
            })?;
        let actual_fnv64 = fnv1a_64(payload);
        if actual_fnv64 != expected_fnv64 {
            return Err(SafeTensorError::AhsqChecksumMismatch {
                expected: expected_fnv64,
                actual: actual_fnv64,
            });
        }

        let mut seen_names = HashSet::new();
        let mut ranges: Vec<(String, usize, usize)> = Vec::new();

        let q_arr = obj
            .get("quantized_layers")
            .and_then(Value::as_array)
            .ok_or_else(|| {
                SafeTensorError::InvalidAhsqFormat("missing 'quantized_layers' array".into())
            })?;
        let mut quantized = Vec::new();

        for entry in q_arr {
            let layer_obj = entry.as_object().ok_or_else(|| {
                SafeTensorError::InvalidAhsqFormat("quantized layer entry must be an object".into())
            })?;
            let name = json_str(layer_obj, "name")?.to_string();
            if !seen_names.insert(name.clone()) {
                return Err(SafeTensorError::InvalidAhsqFormat(format!(
                    "duplicate tensor name '{name}'"
                )));
            }
            let rows = json_usize(layer_obj, "rows")?;
            let cols = json_usize(layer_obj, "cols")?;
            let numel = rows.checked_mul(cols).ok_or_else(|| {
                SafeTensorError::InvalidAhsqFormat(format!(
                    "layer '{name}' dimensions {rows}x{cols} overflow usize"
                ))
            })?;

            let group_size = match layer_obj.get("group_size") {
                Some(Value::Null) | None => None,
                Some(v) => {
                    let g = v
                        .as_u64()
                        .and_then(|n| usize::try_from(n).ok())
                        .ok_or_else(|| {
                            SafeTensorError::InvalidAhsqFormat(format!(
                                "invalid 'group_size' for '{name}'"
                            ))
                        })?;
                    if g == 0 {
                        return Err(SafeTensorError::InvalidQuantizeOption(
                            "group_size must be >= 1".into(),
                        ));
                    }
                    Some(g)
                }
            };

            let scales_offset = json_usize(layer_obj, "scales_offset")?;
            let scales_len = json_usize(layer_obj, "scales_len")?;
            let packed_offset = json_usize(layer_obj, "packed_offset")?;
            let packed_len = json_usize(layer_obj, "packed_len")?;

            let expected_scales = expected_scale_count(numel, group_size);
            let expected_scales_bytes = expected_scales.checked_mul(4).ok_or_else(|| {
                SafeTensorError::InvalidAhsqFormat("scales byte length overflows usize".into())
            })?;
            if scales_len != expected_scales_bytes {
                return Err(SafeTensorError::InvalidAhsqFormat(format!(
                    "layer '{name}' scales_len mismatch: expected {expected_scales_bytes}, got {scales_len}"
                )));
            }
            let expected_packed = expected_packed_byte_len(rows, cols).ok_or_else(|| {
                SafeTensorError::InvalidAhsqFormat(format!(
                    "layer '{name}' packed byte length overflows usize"
                ))
            })?;
            if packed_len != expected_packed {
                return Err(SafeTensorError::InvalidAhsqFormat(format!(
                    "layer '{name}' packed_len mismatch: expected {expected_packed}, got {packed_len}"
                )));
            }

            let scales_end = check_payload_bounds(
                &format!("{name}.scales"),
                scales_offset,
                scales_len,
                payload.len(),
            )?;
            let packed_end = check_payload_bounds(
                &format!("{name}.packed"),
                packed_offset,
                packed_len,
                payload.len(),
            )?;
            ranges.push((format!("{name}.scales"), scales_offset, scales_end));
            ranges.push((format!("{name}.packed"), packed_offset, packed_end));

            let mut scales = Vec::with_capacity(expected_scales);
            let (scale_chunks, _) = payload[scales_offset..scales_end].as_chunks::<4>();
            for chunk in scale_chunks {
                scales.push(f32::from_le_bytes(*chunk));
            }
            let packed = SharedBytes::range(
                file,
                payload_len_end + packed_offset,
                payload_len_end + packed_end,
            );

            quantized.push(AhsqQuantizedLayer {
                name,
                rows,
                cols,
                group_size,
                scales,
                packed,
            });
        }

        let p_arr = obj
            .get("preserved_tensors")
            .and_then(Value::as_array)
            .ok_or_else(|| {
                SafeTensorError::InvalidAhsqFormat("missing 'preserved_tensors' array".into())
            })?;
        let mut preserved = Vec::new();

        for entry in p_arr {
            let p_obj = entry.as_object().ok_or_else(|| {
                SafeTensorError::InvalidAhsqFormat(
                    "preserved tensor entry must be an object".into(),
                )
            })?;
            let name = json_str(p_obj, "name")?.to_string();
            if !seen_names.insert(name.clone()) {
                return Err(SafeTensorError::InvalidAhsqFormat(format!(
                    "duplicate tensor name '{name}'"
                )));
            }
            let dtype = TensorDType::from_str_name(json_str(p_obj, "dtype")?)?;
            let shape_arr = p_obj
                .get("shape")
                .and_then(Value::as_array)
                .ok_or_else(|| {
                    SafeTensorError::InvalidAhsqFormat(format!(
                        "missing or invalid 'shape' for '{name}'"
                    ))
                })?;
            let mut shape = Vec::with_capacity(shape_arr.len());
            for item in shape_arr {
                let d = item
                    .as_u64()
                    .and_then(|n| usize::try_from(n).ok())
                    .ok_or_else(|| {
                        SafeTensorError::InvalidAhsqFormat(format!(
                            "invalid shape dimension for '{name}'"
                        ))
                    })?;
                shape.push(d);
            }
            let numel = shape
                .iter()
                .try_fold(1usize, |acc, &d| acc.checked_mul(d))
                .ok_or_else(|| {
                    SafeTensorError::InvalidAhsqFormat(format!(
                        "shape product overflows usize for '{name}'"
                    ))
                })?;
            let expected_bytes = numel.checked_mul(dtype.byte_size()).ok_or_else(|| {
                SafeTensorError::InvalidAhsqFormat(format!(
                    "byte size overflows usize for '{name}'"
                ))
            })?;

            let data_offset = json_usize(p_obj, "data_offset")?;
            let data_len = json_usize(p_obj, "data_len")?;
            if data_len != expected_bytes {
                return Err(SafeTensorError::ByteLengthMismatch {
                    name,
                    expected: expected_bytes,
                    found: data_len,
                });
            }
            let data_end = check_payload_bounds(&name, data_offset, data_len, payload.len())?;
            ranges.push((name.clone(), data_offset, data_end));

            preserved.push(AhsqPreservedTensor {
                name,
                dtype,
                shape,
                raw_bytes: SharedBytes::range(
                    file,
                    payload_len_end + data_offset,
                    payload_len_end + data_end,
                ),
            });
        }

        // Reject overlapping payload regions inside the AHSQ archive.
        ranges.sort_by_key(|(_, start, end)| (*start, *end));
        for pair in ranges.windows(2) {
            let (ref prev_name, prev_start, prev_end) = pair[0];
            let (ref next_name, next_start, next_end) = pair[1];
            if prev_end > next_start {
                return Err(SafeTensorError::OverlappingOffsets(format!(
                    "'{prev_name}' [{prev_start}, {prev_end}] overlaps '{next_name}' [{next_start}, {next_end}]"
                )));
            }
        }

        Ok(Self {
            quantized,
            preserved,
            payload_fnv64: expected_fnv64,
            model_config,
        })
    }

    /// FNV-1a 64-bit checksum of the archive payload, as recorded in its manifest.
    pub fn payload_fnv64(&self) -> u64 {
        self.payload_fnv64
    }

    /// Returns all quantized 2D layers in the archive.
    /// Splits the model into its quantized layers and preserved tensors without copying
    /// their payloads (used to build an inference runner that owns the weights).
    pub fn into_tensors(self) -> (Vec<AhsqQuantizedLayer>, Vec<AhsqPreservedTensor>) {
        (self.quantized, self.preserved)
    }

    pub fn quantized_layers(&self) -> &[AhsqQuantizedLayer] {
        &self.quantized
    }

    /// Returns all verbatim preserved tensors in the archive.
    pub fn preserved_tensors(&self) -> &[AhsqPreservedTensor] {
        &self.preserved
    }

    /// Looks up a quantized layer by its exact tensor name.
    pub fn get_quantized_layer(&self, name: &str) -> Option<&AhsqQuantizedLayer> {
        self.quantized.iter().find(|l| l.name == name)
    }

    /// Looks up a preserved tensor by its exact tensor name.
    pub fn get_preserved_tensor(&self, name: &str) -> Option<&AhsqPreservedTensor> {
        self.preserved.iter().find(|p| p.name == name)
    }

    /// Decodes a named preserved tensor into a row-major `Vec<f32>`.
    ///
    /// Fails with [`SafeTensorError::NonFloatTensor`] if the tensor is an integer or `BOOL` tensor.
    pub fn preserved_tensor_f32(&self, name: &str) -> Result<Vec<f32>, SafeTensorError> {
        self.get_preserved_tensor(name)
            .ok_or_else(|| SafeTensorError::TensorNotFound(name.to_string()))?
            .try_to_f32()
    }

    /// Executes `x[batch, rows] * W[rows, cols]` for the named quantized layer.
    ///
    /// Uses [`BitMat158::matmul_tmac_simd`] for per-tensor scaling (`group_size == None`)
    /// or exact group-scaled ternary accumulation when `group_size == Some(g)`.
    pub fn forward_linear(
        &self,
        layer_name: &str,
        x: &[f32],
        batch: usize,
    ) -> Result<Vec<f32>, SafeTensorError> {
        let layer = self
            .quantized
            .iter()
            .find(|l| l.name == layer_name)
            .ok_or_else(|| SafeTensorError::TensorNotFound(layer_name.to_string()))?;
        validate_layer_consistency(layer)?;

        let out_len = batch.checked_mul(layer.cols).ok_or_else(|| {
            SafeTensorError::Matrix(MatrixError::DimensionMismatch {
                expected: "non-overflowing output dimensions".into(),
                found: format!("{batch}x{}", layer.cols),
            })
        })?;
        let mut out = vec![0.0_f32; out_len];

        match layer.group_size {
            None => {
                let scale = layer.scales.first().copied().unwrap_or(0.0);
                let bitmat = BitMat158 {
                    rows: layer.rows,
                    cols: layer.cols,
                    scale,
                    packed: layer.packed.clone(),
                };
                bitmat.matmul_tmac_simd(x, batch, &mut out)?;
            }
            Some(group_size) => {
                group_scaled_matmul(
                    &layer.packed,
                    layer.rows,
                    layer.cols,
                    &layer.scales,
                    group_size,
                    x,
                    batch,
                    &mut out,
                )?;
            }
        }

        Ok(out)
    }

    /// Returns a human-readable summary of all quantized layers, preserved tensors, and packed sizes.
    pub fn inspect_summary(&self) -> String {
        let total_packed_bytes: usize = self
            .quantized
            .iter()
            .map(|l| l.packed.len() + l.scales.len() * std::mem::size_of::<f32>())
            .sum();
        let total_preserved_bytes: usize = self.preserved.iter().map(|p| p.raw_bytes.len()).sum();

        let mut s = String::new();
        let _ = writeln!(
            s,
            "AHSQ Model Summary: quantized_layers={}, preserved_tensors={}, payload_fnv64=0x{:016x}, total_packed_bytes={} B, total_preserved_bytes={} B",
            self.quantized.len(),
            self.preserved.len(),
            self.payload_fnv64,
            total_packed_bytes,
            total_preserved_bytes
        );
        for layer in &self.quantized {
            let group_desc = match layer.group_size {
                Some(g) => format!("group_size={g}"),
                None => "per-tensor".to_string(),
            };
            let _ = writeln!(
                s,
                "  [t158] {} shape=[{}, {}] {} scales={} packed={} B",
                layer.name,
                layer.rows,
                layer.cols,
                group_desc,
                layer.scales.len(),
                layer.packed.len()
            );
        }
        for tensor in &self.preserved {
            let _ = writeln!(
                s,
                "  [raw]  {} dtype={} shape={:?} bytes={} B",
                tensor.name,
                tensor.dtype.as_str(),
                tensor.shape,
                tensor.raw_bytes.len()
            );
        }
        s
    }
}

/// Quantizes every 2D tensor `[rows, cols]` in a `.safetensors` archive into 1.58-bit ternary weights,
/// preserves all non-2D tensors verbatim, encodes a checksum-verified `.ahsq` buffer, validates
/// [`AhsqModel::load`], and returns `(ahsq_bytes, report)`.
pub fn quantize_safetensors_to_ahsq(
    bytes: &[u8],
    opts: QuantizeOptions,
) -> Result<(Vec<u8>, QuantizedModelReport), SafeTensorError> {
    if opts.group_size == Some(0) {
        return Err(SafeTensorError::InvalidQuantizeOption(
            "group_size must be >= 1".into(),
        ));
    }

    let file = SafeTensorFile::parse(bytes)?;
    let mut acc = QuantizeReportAccumulator {
        model_config: AhsqModelConfig::from_metadata(file.metadata())?,
        ..Default::default()
    };

    for (idx, info) in file.tensors().iter().enumerate() {
        let source_bytes = info.data_offsets.1 - info.data_offsets.0;
        acc.total_source_bytes += source_bytes;

        if let Some(pair) = int8_tensor(&file, info, &opts)? {
            acc.preserved_tensors.extend(pair);
            continue;
        }
        if !is_quantizable(info, &opts) {
            acc.preserved_tensors.push(preserve_tensor(&file, info)?);
            continue;
        }

        acc.quantize_layer(&file, info, idx, &opts)?;
    }

    acc.finalize(bytes.len())
}

/// Returns `true` if `info` is a 2D floating-point tensor that `opts` does not ask to preserve.
///
/// Integer and `BOOL` tensors are never quantizable, whatever their shape.
///
/// The decision depends only on the header (rank, dtype, name), never on tensor data, so it is
/// made before any buffer is allocated. Zero-element tensors (a zero axis) stay quantizable:
/// they round-trip as empty layers and their working set is computed (and budgeted) like any other.
pub(crate) fn is_quantizable(info: &TensorInfo, opts: &QuantizeOptions) -> bool {
    info.shape.len() == 2 && info.dtype.is_float() && !opts.should_preserve(&info.name)
}

/// Default ceiling, in bytes, for the simultaneously live working buffers of one layer's
/// validation + quantization step.
pub(crate) const DEFAULT_LAYER_MEMORY_BUDGET_BYTES: usize = 8 << 30;

/// Total bytes of every buffer alive at the same time while one `rows x cols` layer is
/// validated and quantized, computed with checked arithmetic (`None` on overflow).
///
/// Counted: the f32 copy of the weights, the validation input (`VAL_BATCH x rows`), both
/// validation outputs (`VAL_BATCH x cols`), the ternary `i8` staging buffer (group-wise only),
/// the packed ternary weights (upper bound of one byte per element) and the scales.
pub(crate) fn layer_working_bytes(
    rows: usize,
    cols: usize,
    group_size: Option<usize>,
) -> Option<usize> {
    const F32: usize = std::mem::size_of::<f32>();
    let elems = rows.checked_mul(cols)?;
    let weights = elems.checked_mul(F32)?;
    let x = VAL_BATCH.checked_mul(rows)?.checked_mul(F32)?;
    let y = VAL_BATCH
        .checked_mul(cols)?
        .checked_mul(F32)?
        .checked_mul(2)?;
    let packed = elems;
    let (staging, scales) = match group_size {
        None => (0, F32),
        Some(g) => (elems, elems.div_ceil(g.max(1)).checked_mul(F32)?),
    };
    weights
        .checked_add(x)?
        .checked_add(y)?
        .checked_add(packed)?
        .checked_add(staging)?
        .checked_add(scales)
}

/// Rejects a layer whose working set would exceed `budget` bytes (or overflow `usize`).
/// Pure arithmetic: nothing is allocated before this check passes.
pub(crate) fn check_layer_budget(
    name: &str,
    rows: usize,
    cols: usize,
    group_size: Option<usize>,
    budget: usize,
) -> Result<usize, SafeTensorError> {
    match layer_working_bytes(rows, cols, group_size) {
        Some(bytes) if bytes <= budget => Ok(bytes),
        Some(bytes) => Err(SafeTensorError::InvalidTensorSpec {
            name: name.to_string(),
            detail: format!(
                "quantizing shape [{rows}, {cols}] needs {bytes} bytes of working memory, over the {budget} byte budget"
            ),
        }),
        None => Err(SafeTensorError::InvalidTensorSpec {
            name: name.to_string(),
            detail: format!(
                "working memory for shape [{rows}, {cols}] overflows the address space"
            ),
        }),
    }
}

/// Stores a 2-D float tensor `opts` asks for as int8 plus its `f32` scales (symmetric absmax
/// per token: per row for an embedding table `[vocab, dim]`, per column for a projection such
/// as the LM head `[dim, vocab]`). `None` when the tensor is not selected.
pub(crate) fn int8_tensor(
    file: &SafeTensorFile<'_>,
    info: &TensorInfo,
    opts: &QuantizeOptions,
) -> Result<Option<[AhsqPreservedTensor; 2]>, SafeTensorError> {
    if !(opts.should_int8(&info.name) && info.shape.len() == 2 && info.dtype.is_float()) {
        return Ok(None);
    }
    let (rows, cols) = (info.shape[0], info.shape[1]);
    let values =
        crate::decode_raw_to_f32(&info.name, file.tensor_raw_bytes(&info.name)?, info.dtype)?;
    let per_row = info.name.to_ascii_lowercase().contains("embed");
    let scale_of = |absmax: f32| if absmax > 0.0 { absmax / 127.0 } else { 0.0 };
    let scales: Vec<f32> = if per_row {
        (0..rows)
            .map(|r| {
                scale_of(
                    values[r * cols..(r + 1) * cols]
                        .iter()
                        .fold(0.0_f32, |m, &x| m.max(x.abs())),
                )
            })
            .collect()
    } else {
        let mut absmax = vec![0.0_f32; cols];
        for row in values.chunks_exact(cols.max(1)) {
            for (m, &x) in absmax.iter_mut().zip(row) {
                *m = m.max(x.abs());
            }
        }
        absmax.into_iter().map(scale_of).collect()
    };
    let mut q = Vec::with_capacity(values.len());
    for (i, &x) in values.iter().enumerate() {
        let scale = if per_row {
            scales[i / cols]
        } else {
            scales[i % cols]
        };
        let v = if scale > 0.0 {
            (x / scale).round().clamp(-127.0, 127.0) as i8
        } else {
            0
        };
        q.push(v as u8);
    }
    let scale_bytes: Vec<u8> = scales.iter().flat_map(|s| s.to_le_bytes()).collect();
    Ok(Some([
        AhsqPreservedTensor {
            name: info.name.clone(),
            dtype: TensorDType::I8,
            shape: info.shape.clone(),
            raw_bytes: q.into(),
        },
        AhsqPreservedTensor {
            name: format!("{}{INT8_SCALE_SUFFIX}", info.name),
            dtype: TensorDType::F32,
            shape: if per_row {
                vec![rows, 1]
            } else {
                vec![1, cols]
            },
            raw_bytes: scale_bytes.into(),
        },
    ]))
}

/// Copies `info`'s raw bytes verbatim, keeping its true dtype and shape.
pub(crate) fn preserve_tensor(
    file: &SafeTensorFile<'_>,
    info: &TensorInfo,
) -> Result<AhsqPreservedTensor, SafeTensorError> {
    Ok(AhsqPreservedTensor {
        name: info.name.clone(),
        dtype: info.dtype,
        shape: info.shape.clone(),
        raw_bytes: file.tensor_raw_bytes(&info.name)?.to_vec().into(),
    })
}

#[derive(Default)]
pub(crate) struct QuantizeReportAccumulator {
    pub(crate) model_config: Option<AhsqModelConfig>,
    pub(crate) quantized_layers: Vec<AhsqQuantizedLayer>,
    pub(crate) preserved_tensors: Vec<AhsqPreservedTensor>,
    pub(crate) layer_stats: Vec<QuantizedLayerStats>,
    pub(crate) total_source_bytes: usize,
    pub(crate) quantized_weight_bytes: usize,
    pub(crate) total_fp32_bytes: usize,
    pub(crate) total_t158_bytes: usize,
    pub(crate) max_single_layer_f32_bytes: usize,
    pub(crate) max_single_layer_eval_bytes: usize,
    pub(crate) min_cosine_sim: Option<f64>,
    pub(crate) sum_mae: f64,
    pub(crate) sum_rmse: f64,
    pub(crate) max_abs_err: f64,
}

impl QuantizeReportAccumulator {
    /// Quantizes the 2-D float tensor `info` at the width `opts` asks for, with validation,
    /// and records it.
    pub(crate) fn quantize_layer(
        &mut self,
        file: &SafeTensorFile<'_>,
        info: &TensorInfo,
        idx: usize,
        opts: &QuantizeOptions,
    ) -> Result<(), SafeTensorError> {
        let source_bytes = info.data_offsets.1 - info.data_offsets.0;
        if opts.weight_bits.int_bits().is_some() {
            let (pair, stats, eval_bytes) = quantize_and_validate_int_layer(file, info, idx, opts)?;
            self.record_stats(source_bytes, &stats, eval_bytes);
            self.layer_stats.push(stats);
            self.preserved_tensors.extend(pair);
            return Ok(());
        }
        let (layer, stats, eval_bytes) = quantize_and_validate_layer(file, info, idx, opts)?;
        self.record_quantized(source_bytes, layer, stats, eval_bytes);
        Ok(())
    }

    fn record_stats(
        &mut self,
        source_bytes: usize,
        stats: &QuantizedLayerStats,
        eval_bytes: usize,
    ) {
        self.quantized_weight_bytes += source_bytes;
        self.total_fp32_bytes += stats.fp32_bytes;
        self.total_t158_bytes += stats.t158_bytes;
        self.max_single_layer_f32_bytes = self.max_single_layer_f32_bytes.max(stats.fp32_bytes);
        self.max_single_layer_eval_bytes = self.max_single_layer_eval_bytes.max(eval_bytes);
        self.min_cosine_sim = Some(match self.min_cosine_sim {
            Some(prev) => prev.min(stats.cosine_sim_tmac_vs_dense),
            None => stats.cosine_sim_tmac_vs_dense,
        });
        self.sum_mae += stats.mae;
        self.sum_rmse += stats.rmse;
        self.max_abs_err = self.max_abs_err.max(stats.max_abs_err);
    }

    pub(crate) fn record_quantized(
        &mut self,
        source_bytes: usize,
        q_layer: AhsqQuantizedLayer,
        stats: QuantizedLayerStats,
        eval_bytes: usize,
    ) {
        self.record_stats(source_bytes, &stats, eval_bytes);
        self.layer_stats.push(stats);
        self.quantized_layers.push(q_layer);
    }

    pub(crate) fn finalize(
        self,
        input_working_bytes: usize,
    ) -> Result<(Vec<u8>, QuantizedModelReport), SafeTensorError> {
        let ahsq_bytes = encode_ahsq(
            &self.quantized_layers,
            &self.preserved_tensors,
            self.model_config.as_ref(),
        )?;

        // Verify encoded archive reloads cleanly with matching layer/tensor counts and checksum.
        let reloaded = AhsqModel::load(&ahsq_bytes)?;
        if reloaded.quantized_layers().len() != self.quantized_layers.len()
            || reloaded.preserved_tensors().len() != self.preserved_tensors.len()
        {
            return Err(SafeTensorError::InvalidAhsqFormat(
                "reloaded AHSQ tensor counts do not match encoded counts".into(),
            ));
        }

        let (min_cosine_opt, mae_opt, rmse_opt, max_abs_opt, overall_ram_reduction, coverage_pct) =
            if self.layer_stats.is_empty() {
                (None, None, None, None, 0.0, 0.0)
            } else {
                let n = self.layer_stats.len() as f64;
                let ram_red = if self.total_t158_bytes == 0 {
                    0.0
                } else {
                    self.total_fp32_bytes as f64 / self.total_t158_bytes as f64
                };
                let cov = if self.total_source_bytes == 0 {
                    0.0
                } else {
                    (self.quantized_weight_bytes as f64 / self.total_source_bytes as f64) * 100.0
                };
                (
                    self.min_cosine_sim,
                    Some(self.sum_mae / n),
                    Some(self.sum_rmse / n),
                    Some(self.max_abs_err),
                    ram_red,
                    cov,
                )
            };

        let estimated_peak_ram_bytes = input_working_bytes
            .saturating_add(self.max_single_layer_f32_bytes)
            .saturating_add(self.max_single_layer_eval_bytes)
            .saturating_add(self.total_t158_bytes);

        let report = QuantizedModelReport {
            layers: self.layer_stats,
            total_source_bytes: self.total_source_bytes,
            total_fp32_bytes: self.total_fp32_bytes,
            total_t158_bytes: self.total_t158_bytes,
            overall_ram_reduction_vs_fp32: overall_ram_reduction,
            min_cosine_sim: min_cosine_opt,
            mae: mae_opt,
            rmse: rmse_opt,
            max_abs_err: max_abs_opt,
            quantized_coverage_pct: coverage_pct,
            preserved_tensors: self.preserved_tensors.len(),
            estimated_peak_ram_bytes,
        };

        Ok((ahsq_bytes, report))
    }
}

/// Processes a single 2D layer inside its own scope so temporary `Vec<f32>` and `DenseMatF32`
/// validation buffers drop immediately before moving on to the next layer.
pub(crate) fn quantize_and_validate_layer(
    file: &SafeTensorFile<'_>,
    info: &TensorInfo,
    idx: usize,
    opts: &QuantizeOptions,
) -> Result<(AhsqQuantizedLayer, QuantizedLayerStats, usize), SafeTensorError> {
    quantize_and_validate_layer_with_budget(
        file,
        info,
        idx,
        opts,
        DEFAULT_LAYER_MEMORY_BUDGET_BYTES,
    )
}

/// Same as [`quantize_and_validate_layer`] with an explicit working-memory budget in bytes.
pub(crate) fn quantize_and_validate_layer_with_budget(
    file: &SafeTensorFile<'_>,
    info: &TensorInfo,
    idx: usize,
    opts: &QuantizeOptions,
    budget: usize,
) -> Result<(AhsqQuantizedLayer, QuantizedLayerStats, usize), SafeTensorError> {
    if opts.group_size == Some(0) {
        return Err(SafeTensorError::InvalidQuantizeOption(
            "group_size must be >= 1".into(),
        ));
    }
    if info.shape.len() != 2 {
        return Err(SafeTensorError::InvalidTensorSpec {
            name: info.name.clone(),
            detail: format!(
                "only 2D tensors can be quantized, got shape {:?}",
                info.shape
            ),
        });
    }
    let rows = info.shape[0];
    let cols = info.shape[1];
    check_layer_budget(&info.name, rows, cols, opts.group_size, budget)?;
    let f32_weights = file.tensor_as_f32(&info.name)?;
    if let Some(index) = f32_weights.iter().position(|w| !w.is_finite()) {
        return Err(SafeTensorError::NonFiniteWeight {
            name: info.name.clone(),
            index,
        });
    }
    let dense = DenseMatF32::new(rows, cols, f32_weights)?;
    let fp32_bytes = dense.memory_bytes();

    let x =
        DenseMatF32::deterministic_init(VAL_BATCH, rows, 0x5A17_0001u64.wrapping_add(idx as u64))
            .data;
    let mut y_dense = vec![0.0_f32; VAL_BATCH * cols];
    let mut y_quant = vec![0.0_f32; VAL_BATCH * cols];
    dense.matmul(&x, VAL_BATCH, &mut y_dense)?;
    if y_dense.iter().any(|v| !v.is_finite()) {
        return Err(SafeTensorError::Matrix(MatrixError::NonFinite(format!(
            "dense validation output of '{}' overflows f32",
            info.name
        ))));
    }

    let (scales, packed, t158_bytes) = match opts.group_size {
        None => {
            let bitmat = BitMat158::from_f32_absmean(&dense.data, rows, cols)?;
            bitmat.matmul_tmac_simd(&x, VAL_BATCH, &mut y_quant)?;
            let bytes = bitmat.memory_bytes();
            (vec![bitmat.scale], bitmat.packed, bytes)
        }
        Some(group_size) => {
            let (scales, q) = quantize_groupwise_ternary(&dense.data, group_size);
            let bitmat = BitMat158::from_ternary_i8(&q, rows, cols, 1.0)?;
            group_scaled_matmul(
                &bitmat.packed,
                rows,
                cols,
                &scales,
                group_size,
                &x,
                VAL_BATCH,
                &mut y_quant,
            )?;
            let bytes = bitmat.packed.len() + scales.len() * std::mem::size_of::<f32>();
            (scales, bitmat.packed, bytes)
        }
    };

    let (cosine_sim_tmac_vs_dense, mae, rmse, max_abs_err) = error_metrics(&y_dense, &y_quant);
    let eval_bytes = (x.len() + y_dense.len() + y_quant.len()) * std::mem::size_of::<f32>();

    let source_bytes = info.data_offsets.1 - info.data_offsets.0;
    let ram_reduction_vs_fp32 = if t158_bytes == 0 {
        0.0
    } else {
        fp32_bytes as f64 / t158_bytes as f64
    };

    let stats = QuantizedLayerStats {
        name: info.name.clone(),
        shape: info.shape.clone(),
        source_dtype: info.dtype,
        source_bytes,
        fp32_bytes,
        t158_bytes,
        ram_reduction_vs_fp32,
        cosine_sim_tmac_vs_dense,
        mae,
        rmse,
        max_abs_err,
    };

    let layer = AhsqQuantizedLayer {
        name: info.name.clone(),
        rows,
        cols,
        group_size: opts.group_size,
        scales,
        packed: packed.into(),
    };

    Ok((layer, stats, eval_bytes))
}

/// 4/8-bit counterpart of [`quantize_and_validate_layer`]: quantizes `info` in groups (see
/// [`crate::intq`]) and checks the stored layer against the dense weights on a fixed probe,
/// through the same kernel inference uses.
pub(crate) fn quantize_and_validate_int_layer(
    file: &SafeTensorFile<'_>,
    info: &TensorInfo,
    idx: usize,
    opts: &QuantizeOptions,
) -> Result<([AhsqPreservedTensor; 2], QuantizedLayerStats, usize), SafeTensorError> {
    let bits = opts.weight_bits.int_bits().ok_or_else(|| {
        SafeTensorError::InvalidQuantizeOption("integer quantization needs 4 or 8 bits".into())
    })?;
    if info.shape.len() != 2 {
        return Err(SafeTensorError::InvalidTensorSpec {
            name: info.name.clone(),
            detail: format!(
                "only 2D tensors can be quantized, got shape {:?}",
                info.shape
            ),
        });
    }
    let (rows, cols) = (info.shape[0], info.shape[1]);
    let group = opts
        .group_size
        .unwrap_or(crate::intq::DEFAULT_INT_GROUP_SIZE);
    check_layer_budget(
        &info.name,
        rows,
        cols,
        Some(group),
        DEFAULT_LAYER_MEMORY_BUDGET_BYTES,
    )?;
    let weights = file.tensor_as_f32(&info.name)?;
    let pair = crate::intq::quantize_group_int(&info.name, &weights, rows, cols, bits, group)?;
    let mat = crate::intq::GroupIntMat::new(&pair[0], &pair[1], rows, cols)?;
    let dense = DenseMatF32::new(rows, cols, weights)?;
    let x =
        DenseMatF32::deterministic_init(VAL_BATCH, rows, 0x5A17_0001u64.wrapping_add(idx as u64))
            .data;
    let mut y_dense = vec![0.0_f32; VAL_BATCH * cols];
    let mut y_quant = vec![0.0_f32; VAL_BATCH * cols];
    dense.matmul(&x, VAL_BATCH, &mut y_dense)?;
    if y_dense.iter().any(|v| !v.is_finite()) {
        return Err(SafeTensorError::Matrix(MatrixError::NonFinite(format!(
            "dense validation output of '{}' overflows f32",
            info.name
        ))));
    }
    for (xb, yb) in x
        .chunks_exact(rows.max(1))
        .zip(y_quant.chunks_exact_mut(cols.max(1)))
    {
        mat.matvec(xb, yb)?;
    }
    let (cosine_sim_tmac_vs_dense, mae, rmse, max_abs_err) = error_metrics(&y_dense, &y_quant);
    let fp32_bytes = dense.memory_bytes();
    let stored = mat.bytes();
    let stats = QuantizedLayerStats {
        name: info.name.clone(),
        shape: info.shape.clone(),
        source_dtype: info.dtype,
        source_bytes: info.data_offsets.1 - info.data_offsets.0,
        fp32_bytes,
        t158_bytes: stored,
        ram_reduction_vs_fp32: if stored == 0 {
            0.0
        } else {
            fp32_bytes as f64 / stored as f64
        },
        cosine_sim_tmac_vs_dense,
        mae,
        rmse,
        max_abs_err,
    };
    let eval_bytes = (x.len() + y_dense.len() + y_quant.len()) * std::mem::size_of::<f32>();
    Ok((pair, stats, eval_bytes))
}

/// Group-wise absmean ternary quantization; `group_size` must be at least 1.
fn quantize_groupwise_ternary(weights: &[f32], group_size: usize) -> (Vec<f32>, Vec<i8>) {
    if weights.is_empty() || group_size == 0 {
        return (Vec::new(), Vec::new());
    }
    let num_groups = weights.len().div_ceil(group_size);
    let mut scales = Vec::with_capacity(num_groups);
    let mut q = Vec::with_capacity(weights.len());

    for chunk in weights.chunks(group_size) {
        let sum_abs: f64 = chunk.iter().map(|&w| (w as f64).abs()).sum();
        let absmean = (sum_abs / chunk.len() as f64) as f32;
        scales.push(absmean);
        if absmean == 0.0 {
            q.resize(q.len() + chunk.len(), 0i8);
        } else {
            // For subnormal `absmean` the reciprocal overflows to infinity (turning every
            // non-zero weight into +-1), so fall back to a true division in that case.
            let inv_scale = 1.0 / absmean;
            for &w in chunk {
                let ratio = if inv_scale.is_finite() {
                    w * inv_scale
                } else {
                    w / absmean
                };
                q.push(ratio.round().clamp(-1.0, 1.0) as i8);
            }
        }
    }

    (scales, q)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn group_scaled_matmul(
    packed: &[u8],
    rows: usize,
    cols: usize,
    scales: &[f32],
    group_size: usize,
    x: &[f32],
    batch: usize,
    out: &mut [f32],
) -> Result<(), SafeTensorError> {
    let expected_x = batch.checked_mul(rows).ok_or_else(|| {
        SafeTensorError::Matrix(MatrixError::DimensionMismatch {
            expected: "non-overflowing input dimensions".into(),
            found: format!("{batch}x{rows}"),
        })
    })?;
    if x.len() != expected_x {
        return Err(SafeTensorError::Matrix(MatrixError::DimensionMismatch {
            expected: format!("x.len() == {expected_x} ({batch}x{rows})"),
            found: x.len().to_string(),
        }));
    }
    let expected_out = batch.checked_mul(cols).ok_or_else(|| {
        SafeTensorError::Matrix(MatrixError::DimensionMismatch {
            expected: "non-overflowing output dimensions".into(),
            found: format!("{batch}x{cols}"),
        })
    })?;
    if out.len() != expected_out {
        return Err(SafeTensorError::Matrix(MatrixError::DimensionMismatch {
            expected: format!("out.len() == {expected_out} ({batch}x{cols})"),
            found: out.len().to_string(),
        }));
    }

    out.fill(0.0);
    if batch == 0 || rows == 0 || cols == 0 {
        return Ok(());
    }

    let row_pairs = rows.div_ceil(2);
    let num_blocks = cols.div_ceil(64);
    // Scales of the columns of one 64-column block, for the two rows of a row pair.
    let (mut sc0, mut sc1) = ([0f32; 64], [0f32; 64]);

    for b in 0..batch {
        let x_row = &x[b * rows..(b + 1) * rows];
        let out_row = &mut out[b * cols..(b + 1) * cols];

        for blk in 0..num_blocks {
            let blk_col_start = blk * 64;
            let blk_cols = (cols - blk_col_start).min(64);
            let blk_bytes = blk_cols.div_ceil(2);
            let blk_off = (blk * 32) * row_pairs;

            for gp in 0..row_pairs {
                let r0 = gp * 2;
                let r1 = r0 + 1;
                let x0 = x_row[r0];
                let x1 = if r1 < rows { x_row[r1] } else { 0.0 };
                if x0 == 0.0 && x1 == 0.0 {
                    continue;
                }
                let pair_slice = &packed[blk_off + gp * blk_bytes..blk_off + (gp + 1) * blk_bytes];
                let (lo_cols, hi_cols) =
                    out_row[blk_col_start..blk_col_start + blk_cols].split_at_mut(blk_bytes);
                // One scale per row across the whole block (groups of 64+ aligned with it):
                // a 16-entry table of `x0*s0*q0 + x1*s1*q1` per nibble, as in T-MAC.
                let base0 = r0 * cols + blk_col_start;
                let base1 = r1 * cols + blk_col_start;
                let uniform = |base: usize| base / group_size == (base + blk_cols - 1) / group_size;
                if uniform(base0) && (r1 >= rows || uniform(base1)) {
                    let a0 = x0 * scales[base0 / group_size];
                    let a1 = if r1 < rows {
                        x1 * scales[base1 / group_size]
                    } else {
                        0.0
                    };
                    let mut t = [0f32; 16];
                    for (n, v) in t.iter_mut().enumerate() {
                        let q = &PAIR_DECODE[n];
                        *v = a0 * q[0] + a1 * q[1];
                    }
                    for (i, &byte) in pair_slice.iter().enumerate() {
                        lo_cols[i] += t[(byte & 0x0F) as usize];
                        if let Some(o) = hi_cols.get_mut(i) {
                            *o += t[(byte >> 4) as usize];
                        }
                    }
                    continue;
                }
                fill_group_scales(
                    scales,
                    r0 * cols + blk_col_start,
                    group_size,
                    &mut sc0[..blk_cols],
                );
                if r1 < rows {
                    fill_group_scales(
                        scales,
                        r1 * cols + blk_col_start,
                        group_size,
                        &mut sc1[..blk_cols],
                    );
                } else {
                    sc1.fill(0.0);
                }
                for (i, &byte) in pair_slice.iter().enumerate() {
                    let q = &PAIR_DECODE[byte as usize];
                    lo_cols[i] += x0 * sc0[i] * q[0] + x1 * sc1[i] * q[1];
                    if let Some(o) = hi_cols.get_mut(i) {
                        let j = blk_bytes + i;
                        *o += x0 * sc0[j] * q[2] + x1 * sc1[j] * q[3];
                    }
                }
            }
        }
    }

    Ok(())
}

/// `out[i] = scales[(base + i) / group_size]`, stepping through the groups without dividing.
#[inline]
fn fill_group_scales(scales: &[f32], base: usize, group_size: usize, out: &mut [f32]) {
    let (mut idx, mut rem) = (base / group_size, base % group_size);
    for o in out.iter_mut() {
        *o = scales[idx];
        rem += 1;
        if rem == group_size {
            rem = 0;
            idx += 1;
        }
    }
}

/// Ternary values of one packed byte: `[row0 col_lo, row1 col_lo, row0 col_hi, row1 col_hi]`.
static PAIR_DECODE: [[f32; 4]; 256] = {
    let mut t = [[0f32; 4]; 256];
    let mut b = 0;
    while b < 256 {
        let byte = b as u8;
        let (lo, hi) = (byte & 0x0F, byte >> 4);
        t[b] = [
            decode_2bit(lo & 0b11) as f32,
            decode_2bit((lo >> 2) & 0b11) as f32,
            decode_2bit(hi & 0b11) as f32,
            decode_2bit((hi >> 2) & 0b11) as f32,
        ];
        b += 1;
    }
    t
};

#[inline]
const fn decode_2bit(code: u8) -> i8 {
    match code {
        0b01 => 1,
        0b10 => -1,
        _ => 0,
    }
}

pub(crate) fn encode_ahsq(
    quantized: &[AhsqQuantizedLayer],
    preserved: &[AhsqPreservedTensor],
    model_config: Option<&AhsqModelConfig>,
) -> Result<Vec<u8>, SafeTensorError> {
    let mut payload = Vec::new();
    let mut q_entries = Vec::with_capacity(quantized.len());
    let mut p_entries = Vec::with_capacity(preserved.len());

    for layer in quantized {
        let scales_offset = payload.len();
        for &s in &layer.scales {
            payload.extend_from_slice(&s.to_le_bytes());
        }
        let scales_len = payload.len() - scales_offset;

        let packed_offset = payload.len();
        payload.extend_from_slice(&layer.packed);
        let packed_len = payload.len() - packed_offset;

        q_entries.push(json!({
            "name": layer.name,
            "rows": layer.rows,
            "cols": layer.cols,
            "group_size": layer.group_size,
            "scales_offset": scales_offset,
            "scales_len": scales_len,
            "packed_offset": packed_offset,
            "packed_len": packed_len,
        }));
    }

    for tensor in preserved {
        let data_offset = payload.len();
        payload.extend_from_slice(&tensor.raw_bytes);
        let data_len = payload.len() - data_offset;

        p_entries.push(json!({
            "name": tensor.name,
            "dtype": tensor.dtype.as_str(),
            "shape": tensor.shape,
            "data_offset": data_offset,
            "data_len": data_len,
        }));
    }

    let payload_fnv64 = fnv1a_64(&payload);
    let mut manifest_json = json!({
        "format": "ahsq",
        "version": AHSQ_MANIFEST_VERSION,
        "payload_fnv64": payload_fnv64,
        "quantized_layers": q_entries,
        "preserved_tensors": p_entries,
    });
    if let Some(cfg) = model_config {
        cfg.validate()?;
        manifest_json["model_config"] = cfg.to_json();
    }
    let manifest = serde_json::to_vec(&manifest_json)
        .map_err(|e| SafeTensorError::InvalidJson(e.to_string()))?;

    let manifest_len_u64 = u64::try_from(manifest.len())
        .map_err(|_| SafeTensorError::InvalidAhsqFormat("manifest length overflows u64".into()))?;
    if manifest_len_u64 > MAX_HEADER_LEN {
        return Err(SafeTensorError::InvalidHeaderLength(manifest_len_u64));
    }

    let payload_len_u64 = u64::try_from(payload.len())
        .map_err(|_| SafeTensorError::InvalidAhsqFormat("payload length overflows u64".into()))?;

    let mut out = Vec::with_capacity(8 + 8 + manifest.len() + 8 + payload.len());
    out.extend_from_slice(AHSQ_MAGIC);
    out.extend_from_slice(&manifest_len_u64.to_le_bytes());
    out.extend_from_slice(&manifest);
    out.extend_from_slice(&payload_len_u64.to_le_bytes());
    out.extend_from_slice(&payload);
    Ok(out)
}

#[inline]
fn fnv1a_64(data: &[u8]) -> u64 {
    const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const FNV_PRIME: u64 = 0x0100_0000_01b3;
    let mut hash = FNV_OFFSET_BASIS;
    for &b in data {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

#[inline]
fn expected_scale_count(numel: usize, group_size: Option<usize>) -> usize {
    match group_size {
        None => 1,
        Some(g) => {
            if numel == 0 {
                0
            } else {
                numel.div_ceil(g)
            }
        }
    }
}

/// Packed byte length of the 64-column-blocked K-pair layout, or `None` on `usize` overflow.
fn expected_packed_byte_len(rows: usize, cols: usize) -> Option<usize> {
    if rows == 0 || cols == 0 {
        return Some(0);
    }
    let row_pairs = rows.div_ceil(2);
    let num_blocks = cols.div_ceil(64);
    let last_blk_cols = cols - (num_blocks - 1) * 64;
    let last_blk_bytes = last_blk_cols.div_ceil(2);
    (num_blocks - 1)
        .checked_mul(32)?
        .checked_add(last_blk_bytes)?
        .checked_mul(row_pairs)
}

/// Verifies that a (possibly hand-built) layer has consistent dimensions, scale count and
/// packed length so that matmul kernels can index it without going out of bounds.
fn validate_layer_consistency(layer: &AhsqQuantizedLayer) -> Result<(), SafeTensorError> {
    let bad = |detail: String| {
        SafeTensorError::InvalidAhsqFormat(format!("layer '{}' {detail}", layer.name))
    };
    if layer.group_size == Some(0) {
        return Err(SafeTensorError::InvalidQuantizeOption(
            "group_size must be >= 1".into(),
        ));
    }
    let numel = layer.rows.checked_mul(layer.cols).ok_or_else(|| {
        bad(format!(
            "dimensions {}x{} overflow usize",
            layer.rows, layer.cols
        ))
    })?;
    let expected_scales = expected_scale_count(numel, layer.group_size);
    if layer.scales.len() != expected_scales {
        return Err(bad(format!(
            "has {} scales, expected {expected_scales}",
            layer.scales.len()
        )));
    }
    let expected_packed = expected_packed_byte_len(layer.rows, layer.cols)
        .ok_or_else(|| bad("packed byte length overflows usize".into()))?;
    if layer.packed.len() != expected_packed {
        return Err(bad(format!(
            "has {} packed bytes, expected {expected_packed}",
            layer.packed.len()
        )));
    }
    Ok(())
}

fn check_payload_bounds(
    name: &str,
    offset: usize,
    len: usize,
    payload_len: usize,
) -> Result<usize, SafeTensorError> {
    let end = offset
        .checked_add(len)
        .ok_or_else(|| SafeTensorError::InvalidOffsets {
            name: name.to_string(),
            start: offset,
            end: usize::MAX,
            payload_len,
        })?;
    if end > payload_len {
        return Err(SafeTensorError::InvalidOffsets {
            name: name.to_string(),
            start: offset,
            end,
            payload_len,
        });
    }
    Ok(end)
}

fn json_str<'a>(
    obj: &'a serde_json::Map<String, Value>,
    key: &str,
) -> Result<&'a str, SafeTensorError> {
    obj.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| SafeTensorError::InvalidAhsqFormat(format!("missing or non-string '{key}'")))
}

fn json_usize(obj: &serde_json::Map<String, Value>, key: &str) -> Result<usize, SafeTensorError> {
    obj.get(key)
        .and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok())
        .ok_or_else(|| {
            SafeTensorError::InvalidAhsqFormat(format!("missing or invalid integer '{key}'"))
        })
}

pub(crate) fn error_metrics(reference: &[f32], approx: &[f32]) -> (f64, f64, f64, f64) {
    debug_assert_eq!(reference.len(), approx.len());
    if reference.is_empty() {
        return (1.0, 0.0, 0.0, 0.0);
    }

    let mut dot = 0.0_f64;
    let mut na = 0.0_f64;
    let mut nb = 0.0_f64;
    let mut sum_abs = 0.0_f64;
    let mut sum_sq = 0.0_f64;
    let mut max_abs = 0.0_f64;

    for (&r, &a) in reference.iter().zip(approx.iter()) {
        let rf = r as f64;
        let af = a as f64;
        dot += rf * af;
        na += rf * rf;
        nb += af * af;
        let diff = (rf - af).abs();
        sum_abs += diff;
        sum_sq += diff * diff;
        if diff > max_abs {
            max_abs = diff;
        }
    }

    let cosine = if na == 0.0 || nb == 0.0 {
        if na == 0.0 && nb == 0.0 {
            1.0
        } else {
            0.0
        }
    } else {
        dot / (na.sqrt() * nb.sqrt())
    };
    let n = reference.len() as f64;
    let mae = sum_abs / n;
    let rmse = (sum_sq / n).sqrt();
    (cosine, mae, rmse, max_abs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{encode_safetensors, TensorDType};

    #[test]
    fn group_scaled_matmul_matches_naive_reference_unaligned_dims() {
        // 13: scales change inside a 64-column block; 64/128 on 128 columns: one scale per
        // block (table path); 64 on 67 columns: both paths in one matrix.
        for (rows, cols, group_size) in [(37, 67, 13), (37, 128, 64), (36, 128, 128), (37, 67, 64)]
        {
            check_group_scaled_matmul(rows, cols, group_size);
        }
    }

    fn check_group_scaled_matmul(rows: usize, cols: usize, group_size: usize) {
        let batch = 3usize;

        let weights = DenseMatF32::deterministic_init(rows, cols, 1337).data;
        let mut raw = Vec::with_capacity(weights.len() * 4);
        for &w in &weights {
            raw.extend_from_slice(&w.to_le_bytes());
        }
        let st = encode_safetensors(&[("w", TensorDType::F32, &[rows, cols], &raw)]);

        let (ahsq_bytes, report) =
            quantize_safetensors_to_ahsq(&st, QuantizeOptions::with_group_size(Some(group_size)))
                .unwrap();
        assert_eq!(report.layers.len(), 1);
        let model = AhsqModel::load(&ahsq_bytes).unwrap();
        let layer = &model.quantized_layers()[0];
        assert_eq!(layer.scales.len(), (rows * cols).div_ceil(group_size));

        let x = DenseMatF32::deterministic_init(batch, rows, 42).data;
        let actual = model.forward_linear("w", &x, batch).unwrap();

        // Compute naive reference directly from quantized scales + unpacked ternary weights.
        let bitmat = BitMat158 {
            rows,
            cols,
            scale: 1.0,
            packed: layer.packed.clone(),
        };
        let mut expected = vec![0.0_f32; batch * cols];
        for b in 0..batch {
            for r in 0..rows {
                let xv = x[b * rows + r];
                for c in 0..cols {
                    let q = bitmat.get(r, c) as f32;
                    let s = layer.scales[(r * cols + c) / group_size];
                    expected[b * cols + c] += xv * q * s;
                }
            }
        }

        for (a, e) in actual.iter().zip(expected.iter()) {
            assert!((a - e).abs() < 1e-4, "mismatch: actual={a}, expected={e}");
        }
    }

    #[test]
    fn ahsq_load_rejects_truncated_and_corrupted_archives() {
        assert!(matches!(
            AhsqModel::load(b"AHSQ").unwrap_err(),
            SafeTensorError::InvalidAhsqFormat(_)
        ));
        assert!(matches!(
            AhsqModel::load(b"AHSQ\x01\x00\x00\x00").unwrap_err(),
            SafeTensorError::InvalidAhsqFormat(_)
        ));

        let mut zero_manifest = Vec::new();
        zero_manifest.extend_from_slice(AHSQ_MAGIC);
        zero_manifest.extend_from_slice(&0u64.to_le_bytes());
        assert_eq!(
            AhsqModel::load(&zero_manifest).unwrap_err(),
            SafeTensorError::InvalidHeaderLength(0)
        );
    }

    #[test]
    fn quantize_options_preserve_patterns_and_preserved_tensor_f32_decode() {
        let default_opts = QuantizeOptions::default();
        assert!(default_opts.preserve_patterns.is_empty());
        assert!(!default_opts.should_preserve("model.embed_tokens.weight"));

        let llm_opts = QuantizeOptions::llm_default();
        assert!(llm_opts.should_preserve("model.embed_tokens.weight"));
        assert!(llm_opts.should_preserve("MODEL.EMBED_TOKENS.WEIGHT"));
        assert!(llm_opts.should_preserve("lm_head.weight"));
        assert!(llm_opts.should_preserve("model.layers.0.input_layernorm.weight"));
        assert!(llm_opts.should_preserve("model.norm.weight"));
        assert!(!llm_opts.should_preserve("model.layers.0.mlp.gate_proj.weight"));

        let vals = [1.0_f32, -2.5, 0.25, 4.0];
        let raw_f32 = crate::encode_f32_le(&vals);
        let raw_f16 = crate::encode_f16_le(&vals);
        let raw_bf16 = crate::encode_bf16_le(&vals);

        let st = encode_safetensors(&[
            ("t_f32", TensorDType::F32, &[4], &raw_f32),
            ("t_f16", TensorDType::F16, &[2, 2], &raw_f16),
            ("t_bf16", TensorDType::BF16, &[4], &raw_bf16),
        ]);
        let mut opts = QuantizeOptions::default();
        opts.preserve_patterns.push("t_f16".into());

        let (ahsq_bytes, report) = quantize_safetensors_to_ahsq(&st, opts).unwrap();
        assert_eq!(report.preserved_tensors, 3);
        assert!(report.layers.is_empty());

        let model = AhsqModel::load(&ahsq_bytes).unwrap();
        assert_eq!(model.preserved_tensor_f32("t_f32").unwrap(), vals);
        assert_eq!(model.preserved_tensor_f32("t_f16").unwrap(), vals);
        assert_eq!(model.preserved_tensor_f32("t_bf16").unwrap(), vals);
        assert!(matches!(
            model.preserved_tensor_f32("missing").unwrap_err(),
            SafeTensorError::TensorNotFound(_)
        ));
    }

    /// Assembles an `.ahsq` buffer from manifest fields (everything after `payload_fnv64`) and a payload.
    fn build_ahsq(manifest_tail: &str, payload: &[u8]) -> Vec<u8> {
        let manifest = format!(
            r#"{{"format":"ahsq","version":1,"payload_fnv64":{},{manifest_tail}}}"#,
            fnv1a_64(payload)
        );
        let mut out = Vec::new();
        out.extend_from_slice(AHSQ_MAGIC);
        out.extend_from_slice(&(manifest.len() as u64).to_le_bytes());
        out.extend_from_slice(manifest.as_bytes());
        out.extend_from_slice(&(payload.len() as u64).to_le_bytes());
        out.extend_from_slice(payload);
        out
    }

    fn preserved_entry(name: &str, dtype: &str, shape: &str, offset: usize, len: usize) -> String {
        format!(
            r#"{{"name":"{name}","dtype":"{dtype}","shape":{shape},"data_offset":{offset},"data_len":{len}}}"#
        )
    }

    #[test]
    fn legacy_manifest_with_float_dtypes_still_loads_and_decodes() {
        // Hand-written exactly like the original writer did: dtype stored as a plain string.
        let mut payload = Vec::new();
        payload.extend_from_slice(&crate::encode_f16_le(&[1.0, -2.0]));
        payload.extend_from_slice(&crate::encode_bf16_le(&[0.5, 4.0]));
        payload.extend_from_slice(&crate::encode_f32_le(&[3.0]));
        let tail = format!(
            r#""quantized_layers":[],"preserved_tensors":[{},{},{}]"#,
            preserved_entry("h", "F16", "[2]", 0, 4),
            preserved_entry("b", "BF16", "[2]", 4, 4),
            preserved_entry("f", "F32", "[]", 8, 4),
        );
        let model = AhsqModel::load(&build_ahsq(&tail, &payload)).unwrap();
        assert_eq!(model.preserved_tensor_f32("h").unwrap(), vec![1.0, -2.0]);
        assert_eq!(model.preserved_tensor_f32("b").unwrap(), vec![0.5, 4.0]);
        assert_eq!(model.preserved_tensor_f32("f").unwrap(), vec![3.0]);
    }

    #[test]
    fn integer_dtypes_roundtrip_through_ahsq_bytes_exactly() {
        for dtype in TensorDType::ALL {
            let numel = 5usize;
            let raw: Vec<u8> = (0..numel * dtype.byte_size())
                .map(|i| (i * 13 + 1) as u8)
                .collect();
            let st = encode_safetensors(&[("t", dtype, &[numel], &raw)]);
            let (ahsq_bytes, _) =
                quantize_safetensors_to_ahsq(&st, QuantizeOptions::default()).unwrap();
            let model = AhsqModel::load(&ahsq_bytes).unwrap();
            let p = model.get_preserved_tensor("t").unwrap();
            assert_eq!((p.dtype, &p.raw_bytes[..]), (dtype, raw.as_slice()));
            // Re-encoding the loaded model reproduces the identical archive.
            let again =
                encode_ahsq(model.quantized_layers(), model.preserved_tensors(), None).unwrap();
            assert_eq!(again, ahsq_bytes, "{}", dtype.as_str());
        }
    }

    #[test]
    fn loader_rejects_duplicate_names_and_duplicate_json_keys() {
        let payload = [0u8; 8];
        // Two preserved tensors with the same name.
        let tail = format!(
            r#""quantized_layers":[],"preserved_tensors":[{},{}]"#,
            preserved_entry("x", "U8", "[4]", 0, 4),
            preserved_entry("x", "U8", "[4]", 4, 4),
        );
        assert!(matches!(
            AhsqModel::load(&build_ahsq(&tail, &payload)).unwrap_err(),
            SafeTensorError::InvalidAhsqFormat(m) if m.contains("duplicate tensor name")
        ));

        // A quantized layer and a preserved tensor sharing a name.
        let mut p = crate::encode_f32_le(&[0.5]);
        p.extend_from_slice(&[0u8; 4]);
        let tail = format!(
            r#""quantized_layers":[{{"name":"x","rows":0,"cols":0,"group_size":null,"scales_offset":0,"scales_len":4,"packed_offset":4,"packed_len":0}}],"preserved_tensors":[{}]"#,
            preserved_entry("x", "U8", "[4]", 4, 4),
        );
        assert!(matches!(
            AhsqModel::load(&build_ahsq(&tail, &p)).unwrap_err(),
            SafeTensorError::InvalidAhsqFormat(m) if m.contains("duplicate tensor name")
        ));

        // The same JSON key twice inside one entry (last one would silently win in serde_json::Value).
        let tail = r#""quantized_layers":[],"preserved_tensors":[{"name":"x","dtype":"U8","shape":[4],"data_offset":0,"data_offset":4,"data_len":4}]"#;
        assert!(matches!(
            AhsqModel::load(&build_ahsq(tail, &payload)).unwrap_err(),
            SafeTensorError::DuplicateKey { key, .. } if key == "data_offset"
        ));
        // Duplicated top-level manifest key.
        let tail = r#""quantized_layers":[],"preserved_tensors":[],"preserved_tensors":[]"#;
        assert!(matches!(
            AhsqModel::load(&build_ahsq(tail, &[])).unwrap_err(),
            SafeTensorError::DuplicateKey { key, .. } if key == "preserved_tensors"
        ));
    }

    #[test]
    fn loader_rejects_overlapping_out_of_range_and_overflowing_regions() {
        let payload = [7u8; 8];
        let overlap = format!(
            r#""quantized_layers":[],"preserved_tensors":[{},{}]"#,
            preserved_entry("a", "U8", "[4]", 0, 4),
            preserved_entry("b", "U8", "[4]", 2, 4),
        );
        assert!(matches!(
            AhsqModel::load(&build_ahsq(&overlap, &payload)).unwrap_err(),
            SafeTensorError::OverlappingOffsets(_)
        ));
        let identical = format!(
            r#""quantized_layers":[],"preserved_tensors":[{},{}]"#,
            preserved_entry("a", "U8", "[4]", 0, 4),
            preserved_entry("b", "U8", "[4]", 0, 4),
        );
        assert!(matches!(
            AhsqModel::load(&build_ahsq(&identical, &payload)).unwrap_err(),
            SafeTensorError::OverlappingOffsets(_)
        ));
        // Zero-length tensors may sit at region boundaries and inside none of them.
        let adjacent = format!(
            r#""quantized_layers":[],"preserved_tensors":[{},{},{},{}]"#,
            preserved_entry("a", "U8", "[4]", 0, 4),
            preserved_entry("e", "U8", "[0]", 4, 0),
            preserved_entry("b", "U8", "[4]", 4, 4),
            preserved_entry("e2", "I64", "[2,0]", 8, 0),
        );
        assert_eq!(
            AhsqModel::load(&build_ahsq(&adjacent, &payload))
                .unwrap()
                .preserved_tensors()
                .len(),
            4
        );
        // Beyond the payload, and offset + len overflowing usize.
        for (offset, len) in [
            (6usize, 4usize),
            (9, 0),
            (usize::MAX, 1),
            (usize::MAX - 1, 4),
        ] {
            let tail = format!(
                r#""quantized_layers":[],"preserved_tensors":[{}]"#,
                preserved_entry("a", "U8", &format!("[{len}]"), offset, len),
            );
            assert!(
                matches!(
                    AhsqModel::load(&build_ahsq(&tail, &payload)).unwrap_err(),
                    SafeTensorError::InvalidOffsets { .. }
                ),
                "offset {offset} len {len}"
            );
        }
        // data_len inconsistent with shape * dtype size.
        let mismatch = format!(
            r#""quantized_layers":[],"preserved_tensors":[{}]"#,
            preserved_entry("a", "I32", "[2]", 0, 4),
        );
        assert!(matches!(
            AhsqModel::load(&build_ahsq(&mismatch, &payload)).unwrap_err(),
            SafeTensorError::ByteLengthMismatch {
                expected: 8,
                found: 4,
                ..
            }
        ));
        // Shape product overflow.
        let shape_overflow = format!(
            r#""quantized_layers":[],"preserved_tensors":[{}]"#,
            preserved_entry("a", "U8", "[4294967296,4294967296,2]", 0, 0),
        );
        assert!(matches!(
            AhsqModel::load(&build_ahsq(&shape_overflow, &payload)).unwrap_err(),
            SafeTensorError::InvalidAhsqFormat(_)
        ));
        // Unknown dtype string.
        let unknown = format!(
            r#""quantized_layers":[],"preserved_tensors":[{}]"#,
            preserved_entry("a", "F8", "[1]", 0, 1),
        );
        assert!(matches!(
            AhsqModel::load(&build_ahsq(&unknown, &payload)).unwrap_err(),
            SafeTensorError::UnsupportedDType(_)
        ));
    }

    #[test]
    fn loader_validates_scale_counts_packed_lengths_and_zero_dimensions() {
        let payload = vec![0u8; 64];
        let layer = |rows: usize, cols: usize, group: &str, sl: usize, pl: usize| {
            format!(
                r#""quantized_layers":[{{"name":"l","rows":{rows},"cols":{cols},"group_size":{group},"scales_offset":0,"scales_len":{sl},"packed_offset":32,"packed_len":{pl}}}],"preserved_tensors":[]"#
            )
        };
        // 4x8 per-tensor: 1 scale (4 bytes), packed = 2 row pairs * 4 bytes = 8.
        assert!(AhsqModel::load(&build_ahsq(&layer(4, 8, "null", 4, 8), &payload)).is_ok());
        // Wrong scale byte count / packed length.
        for tail in [
            layer(4, 8, "null", 8, 8),
            layer(4, 8, "null", 4, 7),
            layer(4, 8, "4", 4, 8),
            layer(4, 8, "4", 4 * 8, 9),
            layer(4, 8, "0", 4, 8),
            layer(4, 8, "-1", 4, 8),
            layer(usize::MAX, 2, "null", 4, 8),
        ] {
            assert!(
                AhsqModel::load(&build_ahsq(&tail, &payload)).is_err(),
                "{tail}"
            );
        }
        // Group-wise: 4x8 = 32 elements, group 5 -> 7 scales = 28 bytes.
        assert!(AhsqModel::load(&build_ahsq(&layer(4, 8, "5", 28, 8), &payload)).is_ok());
        // Zero rows or columns: no packed bytes; per-tensor keeps one scale, grouped has none.
        for (r, c) in [(0usize, 8usize), (4, 0), (0, 0)] {
            let model = AhsqModel::load(&build_ahsq(&layer(r, c, "null", 4, 0), &payload)).unwrap();
            let out = model.forward_linear("l", &vec![1.0; 3 * r], 3).unwrap();
            assert_eq!(out, vec![0.0; 3 * c]);
            let grouped = AhsqModel::load(&build_ahsq(&layer(r, c, "3", 0, 0), &payload)).unwrap();
            assert_eq!(
                grouped.forward_linear("l", &vec![1.0; 3 * r], 3).unwrap(),
                vec![0.0; 3 * c]
            );
        }
        // Huge claimed dimension with zero columns costs nothing and does not panic.
        let huge = layer(1 << 60, 0, "null", 4, 0);
        let m = AhsqModel::load(&build_ahsq(&huge, &payload)).unwrap();
        assert!(
            m.forward_linear("l", &[], 0).is_err()
                || m.forward_linear("l", &[], 0).unwrap().is_empty()
        );
        assert!(m.forward_linear("l", &[], 2).is_err());
    }

    #[test]
    fn forward_linear_rejects_inconsistent_hand_built_layers_instead_of_panicking() {
        let good = AhsqQuantizedLayer {
            name: "l".into(),
            rows: 4,
            cols: 8,
            group_size: Some(5),
            scales: vec![1.0; 7],
            packed: vec![0u8; 8].into(),
        };
        let make = |layer: AhsqQuantizedLayer| AhsqModel {
            quantized: vec![layer],
            preserved: Vec::new(),
            payload_fnv64: 0,
            model_config: None,
        };
        let x = vec![1.0_f32; 4];
        assert!(make(good.clone()).forward_linear("l", &x, 1).is_ok());

        let mut short_scales = good.clone();
        short_scales.scales.truncate(3);
        let mut short_packed = good.clone();
        short_packed.packed = short_packed.packed[..2].to_vec().into();
        let mut zero_group = good.clone();
        zero_group.group_size = Some(0);
        let mut overflow_dims = good.clone();
        overflow_dims.rows = usize::MAX;
        overflow_dims.cols = 2;
        let mut no_scale = good.clone();
        no_scale.group_size = None;
        no_scale.scales.clear();
        for (label, bad) in [
            ("short scales", short_scales),
            ("short packed", short_packed),
            ("zero group", zero_group),
            ("overflowing dims", overflow_dims),
            ("per-tensor without scale", no_scale),
        ] {
            assert!(
                make(bad).forward_linear("l", &x, 1).is_err(),
                "{label} must be an error"
            );
        }
    }

    #[test]
    fn preserved_to_f32_never_decodes_integer_bytes_as_floats() {
        let ints = AhsqPreservedTensor {
            name: "ids".into(),
            dtype: TensorDType::U32,
            shape: vec![2],
            raw_bytes: vec![0, 0, 0x80, 0x3F, 1, 0, 0, 0].into(),
        };
        // Raw bytes that would decode to 1.0 as F32 must not be exposed as floats.
        assert!(ints.to_f32().is_empty());
        assert_eq!(
            ints.try_to_f32().unwrap_err(),
            SafeTensorError::NonFloatTensor {
                name: "ids".into(),
                dtype: "U32".into()
            }
        );
        let as_f32 = AhsqPreservedTensor {
            dtype: TensorDType::F32,
            ..ints.clone()
        };
        assert_eq!(as_f32.to_f32(), vec![1.0, f32::from_bits(1)]);
        let misaligned = AhsqPreservedTensor {
            raw_bytes: vec![0; 7].into(),
            ..as_f32
        };
        assert!(misaligned.try_to_f32().is_err());
        assert!(misaligned.to_f32().is_empty());
    }
}
