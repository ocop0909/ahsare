//! Import of Hugging Face Llama-family checkpoints (`LlamaForCausalLM`, `MistralForCausalLM`).
//!
//! A checkpoint directory holds `config.json` plus `model.safetensors` or a sharded
//! `model.safetensors.index.json`. This project's runner stores every linear weight as
//! `[in, out]`; Hugging Face's `nn.Linear` stores `[out, in]`. The import therefore, tensor by
//! tensor and straight from the memory-mapped shards (the model is never held as `f32`):
//!
//! * transposes every projection and `lm_head` (`[out, in]` -> `[in, out]`);
//! * permutes the output columns of `q_proj` / `k_proj` from Hugging Face's `rotate_half`
//!   RoPE pairs `(i, i + head_dim/2)` to the runner's interleaved pairs `(2i, 2i + 1)`.
//!   Attention scores are dot products over the head dimension, so permuting `q` and `k` the
//!   same way leaves them unchanged while the rotation pairs line up with the runner's RoPE;
//! * derives `lm_head.weight` from `embed_tokens` when `tie_word_embeddings` is set;
//! * embeds the config (`ahsare.*` metadata) so `infer` needs no flags.
//!
//! Checkpoints this importer cannot reproduce faithfully (attention or MLP biases, RoPE
//! scaling, other activations, other architectures, pre-quantized weights) are refused with an
//! error naming the offending field.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::ahsq::{
    int8_tensor, is_quantizable, quantize_and_validate_layer, AhsqPreservedTensor, FileImage,
    QuantizeOptions, QuantizeReportAccumulator,
};
use crate::sharded::{parse_weight_map_by_shard, resolve_safe_shard_path};
use crate::transformer::{TransformerConfig, TransformerRunner};
use crate::{
    decode_raw_to_f32, encode_f32_le, encode_safetensors, encode_safetensors_with_metadata,
    QuantizedModelReport, SafeTensorError, SafeTensorFile, TensorDType, TensorInfo,
};

/// Name of the sharded index inside a checkpoint directory.
const INDEX_FILE: &str = "model.safetensors.index.json";
/// Name of the single-file weights.
const SINGLE_FILE: &str = "model.safetensors";

/// Architectures with the Llama block structure this runner implements.
const SUPPORTED_ARCHITECTURES: [&str; 2] = ["LlamaForCausalLM", "MistralForCausalLM"];

fn unsupported<T>(field: &str, detail: impl std::fmt::Display) -> Result<T, SafeTensorError> {
    Err(SafeTensorError::InvalidModelConfig(format!(
        "unsupported Hugging Face checkpoint: `{field}` {detail}"
    )))
}

fn bad_config<T>(msg: impl std::fmt::Display) -> Result<T, SafeTensorError> {
    Err(SafeTensorError::InvalidModelConfig(format!(
        "invalid Hugging Face config.json: {msg}"
    )))
}

/// The parts of a Hugging Face `config.json` the runner needs.
#[derive(Debug, Clone, PartialEq)]
pub struct HfLlamaConfig {
    /// Architecture class (`LlamaForCausalLM` or `MistralForCausalLM`).
    pub architecture: String,
    /// The runner configuration (`max_seq_len` is `max_position_embeddings`, clamped to the
    /// sliding window when one is set, so full attention equals windowed attention).
    pub transformer: TransformerConfig,
    /// `tie_word_embeddings`: `lm_head` is `embed_tokens` and may be absent from the files.
    pub tie_word_embeddings: bool,
}

impl HfLlamaConfig {
    /// Reads `<dir>/config.json`.
    pub fn from_dir(dir: &Path) -> Result<Self, SafeTensorError> {
        let path = dir.join("config.json");
        let bytes = std::fs::read(&path)
            .map_err(|e| SafeTensorError::Io(format!("{}: {e}", path.display())))?;
        Self::from_json_bytes(&bytes)
    }

