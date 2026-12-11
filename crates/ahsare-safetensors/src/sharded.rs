//! Streaming loader and quantizer for sharded Hugging Face SafeTensors checkpoints
//! (`model.safetensors.index.json`) with strict path-traversal containment.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use ahsare_matrix::DenseMatF32;
use serde_json::{json, Value};

use crate::ahsq::{
    is_quantizable, preserve_tensor, quantize_and_validate_layer, QuantizeOptions,
    QuantizeReportAccumulator,
};
use crate::{
    encode_bf16_le, encode_f16_le, encode_f32_le, encode_safetensors, QuantizedModelReport,
    SafeTensorError, SafeTensorFile, TensorDType,
};

/// Default index filename expected inside a sharded SafeTensors directory.
pub const SAFETENSORS_INDEX_FILENAME: &str = "model.safetensors.index.json";

/// Validates that `shard_rel` is a safe relative path confined strictly within `base_dir`.
///
/// Rejects empty filenames, null bytes, backslashes, absolute paths, `..` components,
/// and any symlink/canonicalized path escaping `base_dir.canonicalize()`.
pub(crate) fn resolve_safe_shard_path(
    base_dir: &Path,
    shard_rel: &str,
) -> Result<PathBuf, SafeTensorError> {
    if shard_rel.is_empty() || shard_rel.contains('\0') || shard_rel.contains('\\') {
        return Err(SafeTensorError::PathTraversal(shard_rel.to_string()));
    }

    let rel_path = Path::new(shard_rel);
    if rel_path.is_absolute() {
        return Err(SafeTensorError::PathTraversal(shard_rel.to_string()));
    }

    for comp in rel_path.components() {
        match comp {
            Component::Normal(_) | Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(SafeTensorError::PathTraversal(shard_rel.to_string()));
            }
        }
    }

    let canon_base = base_dir
        .canonicalize()
        .map_err(|e| SafeTensorError::Io(format!("{}: {e}", base_dir.display())))?;
    let joined = canon_base.join(rel_path);

    if joined.exists() {
        let canon_target = joined
            .canonicalize()
            .map_err(|e| SafeTensorError::Io(format!("{}: {e}", joined.display())))?;
        if !canon_target.starts_with(&canon_base) {
            return Err(SafeTensorError::PathTraversal(shard_rel.to_string()));
        }
        return Ok(canon_target);
    }

    Ok(joined)
}

/// Parses a Hugging Face `model.safetensors.index.json` buffer and groups tensor names
/// deterministically by shard filename (`BTreeMap<shard_filename, Vec<tensor_name>>`).
pub(crate) fn parse_weight_map_by_shard(
    index_bytes: &[u8],
) -> Result<BTreeMap<String, Vec<String>>, SafeTensorError> {
    let root: Value = serde_json::from_slice(index_bytes)
        .map_err(|e| SafeTensorError::InvalidIndex(e.to_string()))?;
    let root_obj = root
        .as_object()
        .ok_or_else(|| SafeTensorError::InvalidIndex("index root must be a JSON object".into()))?;
    if let Some(dup) = crate::json_keys::find_duplicate_key(index_bytes) {
        return Err(SafeTensorError::DuplicateKey {
            context: dup.context,
            key: dup.key,
        });
    }
    let weight_map = root_obj
        .get("weight_map")
        .and_then(Value::as_object)
        .ok_or_else(|| {
            SafeTensorError::InvalidIndex("missing or non-object 'weight_map'".into())
        })?;

    let mut by_shard: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (tensor_name, shard_val) in weight_map {
        let shard_name = shard_val.as_str().ok_or_else(|| {
            SafeTensorError::InvalidIndex(format!(
                "shard mapping for '{tensor_name}' must be a string"
            ))
        })?;
        if shard_name.is_empty() {
            return Err(SafeTensorError::InvalidIndex(format!(
                "empty shard filename for tensor '{tensor_name}'"
            )));
        }
        by_shard
            .entry(shard_name.to_string())
            .or_default()
            .push(tensor_name.clone());
    }

    for tensors in by_shard.values_mut() {
        tensors.sort();
    }

    Ok(by_shard)
}

