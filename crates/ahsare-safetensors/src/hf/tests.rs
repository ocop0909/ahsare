use super::*;
use crate::ahsq::{quantize_safetensors_to_ahsq, AhsqModel};
use crate::transformer::write_demo_transformer_safetensors;
use crate::{
    bf16_bits_to_f32, encode_bf16_le, encode_f16_le, f16_bits_to_f32, f32_to_bf16_bits, KvCache,
    SafeTensorFile,
};
use serde_json::json;

/// A named f32 tensor.
type Named = (String, Vec<usize>, Vec<f32>);

fn temp_dir(label: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!(
        "ahsare_hf_test_{label}_{}_{nanos}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn gqa_config() -> TransformerConfig {
    TransformerConfig {
        num_kv_heads: 2,
        ..TransformerConfig::demo_micro()
    }
}

/// `config.json` text for `cfg`.
fn config_json(cfg: &TransformerConfig, tie: bool) -> Value {
    json!({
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
        "tie_word_embeddings": tie,
        "attention_bias": false,
        "mlp_bias": false,
        "rope_scaling": null
    })
}

fn transpose_f32(data: &[f32], rows: usize, cols: usize) -> Vec<f32> {
    let mut out = vec![0.0; data.len()];
    for r in 0..rows {
        for c in 0..cols {
            out[c * rows + r] = data[r * cols + c];
        }
    }
    out
}

/// The runner-layout tensors of the demo model; with `tie`, `lm_head` is `embed_tokens`
/// transposed (what a tied checkpoint means).
fn project_tensors(cfg: &TransformerConfig, tie: bool) -> Vec<Named> {
    let bytes = write_demo_transformer_safetensors(cfg);
    let file = SafeTensorFile::parse(&bytes).unwrap();
    let mut out: Vec<Named> = file
        .tensors()
        .iter()
        .map(|t| {
            (
                t.name.clone(),
                t.shape.clone(),
                file.tensor_as_f32(&t.name).unwrap(),
            )
        })
        .collect();
    if tie {
        let embed = out
            .iter()
            .find(|t| t.0 == "model.embed_tokens.weight")
            .unwrap()
            .2
            .clone();
        let lm = out.iter_mut().find(|t| t.0 == "lm_head.weight").unwrap();
        lm.2 = transpose_f32(&embed, cfg.vocab_size, cfg.dim);
    }
    out
}

fn project_bytes(cfg: &TransformerConfig, tensors: &[Named]) -> Vec<u8> {
    let raws: Vec<Vec<u8>> = tensors.iter().map(|t| crate::encode_f32_le(&t.2)).collect();
    let refs: Vec<(&str, TensorDType, &[usize], &[u8])> = tensors
        .iter()
        .zip(&raws)
        .map(|(t, r)| (t.0.as_str(), TensorDType::F32, t.1.as_slice(), r.as_slice()))
        .collect();
    encode_safetensors_with_metadata(&refs, &cfg.safetensors_metadata())
}

/// HF row `p` of a head holds the runner's interleaved column `interleaved(p)`.
fn hf_from_project(cfg: &TransformerConfig, tensors: &[Named], tie: bool) -> Vec<Named> {
    let hd = cfg.head_dim();
    let half = hd / 2;
    let mut out = Vec::new();
    for (name, shape, data) in tensors {
        if name == "lm_head.weight" && tie {
            continue;
        }
        let is_qk = name.ends_with("q_proj.weight") || name.ends_with("k_proj.weight");
        if shape.len() == 2 && name != "model.embed_tokens.weight" {
            let (rows, cols) = (shape[0], shape[1]);
            // runner [in=rows, out=cols] -> HF [out, in]
            let mut hf = vec![0.0f32; data.len()];
            for o in 0..cols {
                let src_col = if is_qk {
                    let (h, p) = (o / hd, o % hd);
                    h * hd + if p < half { 2 * p } else { 2 * (p - half) + 1 }
                } else {
                    o
                };
                for i in 0..rows {
                    hf[o * rows + i] = data[i * cols + src_col];
                }
            }
            out.push((name.clone(), vec![cols, rows], hf));
        } else {
            out.push((name.clone(), shape.clone(), data.clone()));
        }
    }
    out
}

#[derive(Clone, Copy)]
enum StoreAs {
    F32,
    Bf16,
    F16,
}

fn write_hf_dir(dir: &Path, cfg_json: &Value, tensors: &[Named], shards: usize, store: StoreAs) {
    std::fs::write(dir.join("config.json"), cfg_json.to_string()).unwrap();
    let encode = |data: &[f32]| match store {
        StoreAs::F32 => (TensorDType::F32, crate::encode_f32_le(data)),
        StoreAs::Bf16 => (TensorDType::BF16, encode_bf16_le(data)),
        StoreAs::F16 => (TensorDType::F16, encode_f16_le(data)),
    };
    if shards <= 1 {
        let raws: Vec<(TensorDType, Vec<u8>)> = tensors.iter().map(|t| encode(&t.2)).collect();
        let refs: Vec<(&str, TensorDType, &[usize], &[u8])> = tensors
            .iter()
            .zip(&raws)
            .map(|(t, r)| (t.0.as_str(), r.0, t.1.as_slice(), r.1.as_slice()))
            .collect();
        std::fs::write(dir.join("model.safetensors"), encode_safetensors(&refs)).unwrap();
        return;
    }
    let mut weight_map = serde_json::Map::new();
    for s in 0..shards {
        let name = format!("model-{:05}-of-{:05}.safetensors", s + 1, shards);
        let part: Vec<&Named> = tensors
            .iter()
            .enumerate()
            .filter(|(i, _)| i % shards == s)
            .map(|(_, t)| t)
            .collect();
        let raws: Vec<(TensorDType, Vec<u8>)> = part.iter().map(|t| encode(&t.2)).collect();
        let refs: Vec<(&str, TensorDType, &[usize], &[u8])> = part
            .iter()
            .zip(&raws)
            .map(|(t, r)| (t.0.as_str(), r.0, t.1.as_slice(), r.1.as_slice()))
            .collect();
        std::fs::write(dir.join(&name), encode_safetensors(&refs)).unwrap();
        for t in &part {
            weight_map.insert(t.0.clone(), json!(name));
        }
    }
    std::fs::write(
        dir.join(INDEX_FILE),
        json!({"metadata": {"total_size": 0}, "weight_map": weight_map}).to_string(),
    )
    .unwrap();
}

/// Logits of every position of `tokens`.
fn all_logits(runner: &TransformerRunner, tokens: &[usize]) -> Vec<Vec<f32>> {
    let mut cache = KvCache::new(runner.config());
    tokens
        .iter()
        .enumerate()
        .map(|(pos, &t)| runner.forward_token(t, pos, &mut cache).unwrap())
        .collect()
}

fn max_abs_diff(a: &[Vec<f32>], b: &[Vec<f32>]) -> f32 {
    a.iter()
        .zip(b)
        .flat_map(|(x, y)| x.iter().zip(y).map(|(p, q)| (p - q).abs()))
        .fold(0.0, f32::max)
}

const TOKENS: [usize; 6] = [1, 7, 200, 33, 90, 255];

fn hf_matches_original_layout(cfg: &TransformerConfig, tie: bool, shards: usize, store: StoreAs) {
    let proj = project_tensors(cfg, tie);
    let proj = match store {
        StoreAs::F32 => proj,
        // Round the reference through the storage dtype so both sides see the same weights.
        StoreAs::Bf16 => proj
            .into_iter()
            .map(|(n, s, d)| {
                (
                    n,
                    s,
                    d.iter()
                        .map(|&x| bf16_bits_to_f32(f32_to_bf16_bits(x)))
                        .collect(),
                )
            })
            .collect(),
        StoreAs::F16 => proj
            .into_iter()
            .map(|(n, s, d)| {
                (
                    n,
                    s,
                    d.iter()
                        .map(|&x| f16_bits_to_f32(crate::f32_to_f16_bits(x)))
                        .collect(),
                )
            })
            .collect(),
    };
    // The original-layout runner sees exactly the stored precision.
    let original_bytes = project_bytes(cfg, &proj);
    let original = TransformerRunner::from_safetensors(
        &SafeTensorFile::parse(&original_bytes).unwrap(),
        cfg.clone(),
    )
    .unwrap();

    let dir = temp_dir("match");
    write_hf_dir(
        &dir,
        &config_json(cfg, tie),
        &hf_from_project(cfg, &proj, tie),
        shards,
        store,
    );
    let hf = TransformerRunner::from_hf_dir(&dir).unwrap();
    assert_eq!(hf.config(), cfg);
    let diff = max_abs_diff(&all_logits(&original, &TOKENS), &all_logits(&hf, &TOKENS));
    assert!(
        diff < 1e-4,
        "HF-path logits differ from the original layout by {diff}"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn hf_layout_logits_equal_original_layout_mha() {
    hf_matches_original_layout(&TransformerConfig::demo_micro(), false, 1, StoreAs::F32);
}

#[test]
fn hf_layout_logits_equal_original_layout_gqa() {
    let cfg = gqa_config();
    assert!(cfg.num_kv_heads < cfg.num_heads);
    hf_matches_original_layout(&cfg, false, 1, StoreAs::F32);
}

#[test]
fn hf_layout_logits_equal_original_layout_tied_embeddings() {
    hf_matches_original_layout(&TransformerConfig::demo_micro(), true, 1, StoreAs::F32);
    hf_matches_original_layout(&gqa_config(), true, 1, StoreAs::F32);
}

#[test]
fn hf_layout_sharded_and_16_bit_dtypes() {
    let cfg = gqa_config();
    hf_matches_original_layout(&cfg, false, 3, StoreAs::F32);
    hf_matches_original_layout(&cfg, true, 2, StoreAs::Bf16);
    hf_matches_original_layout(&cfg, false, 1, StoreAs::F16);
}

// ---------------------------------------------------------------------------------------------
// Independent check of the RoPE convention: a straight transcription of Hugging Face's Llama
// forward (`rotate_half`, `[out, in]` linears, `repeat_kv`) in f64, run on HF-layout tensors
// that are NOT derived from this project's layout.
// ---------------------------------------------------------------------------------------------

struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> f32 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 40) as f32 / (1u64 << 24) as f32) * 2.0 - 1.0
    }
}