    /// Parses `config.json` bytes, refusing anything the runner cannot reproduce.
    pub fn from_json_bytes(bytes: &[u8]) -> Result<Self, SafeTensorError> {
        let root: Value = serde_json::from_slice(bytes)
            .map_err(|e| SafeTensorError::InvalidModelConfig(format!("config.json: {e}")))?;
        if !root.is_object() {
            return bad_config("the root must be a JSON object");
        }

        // Architecture first: a different family means every later field means something else.
        let architecture = match root.get("architectures").and_then(Value::as_array) {
            Some(list) if !list.is_empty() => {
                let first = list[0].as_str().unwrap_or("");
                if !SUPPORTED_ARCHITECTURES.contains(&first) {
                    return unsupported(
                        "architectures",
                        format!(
                            "is {first:?}; only {} are supported",
                            SUPPORTED_ARCHITECTURES.join(" and ")
                        ),
                    );
                }
                first.to_string()
            }
            _ => match root.get("model_type").and_then(Value::as_str) {
                Some("llama") => "LlamaForCausalLM".to_string(),
                Some("mistral") => "MistralForCausalLM".to_string(),
                Some(other) => {
                    return unsupported(
                        "model_type",
                        format!("is {other:?}; only llama and mistral"),
                    )
                }
                None => return unsupported("architectures", "is missing"),
            },
        };

        for key in ["attention_bias", "mlp_bias"] {
            if root.get(key).and_then(Value::as_bool).unwrap_or(false) {
                return unsupported(key, "is true; projection biases are not supported");
            }
        }
        if root.get("rope_scaling").is_some_and(|v| !v.is_null()) {
            return unsupported("rope_scaling", "is set; RoPE scaling is not supported");
        }
        if root
            .get("quantization_config")
            .is_some_and(|v| !v.is_null())
        {
            return unsupported(
                "quantization_config",
                "is set; the checkpoint is already quantized",
            );
        }
        if let Some(act) = root.get("hidden_act").and_then(Value::as_str) {
            if act != "silu" {
                return unsupported("hidden_act", format!("is {act:?}; only silu is supported"));
            }
        }

        let uint = |key: &str| -> Result<Option<usize>, SafeTensorError> {
            match root.get(key) {
                None | Some(Value::Null) => Ok(None),
                Some(v) => v
                    .as_u64()
                    .and_then(|n| usize::try_from(n).ok())
                    .map(Some)
                    .ok_or_else(|| {
                        SafeTensorError::InvalidModelConfig(format!(
                            "invalid Hugging Face config.json: `{key}` is not an unsigned integer"
                        ))
                    }),
            }
        };
        let required = |key: &str| -> Result<usize, SafeTensorError> {
            uint(key)?.ok_or_else(|| {
                SafeTensorError::InvalidModelConfig(format!(
                    "invalid Hugging Face config.json: `{key}` is missing"
                ))
            })
        };
        let float = |key: &str| -> Result<Option<f64>, SafeTensorError> {
            match root.get(key) {
                None | Some(Value::Null) => Ok(None),
                Some(v) => v.as_f64().map(Some).ok_or_else(|| {
                    SafeTensorError::InvalidModelConfig(format!(
                        "invalid Hugging Face config.json: `{key}` is not a number"
                    ))
                }),
            }
        };

        let dim = required("hidden_size")?;
        let hidden_dim = required("intermediate_size")?;
        let num_layers = required("num_hidden_layers")?;
        let num_heads = required("num_attention_heads")?;
        let vocab_size = required("vocab_size")?;
        let num_kv_heads = uint("num_key_value_heads")?.unwrap_or(num_heads);
        if num_heads == 0 {
            return bad_config("`num_attention_heads` must be positive");
        }
        if let Some(head_dim) = uint("head_dim")? {
            if head_dim * num_heads != dim {
                return unsupported(
                    "head_dim",
                    format!(
                        "is {head_dim} but hidden_size / num_attention_heads is {}; \
                         decoupled head sizes are not supported",
                        dim / num_heads
                    ),
                );
            }
        }

        // `rope_parameters` (newer transformers) carries rope_theta and the RoPE type.
        let mut rope_theta = float("rope_theta")?;
        if let Some(rp) = root.get("rope_parameters").filter(|v| v.is_object()) {
            let kind = rp
                .get("rope_type")
                .or_else(|| rp.get("type"))
                .and_then(Value::as_str)
                .unwrap_or("default");
            if kind != "default" {
                return unsupported("rope_parameters", format!("has rope_type {kind:?}"));
            }
            if let Some(t) = rp.get("rope_theta").and_then(Value::as_f64) {
                rope_theta = Some(t);
            }
        }

        let mut max_seq_len = uint("max_position_embeddings")?.unwrap_or(2048);
        if let Some(w) = uint("sliding_window")? {
            if w > 0 && w < max_seq_len {
                max_seq_len = w;
            }
        }

        let transformer = TransformerConfig {
            vocab_size,
            dim,
            hidden_dim,
            num_layers,
            num_heads,
            num_kv_heads,
            max_seq_len,
            rope_theta: rope_theta.unwrap_or(10_000.0) as f32,
            rms_eps: float("rms_norm_eps")?.unwrap_or(1e-6) as f32,
        };
        transformer.validate()?;
        Ok(Self {
            architecture,
            transformer,
            tie_word_embeddings: root
                .get("tie_word_embeddings")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        })
    }
}