/// Streams a sharded Hugging Face SafeTensors directory (`model.safetensors.index.json`)
/// one shard file at a time, quantizing 2D layers into 1.58-bit `.ahsq` and preserving
/// non-2D or pattern-matched tensors verbatim.
///
/// Accepts either the directory containing `model.safetensors.index.json` or a direct path
/// ending in `index.json`.
pub fn quantize_sharded_safetensors_dir(
    dir: &Path,
    opts: QuantizeOptions,
) -> Result<(Vec<u8>, QuantizedModelReport), SafeTensorError> {
    if opts.group_size == Some(0) {
        return Err(SafeTensorError::InvalidQuantizeOption(
            "group_size must be >= 1".into(),
        ));
    }

    let is_index_file = dir.is_file()
        || dir
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.ends_with("index.json"));

    let (base_dir, index_path) = if is_index_file {
        let parent = dir
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        (parent.to_path_buf(), dir.to_path_buf())
    } else {
        (dir.to_path_buf(), dir.join(SAFETENSORS_INDEX_FILENAME))
    };

    let index_bytes = std::fs::read(&index_path)
        .map_err(|e| SafeTensorError::Io(format!("{}: {e}", index_path.display())))?;
    let by_shard = parse_weight_map_by_shard(&index_bytes)?;

    // Validate all shard paths up front before reading any shard payloads.
    let mut shard_paths = Vec::with_capacity(by_shard.len());
    for (shard_name, tensor_names) in by_shard {
        let shard_path = resolve_safe_shard_path(&base_dir, &shard_name)?;
        if !shard_path.is_file() {
            return Err(SafeTensorError::Io(format!(
                "shard '{shard_name}' listed in the index is missing: {}",
                shard_path.display()
            )));
        }
        shard_paths.push((shard_name, shard_path, tensor_names));
    }

    let mut acc = QuantizeReportAccumulator::default();
    let mut max_shard_bytes = 0usize;
    let mut layer_idx = 0usize;

    for (shard_name, shard_path, tensor_names) in shard_paths {
        let shard_bytes = std::fs::read(&shard_path)
            .map_err(|e| SafeTensorError::Io(format!("{}: {e}", shard_path.display())))?;
        max_shard_bytes = max_shard_bytes.max(shard_bytes.len());

        {
            let file = SafeTensorFile::parse(&shard_bytes)?;
            if let Some(unlisted) = file
                .tensors()
                .iter()
                .find(|t| tensor_names.binary_search(&t.name).is_err())
            {
                return Err(SafeTensorError::InvalidIndex(format!(
                    "shard '{shard_name}' contains tensor '{}' that the index does not map to it",
                    unlisted.name
                )));
            }
            for tensor_name in &tensor_names {
                let info = file
                    .tensors()
                    .iter()
                    .find(|t| t.name == *tensor_name)
                    .ok_or_else(|| SafeTensorError::TensorNotFound(tensor_name.clone()))?;

                let source_bytes = info.data_offsets.1 - info.data_offsets.0;
                acc.total_source_bytes += source_bytes;

                if let Some(pair) = crate::ahsq::int8_tensor(&file, info, &opts)? {
                    acc.preserved_tensors.extend(pair);
                    continue;
                }
                if !is_quantizable(info, &opts) {
                    acc.preserved_tensors.push(preserve_tensor(&file, info)?);
                    continue;
                }

                let (q_layer, stats, eval_bytes) =
                    quantize_and_validate_layer(&file, info, layer_idx, &opts)?;
                layer_idx += 1;
                acc.record_quantized(source_bytes, q_layer, stats, eval_bytes);
            }
        }

        // Explicitly release the current shard buffer before loading the next shard.
        drop(shard_bytes);
    }

    acc.finalize(max_shard_bytes)
}