fn random_hf_checkpoint(cfg: &TransformerConfig, tie: bool, seed: u64) -> Vec<Named> {
    let mut g = Lcg(seed);
    let mut mk = |name: String, shape: Vec<usize>, scale: f32, bias: f32| -> Named {
        let n: usize = shape.iter().product();
        (
            name,
            shape,
            (0..n).map(|_| bias + g.next() * scale).collect(),
        )
    };
    let (d, h, kv, v) = (cfg.dim, cfg.hidden_dim, cfg.kv_dim(), cfg.vocab_size);
    let mut t = vec![mk("model.embed_tokens.weight".into(), vec![v, d], 0.8, 0.0)];
    for l in 0..cfg.num_layers {
        let p = format!("model.layers.{l}");
        t.push(mk(format!("{p}.input_layernorm.weight"), vec![d], 0.2, 1.0));
        t.push(mk(
            format!("{p}.self_attn.q_proj.weight"),
            vec![d, d],
            0.6,
            0.0,
        ));
        t.push(mk(
            format!("{p}.self_attn.k_proj.weight"),
            vec![kv, d],
            0.6,
            0.0,
        ));
        t.push(mk(
            format!("{p}.self_attn.v_proj.weight"),
            vec![kv, d],
            0.4,
            0.0,
        ));
        t.push(mk(
            format!("{p}.self_attn.o_proj.weight"),
            vec![d, d],
            0.4,
            0.0,
        ));
        t.push(mk(
            format!("{p}.post_attention_layernorm.weight"),
            vec![d],
            0.2,
            1.0,
        ));
        t.push(mk(
            format!("{p}.mlp.gate_proj.weight"),
            vec![h, d],
            0.5,
            0.0,
        ));
        t.push(mk(format!("{p}.mlp.up_proj.weight"), vec![h, d], 0.5, 0.0));
        t.push(mk(
            format!("{p}.mlp.down_proj.weight"),
            vec![d, h],
            0.5,
            0.0,
        ));
    }
    t.push(mk("model.norm.weight".into(), vec![d], 0.2, 1.0));
    if !tie {
        t.push(mk("lm_head.weight".into(), vec![v, d], 0.6, 0.0));
    }
    t
}