/// `true` when `dir` looks like a Hugging Face checkpoint directory (has a `config.json`).
pub fn is_hf_checkpoint_dir(dir: &Path) -> bool {
    dir.is_dir() && dir.join("config.json").is_file()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Embed,
    LmHead,
    FinalNorm,
    LayerNorm,
    Q,
    K,
    V,
    O,
    Gate,
    Up,
    Down,
}

impl Kind {
    /// The Hugging Face tensor shape for this kind.
    fn hf_shape(self, c: &TransformerConfig) -> Vec<usize> {
        match self {
            Kind::Embed | Kind::LmHead => vec![c.vocab_size, c.dim],
            Kind::FinalNorm | Kind::LayerNorm => vec![c.dim],
            Kind::Q | Kind::O => vec![c.dim, c.dim],
            Kind::K | Kind::V => vec![c.kv_dim(), c.dim],
            Kind::Gate | Kind::Up => vec![c.hidden_dim, c.dim],
            Kind::Down => vec![c.dim, c.hidden_dim],
        }
    }
}

/// Maps a Hugging Face tensor name to its role; `None` when the name is not a Llama tensor.
fn classify(name: &str, num_layers: usize) -> Option<Kind> {
    match name {
        "model.embed_tokens.weight" => return Some(Kind::Embed),
        "lm_head.weight" => return Some(Kind::LmHead),
        "model.norm.weight" => return Some(Kind::FinalNorm),
        _ => {}
    }
    let rest = name.strip_prefix("model.layers.")?;
    let (layer, tail) = rest.split_once('.')?;
    layer.parse::<usize>().ok().filter(|&l| l < num_layers)?;
    Some(match tail {
        "input_layernorm.weight" | "post_attention_layernorm.weight" => Kind::LayerNorm,
        "self_attn.q_proj.weight" => Kind::Q,
        "self_attn.k_proj.weight" => Kind::K,
        "self_attn.v_proj.weight" => Kind::V,
        "self_attn.o_proj.weight" => Kind::O,
        "mlp.gate_proj.weight" => Kind::Gate,
        "mlp.up_proj.weight" => Kind::Up,
        "mlp.down_proj.weight" => Kind::Down,
        _ => return None,
    })
}

/// Every tensor name a checkpoint for `c` must contain (HF names).
fn required_names(c: &TransformerConfig, tied: bool) -> Vec<String> {
    let mut names = vec![
        "model.embed_tokens.weight".to_string(),
        "model.norm.weight".into(),
    ];
    if !tied {
        names.push("lm_head.weight".into());
    }
    for l in 0..c.num_layers {
        for tail in [
            "input_layernorm.weight",
            "post_attention_layernorm.weight",
            "self_attn.q_proj.weight",
            "self_attn.k_proj.weight",
            "self_attn.v_proj.weight",
            "self_attn.o_proj.weight",
            "mlp.gate_proj.weight",
            "mlp.up_proj.weight",
            "mlp.down_proj.weight",
        ] {
            names.push(format!("model.layers.{l}.{tail}"));
        }
    }
    names
}