/// Writes a valid 2-shard SafeTensors directory (`model-00001-of-00002.safetensors`,
/// `model-00002-of-00002.safetensors`, and `model.safetensors.index.json`) for testing and demos.
///
/// Returns the path to `model.safetensors.index.json`.
pub fn write_demo_sharded_safetensors_dir(
    dir: &Path,
    dim: usize,
    hidden: usize,
) -> Result<PathBuf, SafeTensorError> {
    std::fs::create_dir_all(dir)
        .map_err(|e| SafeTensorError::Io(format!("{}: {e}", dir.display())))?;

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

    let shard1_name = "model-00001-of-00002.safetensors";
    let shard2_name = "model-00002-of-00002.safetensors";

    let shard1_bytes = encode_safetensors(&[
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
    ]);
    let shard2_bytes = encode_safetensors(&[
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
    ]);

    let shard1_path = dir.join(shard1_name);
    let shard2_path = dir.join(shard2_name);
    std::fs::write(&shard1_path, &shard1_bytes)
        .map_err(|e| SafeTensorError::Io(format!("{}: {e}", shard1_path.display())))?;
    std::fs::write(&shard2_path, &shard2_bytes)
        .map_err(|e| SafeTensorError::Io(format!("{}: {e}", shard2_path.display())))?;

    let total_size = gate_bytes.len() + up_bytes.len() + down_bytes.len() + norm_bytes.len();
    let index_json = json!({
        "metadata": {
            "total_size": total_size
        },
        "weight_map": {
            "model.layers.0.mlp.gate_proj.weight": shard1_name,
            "model.layers.0.mlp.up_proj.weight": shard1_name,
            "model.layers.0.mlp.down_proj.weight": shard2_name,
            "model.layers.0.post_attention_layernorm.weight": shard2_name,
        }
    });
    let index_bytes = serde_json::to_vec_pretty(&index_json)
        .map_err(|e| SafeTensorError::InvalidIndex(e.to_string()))?;
    let index_path = dir.join(SAFETENSORS_INDEX_FILENAME);
    std::fs::write(&index_path, &index_bytes)
        .map_err(|e| SafeTensorError::Io(format!("{}: {e}", index_path.display())))?;

    Ok(index_path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AhsqModel;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "ahsare_sharded_test_{label}_{}_{nanos}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn sharded_write_quantize_and_ahsq_load_roundtrip() {
        let dir = unique_temp_dir("roundtrip");
        let index_path = write_demo_sharded_safetensors_dir(&dir, 64, 128).unwrap();
        assert!(index_path.exists());

        // Passing directory path
        let (ahsq_from_dir, report_dir) =
            quantize_sharded_safetensors_dir(&dir, QuantizeOptions::default()).unwrap();
        assert_eq!(report_dir.layers.len(), 3);
        assert_eq!(report_dir.preserved_tensors, 1);
        assert!(report_dir.overall_ram_reduction_vs_fp32 >= 15.0);

        let model = AhsqModel::load(&ahsq_from_dir).unwrap();
        assert_eq!(model.quantized_layers().len(), 3);
        assert_eq!(model.preserved_tensors().len(), 1);
        assert!(model
            .get_quantized_layer("model.layers.0.mlp.gate_proj.weight")
            .is_some());
        assert!(model
            .get_preserved_tensor("model.layers.0.post_attention_layernorm.weight")
            .is_some());

        // Passing direct index.json path
        let (ahsq_from_index, report_index) =
            quantize_sharded_safetensors_dir(&index_path, QuantizeOptions::default()).unwrap();
        assert_eq!(ahsq_from_dir, ahsq_from_index);
        assert_eq!(report_dir.layers.len(), report_index.layers.len());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sharded_rejects_path_traversal_and_malformed_index() {
        let dir = unique_temp_dir("security");

        // ../escape.safetensors
        let traversal_index = json!({
            "weight_map": {
                "model.weight": "../escape.safetensors"
            }
        });
        std::fs::write(
            dir.join(SAFETENSORS_INDEX_FILENAME),
            serde_json::to_vec(&traversal_index).unwrap(),
        )
        .unwrap();
        assert!(matches!(
            quantize_sharded_safetensors_dir(&dir, QuantizeOptions::default()).unwrap_err(),
            SafeTensorError::PathTraversal(_)
        ));

        // Backslash escape
        let backslash_index = json!({
            "weight_map": {
                "model.weight": "..\\escape.safetensors"
            }
        });
        std::fs::write(
            dir.join(SAFETENSORS_INDEX_FILENAME),
            serde_json::to_vec(&backslash_index).unwrap(),
        )
        .unwrap();
        assert!(matches!(
            quantize_sharded_safetensors_dir(&dir, QuantizeOptions::default()).unwrap_err(),
            SafeTensorError::PathTraversal(_)
        ));

        // Absolute path
        let abs_index = json!({
            "weight_map": {
                "model.weight": "/tmp/evil.safetensors"
            }
        });
        std::fs::write(
            dir.join(SAFETENSORS_INDEX_FILENAME),
            serde_json::to_vec(&abs_index).unwrap(),
        )
        .unwrap();
        assert!(matches!(
            quantize_sharded_safetensors_dir(&dir, QuantizeOptions::default()).unwrap_err(),
            SafeTensorError::PathTraversal(_)
        ));

        // Empty shard name -> InvalidIndex
        let empty_shard = json!({
            "weight_map": {
                "model.weight": ""
            }
        });
        std::fs::write(
            dir.join(SAFETENSORS_INDEX_FILENAME),
            serde_json::to_vec(&empty_shard).unwrap(),
        )
        .unwrap();
        assert!(matches!(
            quantize_sharded_safetensors_dir(&dir, QuantizeOptions::default()).unwrap_err(),
            SafeTensorError::InvalidIndex(_)
        ));

        // Missing weight_map -> InvalidIndex
        std::fs::write(dir.join(SAFETENSORS_INDEX_FILENAME), br#"{"metadata":{}}"#).unwrap();
        assert!(matches!(
            quantize_sharded_safetensors_dir(&dir, QuantizeOptions::default()).unwrap_err(),
            SafeTensorError::InvalidIndex(_)
        ));

        // Invalid JSON -> InvalidIndex
        std::fs::write(dir.join(SAFETENSORS_INDEX_FILENAME), b"{bad json").unwrap();
        assert!(matches!(
            quantize_sharded_safetensors_dir(&dir, QuantizeOptions::default()).unwrap_err(),
            SafeTensorError::InvalidIndex(_)
        ));

        let _ = std::fs::remove_dir_all(&dir);
    }

    fn write_index(dir: &Path, weight_map: &Value) {
        let index = json!({ "weight_map": weight_map });
        std::fs::write(
            dir.join(SAFETENSORS_INDEX_FILENAME),
            serde_json::to_vec(&index).unwrap(),
        )
        .unwrap();
    }

    #[test]
    fn sharded_index_pointing_at_missing_shard_fails_before_reading_any_shard() {
        let dir = unique_temp_dir("missing_shard");
        let st = encode_safetensors(&[("a", TensorDType::U8, &[1], &[1])]);
        std::fs::write(dir.join("present.safetensors"), &st).unwrap();
        write_index(
            &dir,
            &json!({"a": "present.safetensors", "b": "gone.safetensors"}),
        );
        match quantize_sharded_safetensors_dir(&dir, QuantizeOptions::default()).unwrap_err() {
            SafeTensorError::Io(msg) => {
                assert!(
                    msg.contains("gone.safetensors") && msg.contains("missing"),
                    "{msg}"
                )
            }
            other => panic!("expected Io error, got {other:?}"),
        }
        // A shard name that resolves to a directory is not a shard file either.
        std::fs::create_dir_all(dir.join("subdir")).unwrap();
        write_index(&dir, &json!({"a": "subdir"}));
        assert!(matches!(
            quantize_sharded_safetensors_dir(&dir, QuantizeOptions::default()).unwrap_err(),
            SafeTensorError::Io(_)
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sharded_index_listing_tensor_absent_from_its_shard_is_an_error() {
        let dir = unique_temp_dir("absent_tensor");
        let st = encode_safetensors(&[("a", TensorDType::U8, &[1], &[1])]);
        std::fs::write(dir.join("s.safetensors"), &st).unwrap();
        write_index(
            &dir,
            &json!({"a": "s.safetensors", "ghost": "s.safetensors"}),
        );
        assert_eq!(
            quantize_sharded_safetensors_dir(&dir, QuantizeOptions::default()).unwrap_err(),
            SafeTensorError::TensorNotFound("ghost".into())
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sharded_shard_tensors_missing_from_index_are_not_silently_dropped() {
        let dir = unique_temp_dir("unlisted_tensor");
        let st = encode_safetensors(&[
            ("a", TensorDType::U8, &[1], &[1]),
            ("unlisted", TensorDType::U8, &[1], &[2]),
        ]);
        std::fs::write(dir.join("s.safetensors"), &st).unwrap();
        write_index(&dir, &json!({"a": "s.safetensors"}));
        match quantize_sharded_safetensors_dir(&dir, QuantizeOptions::default()).unwrap_err() {
            SafeTensorError::InvalidIndex(msg) => assert!(msg.contains("unlisted"), "{msg}"),
            other => panic!("expected InvalidIndex, got {other:?}"),
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sharded_index_with_duplicate_tensor_keys_is_rejected() {
        let dir = unique_temp_dir("dup_index");
        let st = encode_safetensors(&[("a", TensorDType::U8, &[1], &[1])]);
        std::fs::write(dir.join("one.safetensors"), &st).unwrap();
        std::fs::write(dir.join("two.safetensors"), &st).unwrap();
        std::fs::write(
            dir.join(SAFETENSORS_INDEX_FILENAME),
            br#"{"weight_map":{"a":"one.safetensors","a":"two.safetensors"}}"#,
        )
        .unwrap();
        assert_eq!(
            quantize_sharded_safetensors_dir(&dir, QuantizeOptions::default()).unwrap_err(),
            SafeTensorError::DuplicateKey {
                context: "the object at 'weight_map'".into(),
                key: "a".into()
            }
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn sharded_symlink_escaping_the_directory_is_blocked() {
        let outer = unique_temp_dir("symlink_outer");
        let dir = outer.join("model");
        std::fs::create_dir_all(&dir).unwrap();
        let st = encode_safetensors(&[("a", TensorDType::U8, &[1], &[1])]);
        std::fs::write(outer.join("secret.safetensors"), &st).unwrap();
        std::os::unix::fs::symlink(
            outer.join("secret.safetensors"),
            dir.join("link.safetensors"),
        )
        .unwrap();
        write_index(&dir, &json!({"a": "link.safetensors"}));
        assert!(matches!(
            quantize_sharded_safetensors_dir(&dir, QuantizeOptions::default()).unwrap_err(),
            SafeTensorError::PathTraversal(_)
        ));
        let _ = std::fs::remove_dir_all(&outer);
    }

    #[test]
    fn sharded_quantization_preserves_integer_tensors_verbatim() {
        let dir = unique_temp_dir("int_shards");
        let w = encode_f32_le(&DenseMatF32::deterministic_init(8, 16, 9).data);
        let ids: Vec<u8> = (0..16u64).flat_map(|v| v.to_le_bytes()).collect();
        let table: Vec<u8> = (0..12u32).flat_map(|v| v.to_le_bytes()).collect();
        let s1 = encode_safetensors(&[
            ("w", TensorDType::F32, &[8, 16], &w),
            ("position_ids", TensorDType::I64, &[1, 16], &ids),
        ]);
        let s2 = encode_safetensors(&[("int_table", TensorDType::U32, &[3, 4], &table)]);
        std::fs::write(dir.join("a.safetensors"), &s1).unwrap();
        std::fs::write(dir.join("b.safetensors"), &s2).unwrap();
        write_index(
            &dir,
            &json!({"w": "a.safetensors", "position_ids": "a.safetensors", "int_table": "b.safetensors"}),
        );
        let (ahsq, report) =
            quantize_sharded_safetensors_dir(&dir, QuantizeOptions::default()).unwrap();
        assert_eq!(report.layers.len(), 1);
        assert_eq!(report.preserved_tensors, 2);
        let model = AhsqModel::load(&ahsq).unwrap();
        let p = model.get_preserved_tensor("position_ids").unwrap();
        assert_eq!(
            (p.dtype, p.shape.clone(), p.raw_bytes.to_vec()),
            (TensorDType::I64, vec![1, 16], ids)
        );
        let t = model.get_preserved_tensor("int_table").unwrap();
        assert_eq!((t.dtype, t.raw_bytes.to_vec()), (TensorDType::U32, table));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sharded_group_size_zero_and_non_finite_weights_are_errors() {
        let dir = unique_temp_dir("bad_opts");
        let mut w = DenseMatF32::deterministic_init(4, 8, 2).data;
        w[3] = f32::NAN;
        let st = encode_safetensors(&[("w", TensorDType::F32, &[4, 8], &encode_f32_le(&w))]);
        std::fs::write(dir.join("s.safetensors"), &st).unwrap();
        write_index(&dir, &json!({"w": "s.safetensors"}));
        assert!(matches!(
            quantize_sharded_safetensors_dir(&dir, QuantizeOptions::with_group_size(Some(0)))
                .unwrap_err(),
            SafeTensorError::InvalidQuantizeOption(_)
        ));
        for opts in [
            QuantizeOptions::default(),
            QuantizeOptions::with_group_size(Some(4)),
        ] {
            assert_eq!(
                quantize_sharded_safetensors_dir(&dir, opts).unwrap_err(),
                SafeTensorError::NonFiniteWeight {
                    name: "w".into(),
                    index: 3
                }
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