/// Hugging Face Llama forward for a whole sequence; returns the logits of every position.
fn hf_reference_logits(
    cfg: &TransformerConfig,
    tensors: &[Named],
    tie: bool,
    tokens: &[usize],
) -> Vec<Vec<f64>> {
    let get = |name: &str| -> &Vec<f32> { &tensors.iter().find(|t| t.0 == name).unwrap().2 };
    let (d, hd) = (cfg.dim, cfg.head_dim());
    let (nh, nkv) = (cfg.num_heads, cfg.num_kv_heads);
    let linear = |x: &[f64], w: &[f32], out: usize| -> Vec<f64> {
        (0..out)
            .map(|o| (0..x.len()).map(|i| x[i] * w[o * x.len() + i] as f64).sum())
            .collect()
    };
    let rms = |x: &[f64], w: &[f32]| -> Vec<f64> {
        let ms = x.iter().map(|v| v * v).sum::<f64>() / x.len() as f64;
        let inv = 1.0 / (ms + cfg.rms_eps as f64).sqrt();
        x.iter().zip(w).map(|(v, &w)| v * inv * w as f64).collect()
    };
    // rotate_half RoPE over one head vector at position `pos`.
    let rope = |v: &mut [f64], pos: usize| {
        let half = hd / 2;
        let orig = v.to_vec();
        for i in 0..half {
            let inv_freq = 1.0 / (cfg.rope_theta as f64).powf(2.0 * i as f64 / hd as f64);
            let (s, c) = (pos as f64 * inv_freq).sin_cos();
            // x * cos + rotate_half(x) * sin, with rotate_half(x) = [-x2, x1]
            v[i] = orig[i] * c - orig[i + half] * s;
            v[i + half] = orig[i + half] * c + orig[i] * s;
        }
    };
    let mut keys: Vec<Vec<Vec<f64>>> = vec![Vec::new(); cfg.num_layers]; // [layer][pos] -> kv_dim
    let mut vals: Vec<Vec<Vec<f64>>> = vec![Vec::new(); cfg.num_layers];
    let embed = get("model.embed_tokens.weight");
    let mut all = Vec::new();
    for (pos, &tok) in tokens.iter().enumerate() {
        let mut x: Vec<f64> = embed[tok * d..(tok + 1) * d]
            .iter()
            .map(|&v| v as f64)
            .collect();
        for l in 0..cfg.num_layers {
            let p = format!("model.layers.{l}");
            let xn = rms(&x, get(&format!("{p}.input_layernorm.weight")));
            let mut q = linear(&xn, get(&format!("{p}.self_attn.q_proj.weight")), d);
            let mut k = linear(
                &xn,
                get(&format!("{p}.self_attn.k_proj.weight")),
                cfg.kv_dim(),
            );
            let v = linear(
                &xn,
                get(&format!("{p}.self_attn.v_proj.weight")),
                cfg.kv_dim(),
            );
            for h in 0..nh {
                rope(&mut q[h * hd..(h + 1) * hd], pos);
            }
            for h in 0..nkv {
                rope(&mut k[h * hd..(h + 1) * hd], pos);
            }
            keys[l].push(k);
            vals[l].push(v);
            let mut attn = vec![0.0f64; d];
            for h in 0..nh {
                let kvh = h / (nh / nkv); // repeat_kv
                let scores: Vec<f64> = keys[l]
                    .iter()
                    .map(|kk| {
                        (0..hd)
                            .map(|i| q[h * hd + i] * kk[kvh * hd + i])
                            .sum::<f64>()
                            / (hd as f64).sqrt()
                    })
                    .collect();
                let m = scores.iter().cloned().fold(f64::MIN, f64::max);
                let e: Vec<f64> = scores.iter().map(|s| (s - m).exp()).collect();
                let z: f64 = e.iter().sum();
                for (t, w) in e.iter().enumerate() {
                    for i in 0..hd {
                        attn[h * hd + i] += w / z * vals[l][t][kvh * hd + i];
                    }
                }
            }
            let o = linear(&attn, get(&format!("{p}.self_attn.o_proj.weight")), d);
            for i in 0..d {
                x[i] += o[i];
            }
            let xn = rms(&x, get(&format!("{p}.post_attention_layernorm.weight")));
            let g = linear(
                &xn,
                get(&format!("{p}.mlp.gate_proj.weight")),
                cfg.hidden_dim,
            );
            let u = linear(&xn, get(&format!("{p}.mlp.up_proj.weight")), cfg.hidden_dim);
            let act: Vec<f64> = g
                .iter()
                .zip(&u)
                .map(|(g, u)| g / (1.0 + (-g).exp()) * u)
                .collect();
            let dn = linear(&act, get(&format!("{p}.mlp.down_proj.weight")), d);
            for i in 0..d {
                x[i] += dn[i];
            }
        }
        let xn = rms(&x, get("model.norm.weight"));
        let head = if tie { embed } else { get("lm_head.weight") };
        all.push(linear(&xn, head, cfg.vocab_size));
    }
    all
}