/// Position of HF head-dimension index `p` in the runner's interleaved layout.
fn interleaved_index(p: usize, head_dim: usize) -> usize {
    let half = head_dim / 2;
    if p < half {
        2 * p
    } else {
        2 * (p - half) + 1
    }
}

/// Transposes a row-major `[out, in]` matrix of `esz`-byte elements to `[in, out]`. With
/// `heads = Some((n, head_dim))` the output columns are also permuted from the `rotate_half`
/// order to the interleaved order within each of the `n` heads.
fn transpose_permute(
    raw: &[u8],
    out_dim: usize,
    in_dim: usize,
    esz: usize,
    heads: Option<(usize, usize)>,
) -> Vec<u8> {
    let mut dst = vec![0u8; raw.len()];
    for o in 0..out_dim {
        let col = match heads {
            Some((_, hd)) => (o / hd) * hd + interleaved_index(o % hd, hd),
            None => o,
        };
        let src_row = &raw[o * in_dim * esz..(o + 1) * in_dim * esz];
        for (i, elem) in src_row.chunks_exact(esz).enumerate() {
            let at = (i * out_dim + col) * esz;
            dst[at..at + esz].copy_from_slice(elem);
        }
    }
    dst
}

/// A shard file of the checkpoint.
struct Shard {
    name: String,
    path: PathBuf,
    /// Tensor names the index assigns to this shard (sorted); `None` for a single file.
    listed: Option<Vec<String>>,
}

fn list_shards(dir: &Path) -> Result<Vec<Shard>, SafeTensorError> {
    let index_path = dir.join(INDEX_FILE);
    if index_path.is_file() {
        let index_bytes = std::fs::read(&index_path)
            .map_err(|e| SafeTensorError::Io(format!("{}: {e}", index_path.display())))?;
        let mut shards = Vec::new();
        for (name, tensors) in parse_weight_map_by_shard(&index_bytes)? {
            let path = resolve_safe_shard_path(dir, &name)?;
            if !path.is_file() {
                return Err(SafeTensorError::Io(format!(
                    "shard '{name}' listed in the index is missing: {}",
                    path.display()
                )));
            }
            shards.push(Shard {
                name,
                path,
                listed: Some(tensors),
            });
        }
        return Ok(shards);
    }
    let single = dir.join(SINGLE_FILE);
    if single.is_file() {
        return Ok(vec![Shard {
            name: SINGLE_FILE.to_string(),
            path: single,
            listed: None,
        }]);
    }
    Err(SafeTensorError::Io(format!(
        "{} has neither {SINGLE_FILE} nor {INDEX_FILE}",
        dir.display()
    )))
}

fn map_shard(shard: &Shard) -> Result<FileImage, SafeTensorError> {
    FileImage::map(&shard.path)
        .map_err(|e| SafeTensorError::Io(format!("{}: {e}", shard.path.display())))
}

/// Reads every shard header and refuses the checkpoint before any tensor is converted if a
/// tensor is unknown (biases, quantization side tensors, ...), mis-shaped, non-float, or missing.
fn validate_checkpoint(shards: &[Shard], cfg: &HfLlamaConfig) -> Result<(), SafeTensorError> {
    let c = &cfg.transformer;
    let mut seen: HashMap<String, String> = HashMap::new();
    for shard in shards {
        let image = map_shard(shard)?;
        let file = SafeTensorFile::parse(&image)?;
        for info in file.tensors() {
            if let Some(listed) = &shard.listed {
                if listed.binary_search(&info.name).is_err() {
                    return Err(SafeTensorError::InvalidIndex(format!(
                        "shard '{}' contains tensor '{}' that the index does not map to it",
                        shard.name, info.name
                    )));
                }
            }
            if let Some(prev) = seen.insert(info.name.clone(), shard.name.clone()) {
                return Err(SafeTensorError::InvalidIndex(format!(
                    "tensor '{}' appears in both '{prev}' and '{}'",
                    info.name, shard.name
                )));
            }
            if info.name.ends_with("rotary_emb.inv_freq") {
                continue;
            }
            let Some(kind) = classify(&info.name, c.num_layers) else {
                let why = if info.name.ends_with(".bias") {
                    "projection biases are not supported"
                } else {
                    "it is not a Llama tensor of this configuration"
                };
                return unsupported("tensor", format!("'{}': {why}", info.name));
            };
            if kind == Kind::LmHead && cfg.tie_word_embeddings {
                continue;
            }
            let expected = kind.hf_shape(c);
            if info.shape != expected {
                return Err(SafeTensorError::InvalidModelConfig(format!(
                    "tensor '{}' has shape {:?}, expected {:?} for this config.json",
                    info.name, info.shape, expected
                )));
            }
            if !info.dtype.is_float() {
                return Err(SafeTensorError::NonFloatTensor {
                    name: info.name.clone(),
                    dtype: info.dtype.as_str().to_string(),
                });
            }
        }
    }
    for name in required_names(c, cfg.tie_word_embeddings) {
        if !seen.contains_key(&name) {
            return Err(SafeTensorError::TensorNotFound(name));
        }
    }
    Ok(())
}

/// One tensor in this project's layout, ready to store.
struct Converted<'a> {
    name: String,
    dtype: TensorDType,
    shape: Vec<usize>,
    raw: Cow<'a, [u8]>,
}

fn convert_tensor<'a>(
    kind: Kind,
    info: &TensorInfo,
    raw: &'a [u8],
    cfg: &HfLlamaConfig,
    out: &mut Vec<Converted<'a>>,
) -> Result<(), SafeTensorError> {
    let c = &cfg.transformer;
    // F64 checkpoints are narrowed to f32; the 16/32-bit float dtypes are kept as they are.
    let (dtype, raw): (TensorDType, Cow<'a, [u8]>) = if info.dtype == TensorDType::F64 {
        let f = decode_raw_to_f32(&info.name, raw, info.dtype)?;
        (TensorDType::F32, Cow::Owned(encode_f32_le(&f)))
    } else {
        (info.dtype, Cow::Borrowed(raw))
    };
    let esz = dtype.byte_size();
    let head_dim = c.head_dim();
    let emit = |out: &mut Vec<Converted<'a>>, name: &str, shape: Vec<usize>, raw: Cow<'a, [u8]>| {
        out.push(Converted {
            name: name.to_string(),
            dtype,
            shape,
            raw,
        });
    };
    match kind {
        Kind::Embed => {
            if cfg.tie_word_embeddings {
                let lm = transpose_permute(&raw, c.vocab_size, c.dim, esz, None);
                emit(
                    out,
                    "lm_head.weight",
                    vec![c.dim, c.vocab_size],
                    Cow::Owned(lm),
                );
            }
            emit(out, &info.name, info.shape.clone(), raw);
        }
        Kind::FinalNorm | Kind::LayerNorm => emit(out, &info.name, info.shape.clone(), raw),
        _ => {
            let (out_dim, in_dim) = (info.shape[0], info.shape[1]);
            let heads = match kind {
                Kind::Q => Some((c.num_heads, head_dim)),
                Kind::K => Some((c.num_kv_heads, head_dim)),
                _ => None,
            };
            let t = transpose_permute(&raw, out_dim, in_dim, esz, heads);
            emit(out, &info.name, vec![in_dim, out_dim], Cow::Owned(t));
        }
    }
    Ok(())
}

/// Receives each converted tensor: name, dtype, shape and raw little-endian bytes.
type TensorSink<'a> =
    dyn FnMut(&str, TensorDType, &[usize], &[u8]) -> Result<(), SafeTensorError> + 'a;

/// Streams every tensor of the checkpoint in this project's layout, one tensor at a time,
/// from the memory-mapped shards. Returns the size of the largest shard file.
fn for_each_converted(
    dir: &Path,
    cfg: &HfLlamaConfig,
    f: &mut TensorSink<'_>,
) -> Result<usize, SafeTensorError> {
    let shards = list_shards(dir)?;
    validate_checkpoint(&shards, cfg)?;
    let mut max_shard = 0usize;
    for shard in &shards {
        let image = map_shard(shard)?;
        max_shard = max_shard.max(image.len());
        let file = SafeTensorFile::parse(&image)?;
        for info in file.tensors() {
            if info.name.ends_with("rotary_emb.inv_freq") {
                continue;
            }
            let Some(kind) = classify(&info.name, cfg.transformer.num_layers) else {
                continue;
            };
            if kind == Kind::LmHead && cfg.tie_word_embeddings {
                continue;
            }
            let raw = file.tensor_raw_bytes(&info.name)?;
            let mut converted = Vec::with_capacity(2);
            convert_tensor(kind, info, raw, cfg, &mut converted)?;
            for t in &converted {
                f(&t.name, t.dtype, &t.shape, &t.raw)?;
            }
        }
    }
    Ok(max_shard)
}