#[test]
fn runner_via_hf_path_matches_a_transcription_of_the_hf_llama_forward() {
    let cfgs = [
        // multi-head
        TransformerConfig {
            vocab_size: 40,
            dim: 16,
            hidden_dim: 24,
            num_layers: 2,
            num_heads: 4,
            num_kv_heads: 4,
            max_seq_len: 16,
            rope_theta: 10_000.0,
            rms_eps: 1e-5,
        },
        // grouped-query, tied embeddings, a non-default rope base
        TransformerConfig {
            vocab_size: 40,
            dim: 32,
            hidden_dim: 48,
            num_layers: 2,
            num_heads: 8,
            num_kv_heads: 2,
            max_seq_len: 16,
            rope_theta: 500_000.0,
            rms_eps: 1e-6,
        },
    ];
    for (i, cfg) in cfgs.iter().enumerate() {
        let tie = i == 1;
        let tensors = random_hf_checkpoint(cfg, tie, 0x51ED + i as u64);
        let dir = temp_dir("reference");
        write_hf_dir(&dir, &config_json(cfg, tie), &tensors, 1, StoreAs::F32);
        let runner = TransformerRunner::from_hf_dir(&dir).unwrap();
        let tokens = [3usize, 17, 5, 39, 0, 22, 8, 31];
        let got = all_logits(&runner, &tokens);
        let want = hf_reference_logits(cfg, &tensors, tie, &tokens);
        let mut worst = 0.0f64;
        let mut scale = 0.0f64;
        for (g, w) in got.iter().zip(&want) {
            for (a, b) in g.iter().zip(w) {
                worst = worst.max((*a as f64 - b).abs());
                scale = scale.max(b.abs());
            }
        }
        assert!(scale > 0.1, "degenerate reference logits (scale {scale})");
        assert!(
            worst < 1e-4,
            "config #{i}: logits differ from the HF transcription by {worst} (scale {scale})"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

#[test]
fn skipping_the_rope_permutation_would_be_detected() {
    // The reference test above must be able to fail: logits from a naive import that only
    // transposes (no q/k permutation) differ from the HF transcription.
    let cfg = TransformerConfig {
        vocab_size: 40,
        dim: 16,
        hidden_dim: 24,
        num_layers: 2,
        num_heads: 4,
        num_kv_heads: 2,
        max_seq_len: 16,
        rope_theta: 10_000.0,
        rms_eps: 1e-5,
    };
    let tensors = random_hf_checkpoint(&cfg, false, 77);
    let naive: Vec<Named> = tensors
        .iter()
        .map(|(n, s, d)| {
            if s.len() == 2 && n != "model.embed_tokens.weight" {
                (n.clone(), vec![s[1], s[0]], transpose_f32(d, s[0], s[1]))
            } else {
                (n.clone(), s.clone(), d.clone())
            }
        })
        .collect();
    let bytes = project_bytes(&cfg, &naive);
    let runner =
        TransformerRunner::from_safetensors(&SafeTensorFile::parse(&bytes).unwrap(), cfg.clone())
            .unwrap();
    let tokens = [3usize, 17, 5, 39, 0, 22];
    let got = all_logits(&runner, &tokens);
    let want = hf_reference_logits(&cfg, &tensors, false, &tokens);
    let worst = got
        .iter()
        .zip(&want)
        .flat_map(|(g, w)| g.iter().zip(w).map(|(a, b)| (*a as f64 - b).abs()))
        .fold(0.0, f64::max);
    assert!(
        worst > 1e-3,
        "naive transpose should not match, diff {worst}"
    );
}

#[test]
fn transpose_permute_moves_elements_as_documented() {
    // 2 heads of head_dim 4, in_dim 3: HF rows 0..8, element (o, i) = 10*o + i.
    let (out_dim, in_dim) = (8usize, 3usize);
    let src: Vec<f32> = (0..out_dim * in_dim)
        .map(|k| (10 * (k / in_dim) + k % in_dim) as f32)
        .collect();
    let raw = crate::encode_f32_le(&src);
    let plain = transpose_permute(&raw, out_dim, in_dim, 4, None);
    let at = |buf: &[u8], i: usize, col: usize, ncols: usize| {
        f32::from_le_bytes(
            buf[(i * ncols + col) * 4..(i * ncols + col) * 4 + 4]
                .try_into()
                .unwrap(),
        )
    };
    for o in 0..out_dim {
        for i in 0..in_dim {
            assert_eq!(at(&plain, i, o, out_dim), (10 * o + i) as f32);
        }
    }
    let perm = transpose_permute(&raw, out_dim, in_dim, 4, Some((2, 4)));
    // head_dim 4: HF index 0,1,2,3 -> interleaved column 0,2,1,3 (pairs (0,2) and (1,3)).
    let expect_col = [0usize, 2, 1, 3, 4, 6, 5, 7];
    for (o, &col) in expect_col.iter().enumerate() {
        for i in 0..in_dim {
            assert_eq!(at(&perm, i, col, out_dim), (10 * o + i) as f32);
        }
    }
    // 2-byte elements move the same way.
    let raw16 = encode_bf16_le(&src);
    let p16 = transpose_permute(&raw16, out_dim, in_dim, 2, Some((2, 4)));
    for (o, &col) in expect_col.iter().enumerate() {
        for i in 0..in_dim {
            let at16 = (i * out_dim + col) * 2;
            let bits = u16::from_le_bytes([p16[at16], p16[at16 + 1]]);
            assert_eq!(bf16_bits_to_f32(bits), (10 * o + i) as f32);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Quantization through the HF path
// ---------------------------------------------------------------------------------------------

fn quantized_runner(bytes: Vec<u8>) -> (TransformerRunner, AhsqModel) {
    let model = AhsqModel::load(&bytes).unwrap();
    let cfg = TransformerConfig::infer_from_ahsq(&model).unwrap();
    (
        TransformerRunner::from_ahsq_owned(model.clone(), cfg).unwrap(),
        model,
    )
}

#[test]
fn quantize_hf_dir_equals_quantizing_the_original_layout() {
    for (cfg, tie, shards) in [
        (TransformerConfig::demo_micro(), false, 1),
        (gqa_config(), true, 3),
    ] {
        let proj = project_tensors(&cfg, tie);
        let dir = temp_dir("quant");
        write_hf_dir(
            &dir,
            &config_json(&cfg, tie),
            &hf_from_project(&cfg, &proj, tie),
            shards,
            StoreAs::F32,
        );
        let opts = QuantizeOptions::llm_default();
        let (hf_bytes, report) = quantize_hf_dir(&dir, opts.clone()).unwrap();
        assert_eq!(
            report.layers.len(),
            cfg.num_layers * 7,
            "7 projections per layer"
        );
        // Config comes from config.json, with no flags needed.
        let model = AhsqModel::load(&hf_bytes).unwrap();
        let embedded = model.model_config().expect("embedded config");
        assert_eq!(embedded.num_heads, cfg.num_heads);
        assert_eq!(embedded.num_kv_heads, cfg.num_kv_heads);
        assert_eq!(embedded.max_seq_len, cfg.max_seq_len);
        assert_eq!(embedded.rope_theta, cfg.rope_theta);
        // lm_head exists (derived from the embeddings when tied) in the runner's [dim, vocab].
        let lm = model.get_preserved_tensor("lm_head.weight").unwrap();
        assert_eq!(lm.shape, vec![cfg.dim, cfg.vocab_size]);

        // Per-tensor ternary quantization is permutation- and transpose-equivariant, so
        // quantizing the HF checkpoint must equal quantizing the original layout.
        let direct_bytes = project_bytes(&cfg, &proj);
        let (direct, _) = quantize_safetensors_to_ahsq(&direct_bytes, opts).unwrap();
        let (via_hf, _) = quantized_runner(hf_bytes);
        let (via_direct, _) = quantized_runner(direct);
        let diff = max_abs_diff(
            &all_logits(&via_hf, &TOKENS),
            &all_logits(&via_direct, &TOKENS),
        );
        assert!(
            diff < 1e-4,
            "HF-path and direct quantization differ by {diff}"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

#[test]
fn quantize_hf_dir_then_generate_text_ids() {
    let cfg = gqa_config();
    let proj = project_tensors(&cfg, true);
    let dir = temp_dir("generate");
    write_hf_dir(
        &dir,
        &config_json(&cfg, true),
        &hf_from_project(&cfg, &proj, true),
        1,
        StoreAs::Bf16,
    );
    let (bytes, report) =
        quantize_hf_dir(&dir, QuantizeOptions::llm_default().with_int8_embeddings()).unwrap();
    assert!(report.quantized_coverage_pct > 0.0);
    let (runner, model) = quantized_runner(bytes);
    assert!(model.get_preserved_tensor("lm_head.weight").is_some());
    let gen = runner.generate_greedy(&[1, 2, 3], 5).unwrap();
    assert_eq!(gen.generated_tokens.len(), 5);
    assert!(gen.generated_tokens.iter().all(|&t| t < cfg.vocab_size));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn rotary_inv_freq_tensors_are_ignored() {
    let cfg = TransformerConfig::demo_micro();
    let proj = project_tensors(&cfg, false);
    let mut hf = hf_from_project(&cfg, &proj, false);
    hf.push((
        "model.layers.0.self_attn.rotary_emb.inv_freq".into(),
        vec![cfg.head_dim() / 2],
        vec![1.0; cfg.head_dim() / 2],
    ));
    let dir = temp_dir("invfreq");
    write_hf_dir(&dir, &config_json(&cfg, false), &hf, 1, StoreAs::F32);
    TransformerRunner::from_hf_dir(&dir).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
}

// ---------------------------------------------------------------------------------------------
// config.json parsing and refusals
// ---------------------------------------------------------------------------------------------

fn parse(v: &Value) -> Result<HfLlamaConfig, SafeTensorError> {
    HfLlamaConfig::from_json_bytes(v.to_string().as_bytes())
}

fn err_text(v: &Value) -> String {
    parse(v).unwrap_err().to_string()
}

fn base_config() -> Value {
    config_json(&gqa_config(), false)
}

#[test]
fn config_json_maps_to_transformer_config() {
    let c = parse(&base_config()).unwrap();
    assert_eq!(c.architecture, "LlamaForCausalLM");
    assert_eq!(c.transformer, gqa_config());
    assert!(!c.tie_word_embeddings);

    // Mistral, defaults (kv heads = heads, rope_theta 10000, eps 1e-6, 2048 positions).
    let c = parse(&json!({
        "architectures": ["MistralForCausalLM"],
        "hidden_size": 64, "intermediate_size": 128, "num_hidden_layers": 2,
        "num_attention_heads": 4, "vocab_size": 100, "tie_word_embeddings": true
    }))
    .unwrap();
    assert_eq!(c.architecture, "MistralForCausalLM");
    assert_eq!(c.transformer.num_kv_heads, 4);
    assert_eq!(c.transformer.rope_theta, 10_000.0);
    assert_eq!(c.transformer.rms_eps, 1e-6);
    assert_eq!(c.transformer.max_seq_len, 2048);
    assert!(c.tie_word_embeddings);

    // A sliding window shorter than the context clamps the sequence length (full attention
    // over at most `window` positions is then exact); `rope_parameters` supplies the base.
    let mut v = base_config();
    v["sliding_window"] = json!(48);
    v["rope_parameters"] = json!({"rope_type": "default", "rope_theta": 123456.0});
    let c = parse(&v).unwrap();
    assert_eq!(c.transformer.max_seq_len, 48);
    assert_eq!(c.transformer.rope_theta, 123456.0);

    // model_type alone identifies the architecture.
    let mut v = base_config();
    v.as_object_mut().unwrap().remove("architectures");
    assert_eq!(parse(&v).unwrap().architecture, "LlamaForCausalLM");

    // head_dim equal to hidden/heads is fine.
    let mut v = base_config();
    v["head_dim"] = json!(16);
    parse(&v).unwrap();
}

#[test]
fn unsupported_configs_are_refused_with_the_field_name() {
    type Mutation = Box<dyn Fn(&mut Value)>;
    let cases: Vec<(&str, Mutation)> = vec![
        (
            "architectures",
            Box::new(|v| v["architectures"] = json!(["GPTNeoXForCausalLM"])),
        ),
        (
            "architectures",
            Box::new(|v| {
                v.as_object_mut().unwrap().remove("architectures");
                v.as_object_mut().unwrap().remove("model_type");
            }),
        ),
        (
            "model_type",
            Box::new(|v| {
                v.as_object_mut().unwrap().remove("architectures");
                v["model_type"] = json!("gemma");
            }),
        ),
        (
            "attention_bias",
            Box::new(|v| v["attention_bias"] = json!(true)),
        ),
        ("mlp_bias", Box::new(|v| v["mlp_bias"] = json!(true))),
        (
            "rope_scaling",
            Box::new(|v| v["rope_scaling"] = json!({"rope_type": "llama3", "factor": 8.0})),
        ),
        (
            "rope_parameters",
            Box::new(|v| v["rope_parameters"] = json!({"rope_type": "yarn", "rope_theta": 1e4})),
        ),
        (
            "quantization_config",
            Box::new(|v| v["quantization_config"] = json!({"quant_method": "gptq"})),
        ),
        ("hidden_act", Box::new(|v| v["hidden_act"] = json!("gelu"))),
        ("head_dim", Box::new(|v| v["head_dim"] = json!(128))),
    ];
    for (field, mutate) in cases {
        let mut v = base_config();
        mutate(&mut v);
        let e = err_text(&v);
        assert!(e.contains(&format!("`{field}`")), "{field}: {e}");
    }
    // Missing or malformed required fields.
    let mut v = base_config();
    v.as_object_mut().unwrap().remove("hidden_size");
    assert!(err_text(&v).contains("`hidden_size` is missing"));
    let mut v = base_config();
    v["num_attention_heads"] = json!("many");
    assert!(err_text(&v).contains("num_attention_heads"));
    assert!(HfLlamaConfig::from_json_bytes(b"[1]").is_err());
    assert!(HfLlamaConfig::from_json_bytes(b"{").is_err());
    // Structurally invalid (heads do not divide the width).
    let mut v = base_config();
    v["num_attention_heads"] = json!(5);
    assert!(parse(&v).is_err());
}

#[test]
fn quantize_refuses_unsupported_checkpoint_before_reading_weights() {
    let dir = temp_dir("refuse_cfg");
    std::fs::write(
        dir.join("config.json"),
        {
            let mut v = base_config();
            v["rope_scaling"] = json!({"type": "linear", "factor": 2.0});
            v
        }
        .to_string(),
    )
    .unwrap();
    // No weights exist: the config refusal must come first.
    let e = quantize_hf_dir(&dir, QuantizeOptions::llm_default()).unwrap_err();
    assert!(e.to_string().contains("rope_scaling"), "{e}");
    std::fs::remove_dir_all(&dir).unwrap();
}

fn good_hf_tensors(cfg: &TransformerConfig) -> Vec<Named> {
    hf_from_project(cfg, &project_tensors(cfg, false), false)
}

#[test]
fn tensor_level_refusals() {
    let cfg = TransformerConfig::demo_micro();

    // A bias tensor.
    let mut t = good_hf_tensors(&cfg);
    t.push((
        "model.layers.0.self_attn.q_proj.bias".into(),
        vec![cfg.dim],
        vec![0.0; cfg.dim],
    ));
    let dir = temp_dir("bias");
    write_hf_dir(&dir, &config_json(&cfg, false), &t, 1, StoreAs::F32);
    let e = quantize_hf_dir(&dir, QuantizeOptions::llm_default())
        .unwrap_err()
        .to_string();
    assert!(e.contains("q_proj.bias") && e.contains("bias"), "{e}");
    std::fs::remove_dir_all(&dir).unwrap();

    // A missing tensor.
    let mut t = good_hf_tensors(&cfg);
    t.retain(|x| x.0 != "model.layers.1.mlp.up_proj.weight");
    let dir = temp_dir("missing");
    write_hf_dir(&dir, &config_json(&cfg, false), &t, 1, StoreAs::F32);
    let e = TransformerRunner::from_hf_dir(&dir)
        .unwrap_err()
        .to_string();
    assert!(e.contains("model.layers.1.mlp.up_proj.weight"), "{e}");
    std::fs::remove_dir_all(&dir).unwrap();

    // A missing lm_head with tie_word_embeddings = false.
    let mut t = good_hf_tensors(&cfg);
    t.retain(|x| x.0 != "lm_head.weight");
    let dir = temp_dir("nolmhead");
    write_hf_dir(&dir, &config_json(&cfg, false), &t, 1, StoreAs::F32);
    let e = TransformerRunner::from_hf_dir(&dir)
        .unwrap_err()
        .to_string();
    assert!(e.contains("lm_head.weight"), "{e}");
    // ...but the same files are fine when the config ties the embeddings.
    write_hf_dir(&dir, &config_json(&cfg, true), &t, 1, StoreAs::F32);
    TransformerRunner::from_hf_dir(&dir).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();

    // An unknown tensor (e.g. GPTQ side tensors) and a wrongly shaped tensor.
    let mut t = good_hf_tensors(&cfg);
    t.push((
        "model.layers.0.mlp.up_proj.qweight".into(),
        vec![4],
        vec![0.0; 4],
    ));
    let dir = temp_dir("unknown");
    write_hf_dir(&dir, &config_json(&cfg, false), &t, 1, StoreAs::F32);
    let e = TransformerRunner::from_hf_dir(&dir)
        .unwrap_err()
        .to_string();
    assert!(e.contains("up_proj.qweight"), "{e}");
    std::fs::remove_dir_all(&dir).unwrap();

    let mut t = good_hf_tensors(&cfg);
    // A runner-layout (not HF-layout) matrix: [in, out] differs from [out, in] when not square.
    let gate = t
        .iter_mut()
        .find(|x| x.0 == "model.layers.0.mlp.gate_proj.weight")
        .unwrap();
    gate.1 = vec![cfg.dim, cfg.hidden_dim];
    let dir = temp_dir("shape");
    write_hf_dir(&dir, &config_json(&cfg, false), &t, 1, StoreAs::F32);
    let e = TransformerRunner::from_hf_dir(&dir)
        .unwrap_err()
        .to_string();
    assert!(e.contains("gate_proj") && e.contains("shape"), "{e}");
    std::fs::remove_dir_all(&dir).unwrap();

    // A directory without weights.
    let dir = temp_dir("noweights");
    std::fs::write(
        dir.join("config.json"),
        config_json(&cfg, false).to_string(),
    )
    .unwrap();
    let e = TransformerRunner::from_hf_dir(&dir)
        .unwrap_err()
        .to_string();
    assert!(e.contains("model.safetensors"), "{e}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn is_hf_checkpoint_dir_needs_config_json() {
    let dir = temp_dir("detect");
    assert!(!is_hf_checkpoint_dir(&dir));
    std::fs::write(dir.join("config.json"), "{}").unwrap();
    assert!(is_hf_checkpoint_dir(&dir));
    assert!(!is_hf_checkpoint_dir(&dir.join("config.json")));
    std::fs::remove_dir_all(&dir).unwrap();
}