/// Quantizes a Hugging Face checkpoint directory into an `.ahsq` archive that carries the
/// model config, streaming tensor by tensor. 2-D weights are transposed (and q/k permuted)
/// into the runner's layout before ternary quantization; tensors `opts` preserves keep their
/// original dtype.
pub fn quantize_hf_dir(
    dir: &Path,
    opts: QuantizeOptions,
) -> Result<(Vec<u8>, QuantizedModelReport), SafeTensorError> {
    if opts.group_size == Some(0) {
        return Err(SafeTensorError::InvalidQuantizeOption(
            "group_size must be >= 1".into(),
        ));
    }
    let cfg = HfLlamaConfig::from_dir(dir)?;
    let mut acc = QuantizeReportAccumulator {
        model_config: Some(cfg.transformer.to_ahsq_model_config()),
        ..Default::default()
    };
    let mut layer_idx = 0usize;
    let max_shard = for_each_converted(dir, &cfg, &mut |name, dtype, shape, raw| {
        acc.total_source_bytes += raw.len();
        let two_d_float = shape.len() == 2 && dtype.is_float();
        let stored_plain = !two_d_float || (opts.should_preserve(name) && !opts.should_int8(name));
        if stored_plain {
            acc.preserved_tensors.push(AhsqPreservedTensor {
                name: name.to_string(),
                dtype,
                shape: shape.to_vec(),
                raw_bytes: raw.to_vec().into(),
            });
            return Ok(());
        }
        // One tensor at a time through a single-tensor archive, so the existing int8 and
        // ternary paths (with their validation) run unchanged.
        let bytes = encode_safetensors(&[(name, dtype, shape, raw)]);
        let file = SafeTensorFile::parse(&bytes)?;
        let info = file.tensors()[0].clone();
        if let Some(pair) = int8_tensor(&file, &info, &opts)? {
            acc.preserved_tensors.extend(pair);
            return Ok(());
        }
        debug_assert!(is_quantizable(&info, &opts));
        let source_bytes = info.data_offsets.1 - info.data_offsets.0;
        let (layer, stats, eval_bytes) =
            quantize_and_validate_layer(&file, &info, layer_idx, &opts)?;
        layer_idx += 1;
        acc.record_quantized(source_bytes, layer, stats, eval_bytes);
        Ok(())
    })?;
    acc.finalize(max_shard)
}

/// Converts a Hugging Face checkpoint directory into one in-memory `.safetensors` archive in
/// this project's layout, with the model config as `ahsare.*` metadata. This holds the whole
/// model at its stored precision: meant for tests and small models, not for 7B checkpoints
/// (use [`quantize_hf_dir`] for those).
pub fn hf_dir_to_safetensors(dir: &Path) -> Result<Vec<u8>, SafeTensorError> {
    let cfg = HfLlamaConfig::from_dir(dir)?;
    let mut owned: Vec<(String, TensorDType, Vec<usize>, Vec<u8>)> = Vec::new();
    for_each_converted(dir, &cfg, &mut |name, dtype, shape, raw| {
        owned.push((name.to_string(), dtype, shape.to_vec(), raw.to_vec()));
        Ok(())
    })?;
    let refs: Vec<(&str, TensorDType, &[usize], &[u8])> = owned
        .iter()
        .map(|(n, d, s, r)| (n.as_str(), *d, s.as_slice(), r.as_slice()))
        .collect();
    let meta: BTreeMap<String, String> = cfg.transformer.safetensors_metadata();
    Ok(encode_safetensors_with_metadata(&refs, &meta))
}

/// Writes the demo transformer as a Hugging Face checkpoint directory (`config.json` and
/// `model.safetensors`, `[out, in]` projections, `rotate_half` q/k rows, `lm_head` as
/// `[vocab, dim]`, or no `lm_head` when `tie_word_embeddings`): the inverse of this module's
/// import, for demos and tests. With tied embeddings no `lm_head` is written, so the
/// imported model's LM head is the transposed embedding table (not the demo's own `lm_head`).
pub fn write_demo_hf_checkpoint_dir(
    dir: &Path,
    cfg: &TransformerConfig,
    tie_word_embeddings: bool,
) -> Result<(), SafeTensorError> {
    cfg.validate()?;
    let io = |p: &Path, e: std::io::Error| SafeTensorError::Io(format!("{}: {e}", p.display()));
    std::fs::create_dir_all(dir).map_err(|e| io(dir, e))?;
    let demo = crate::transformer::write_demo_transformer_safetensors(cfg);
    let file = SafeTensorFile::parse(&demo)?;
    let hd = cfg.head_dim();

    let mut owned: Vec<(String, Vec<usize>, Vec<u8>)> = Vec::new();
    for info in file.tensors() {
        let name = info.name.as_str();
        if name == "lm_head.weight" && tie_word_embeddings {
            continue;
        }
        let raw = file.tensor_raw_bytes(name)?;
        if info.shape.len() != 2 || name == "model.embed_tokens.weight" {
            owned.push((info.name.clone(), info.shape.clone(), raw.to_vec()));
            continue;
        }
        // Runner [in, out] -> HF [out, in]; q/k output columns are re-ordered to rotate_half.
        let (rows, cols) = (info.shape[0], info.shape[1]);
        let is_qk = name.ends_with("q_proj.weight") || name.ends_with("k_proj.weight");
        let mut hf = vec![0u8; raw.len()];
        for o in 0..cols {
            let src_col = if is_qk {
                (o / hd) * hd + interleaved_index(o % hd, hd)
            } else {
                o
            };
            for i in 0..rows {
                let from = (i * cols + src_col) * 4;
                let to = (o * rows + i) * 4;
                hf[to..to + 4].copy_from_slice(&raw[from..from + 4]);
            }
        }
        owned.push((info.name.clone(), vec![cols, rows], hf));
    }
    let refs: Vec<(&str, TensorDType, &[usize], &[u8])> = owned
        .iter()
        .map(|(n, s, r)| (n.as_str(), TensorDType::F32, s.as_slice(), r.as_slice()))
        .collect();
    let weights = dir.join(SINGLE_FILE);
    std::fs::write(&weights, encode_safetensors(&refs)).map_err(|e| io(&weights, e))?;

    let config = serde_json::json!({
        "architectures": ["LlamaForCausalLM"],
        "model_type": "llama",
        "hidden_size": cfg.dim,
        "intermediate_size": cfg.hidden_dim,
        "num_hidden_layers": cfg.num_layers,
        "num_attention_heads": cfg.num_heads,
        "num_key_value_heads": cfg.num_kv_heads,
        "vocab_size": cfg.vocab_size,
        "max_position_embeddings": cfg.max_seq_len,
        "rope_theta": cfg.rope_theta,
        "rms_norm_eps": cfg.rms_eps,
        "hidden_act": "silu",
        "tie_word_embeddings": tie_word_embeddings,
        "attention_bias": false,
        "mlp_bias": false,
    });
    let config_path = dir.join("config.json");
    std::fs::write(&config_path, config.to_string()).map_err(|e| io(&config_path, e))?;
    Ok(())
}

impl TransformerRunner {
    /// Loads a Hugging Face Llama-family checkpoint directory as an FP32 runner (weights are
    /// widened to `f32`): the reference the quantized model is compared against.
    pub fn from_hf_dir(dir: &Path) -> Result<Self, SafeTensorError> {
        let cfg = HfLlamaConfig::from_dir(dir)?;
        let bytes = hf_dir_to_safetensors(dir)?;
        let file = SafeTensorFile::parse(&bytes)?;
        Self::from_safetensors(&file, cfg.transformer)
    }
}

#[cfg(test)]
mod tests;
