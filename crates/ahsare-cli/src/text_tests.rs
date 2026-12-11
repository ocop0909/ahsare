//! CLI-level tests for Hugging Face import (`quantize <hf_dir>`) and text in / text out
//! (`infer --tokenizer --prompt`, `tokenize`), all on synthetic fixtures.

use crate::commands::{
    cmd_infer_opts, cmd_quantize_opts, cmd_tokenize, decode_continuation, CliError, InferOptions,
};
use ahsare_safetensors::{AhsqModel, Tokenizer, TransformerConfig, TransformerRunner};
use serde_json::json;

fn temp_dir(label: &str) -> std::path::PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir =
        std::env::temp_dir().join(format!("ahsare_cli_{label}_{}_{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// SentencePiece-style tokenizer with only byte tokens and `▁` (ids 0..=259).
fn sp_byte_tokenizer_json() -> String {
    let mut vocab = serde_json::Map::new();
    vocab.insert("<unk>".into(), json!(0));
    vocab.insert("<s>".into(), json!(1));
    vocab.insert("</s>".into(), json!(2));
    for b in 0..256 {
        vocab.insert(format!("<0x{b:02X}>"), json!(3 + b));
    }
    vocab.insert("▁".into(), json!(259));
    let special = |id: u32, content: &str| {
        json!({"id": id, "content": content, "special": true, "lstrip": false,
            "rstrip": false, "normalized": false, "single_word": false})
    };
    json!({
        "added_tokens": [special(0, "<unk>"), special(1, "<s>"), special(2, "</s>")],
        "normalizer": {"type": "Sequence", "normalizers": [
            {"type": "Prepend", "prepend": "▁"},
            {"type": "Replace", "pattern": {"String": " "}, "content": "▁"}]},
        "pre_tokenizer": null,
        "post_processor": {"type": "TemplateProcessing",
            "single": [{"SpecialToken": {"id": "<s>", "type_id": 0}}, {"Sequence": {"id": "A", "type_id": 0}}],
            "pair": [], "special_tokens": {"<s>": {"id": "<s>", "ids": [1], "tokens": ["<s>"]}}},
        "decoder": {"type": "Sequence", "decoders": [
            {"type": "Replace", "pattern": {"String": "▁"}, "content": " "},
            {"type": "ByteFallback"}, {"type": "Fuse"},
            {"type": "Strip", "content": " ", "start": 1, "stop": 0}]},
        "model": {"type": "BPE", "unk_token": "<unk>", "byte_fallback": true,
                  "vocab": vocab, "merges": []}
    })
    .to_string()
}

/// Byte-level (GPT-2 alphabet) tokenizer over the 256 byte symbols, ids 0..=255.
fn byte_level_tokenizer_json() -> String {
    let mut vocab = serde_json::Map::new();
    let mut extra = 0u32;
    for b in 0u32..256 {
        let printable =
            (33..=126).contains(&b) || (161..=172).contains(&b) || (174..=255).contains(&b);
        let c = if printable {
            char::from_u32(b).unwrap()
        } else {
            let c = char::from_u32(256 + extra).unwrap();
            extra += 1;
            c
        };
        vocab.insert(c.to_string(), json!(b));
    }
    json!({
        "added_tokens": [],
        "normalizer": null,
        "pre_tokenizer": {"type": "ByteLevel", "add_prefix_space": false, "use_regex": true},
        "post_processor": {"type": "ByteLevel"},
        "decoder": {"type": "ByteLevel"},
        "model": {"type": "BPE", "vocab": vocab, "merges": []}
    })
    .to_string()
}

#[test]
fn cli_quantizes_hf_directory_to_4_and_8_bit_and_tracks_the_16_bit_model() {
    use ahsare_safetensors::WeightBits;
    let dir = temp_dir("hf_intq");
    let cfg = TransformerConfig {
        vocab_size: 260,
        num_kv_heads: 2,
        ..TransformerConfig::demo_micro()
    };
    let hf = dir.join("hf");
    ahsare_safetensors::write_demo_hf_checkpoint_dir(&hf, &cfg, false).unwrap();
    let reference = TransformerRunner::from_hf_dir(&hf).unwrap();
    let tok_path = dir.join("tokenizer.json");
    std::fs::write(&tok_path, sp_byte_tokenizer_json()).unwrap();

    let mut sizes = Vec::new();
    for bits in [WeightBits::Int8, WeightBits::Int4] {
        let out = dir.join(format!("q{}.ahsq", bits.name()));
        cmd_quantize_opts(
            hf.to_str().unwrap(),
            Some(out.to_str().unwrap()),
            None,
            false,
            false,
            bits,
        )
        .unwrap();
        let model = AhsqModel::load(&std::fs::read(&out).unwrap()).unwrap();
        // No ternary layers; every projection has a scale tensor next to it.
        assert!(model.quantized_layers().is_empty());
        let scales = model
            .preserved_tensors()
            .iter()
            .filter(|t| ahsare_safetensors::intq::is_group_scale_name(&t.name))
            .count();
        assert_eq!(scales, cfg.num_layers * 7);
        sizes.push(std::fs::metadata(&out).unwrap().len());

        let runner = TransformerRunner::from_ahsq_owned(
            model.clone(),
            TransformerConfig::infer_from_ahsq(&model).unwrap(),
        )
        .unwrap();
        let (mut ca, mut cb) = (
            ahsare_safetensors::KvCache::new(&cfg),
            ahsare_safetensors::KvCache::new(&cfg),
        );
        let mut worst = 1.0_f64;
        for (pos, tok) in [5usize, 77, 130, 9, 200, 41].into_iter().enumerate() {
            let a = reference.forward_token(tok, pos, &mut ca).unwrap();
            let b = runner.forward_token(tok, pos, &mut cb).unwrap();
            let dot: f64 = a
                .iter()
                .zip(&b)
                .map(|(x, y)| f64::from(*x) * f64::from(*y))
                .sum();
            let na: f64 = a.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>().sqrt();
            let nb: f64 = b.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>().sqrt();
            worst = worst.min(dot / (na * nb));
        }
        let floor = if bits == WeightBits::Int8 {
            0.999
        } else {
            0.98
        };
        assert!(
            worst > floor,
            "{} bits: worst logit cosine {worst}",
            bits.name()
        );

        cmd_infer_opts(
            out.to_str().unwrap(),
            &InferOptions {
                tokens: 4,
                tokenizer: Some(tok_path.to_str().unwrap().to_string()),
                prompt: Some("Merhaba".to_string()),
                ..InferOptions::default()
            },
        )
        .unwrap();
    }
    assert!(
        sizes[1] < sizes[0],
        "4-bit {} vs 8-bit {}",
        sizes[1],
        sizes[0]
    );
    // 4-bit needs an even group size.
    let e = cmd_quantize_opts(
        hf.to_str().unwrap(),
        Some(dir.join("bad.ahsq").to_str().unwrap()),
        Some(5),
        false,
        false,
        WeightBits::Int4,
    )
    .unwrap_err();
    assert!(e.to_string().contains("even"), "{e}");
    assert!(!dir.join("bad.ahsq").exists());
}

#[test]
fn cli_quantizes_hf_directory_and_infers_text_in_text_out() {
    let dir = temp_dir("hf_text");
    for (label, tie, kv_heads, vocab, tok_json) in [
        ("sp", true, 2usize, 260usize, sp_byte_tokenizer_json()),
        ("bl", false, 4usize, 256usize, byte_level_tokenizer_json()),
    ] {
        let cfg = TransformerConfig {
            vocab_size: vocab,
            num_kv_heads: kv_heads,
            ..TransformerConfig::demo_micro()
        };
        let hf = dir.join(format!("hf_{label}"));
        ahsare_safetensors::write_demo_hf_checkpoint_dir(&hf, &cfg, tie).unwrap();
        let out = dir.join(format!("{label}.ahsq"));
        cmd_quantize_opts(
            hf.to_str().unwrap(),
            Some(out.to_str().unwrap()),
            None,
            false,
            false,
            ahsare_safetensors::WeightBits::Ternary,
        )
        .unwrap();

        // The config travelled in the file, and the LM head is in the runner's layout.
        let model = AhsqModel::load(&std::fs::read(&out).unwrap()).unwrap();
        let embedded = model.model_config().expect("embedded config");
        assert_eq!((embedded.num_heads, embedded.num_kv_heads), (4, kv_heads));
        let lm = model.get_preserved_tensor("lm_head.weight").unwrap();
        assert_eq!(lm.shape, vec![cfg.dim, vocab]);
        assert_eq!(model.quantized_layers().len(), cfg.num_layers * 7);

        let tok_path = dir.join(format!("tokenizer_{label}.json"));
        std::fs::write(&tok_path, &tok_json).unwrap();
        let prompt = "Merhaba dünya, Şanlı İstanbul";
        cmd_tokenize(tok_path.to_str().unwrap(), prompt, true).unwrap();
        cmd_infer_opts(
            out.to_str().unwrap(),
            &InferOptions {
                tokens: 6,
                tokenizer: Some(tok_path.to_str().unwrap().to_string()),
                prompt: Some(prompt.to_string()),
                ..InferOptions::default()
            },
        )
        .unwrap();

        // The same pipeline by hand: the decoded continuation extends the prompt text.
        let tok = Tokenizer::from_file(&tok_path).unwrap();
        let ids: Vec<usize> = tok.encode(prompt).iter().map(|&i| i as usize).collect();
        assert_eq!(
            tok.decode(&tok.encode(prompt)),
            prompt,
            "{label} round trip"
        );
        let runner = TransformerRunner::from_ahsq_owned(
            model.clone(),
            TransformerConfig::infer_from_ahsq(&model).unwrap(),
        )
        .unwrap();
        let gen = runner.generate_greedy(&ids, 6).unwrap();
        let (continuation, full) = decode_continuation(&tok, &ids, &gen.generated_tokens);
        assert!(full.starts_with(prompt), "{label}: {full:?}");
        assert_eq!(full, format!("{prompt}{continuation}"));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn decode_continuation_keeps_the_space_between_prompt_and_output() {
    let dir = temp_dir("cont");
    let path = dir.join("tokenizer.json");
    std::fs::write(&path, sp_byte_tokenizer_json()).unwrap();
    let tok = Tokenizer::from_file(&path).unwrap();
    let prompt = tok.encode("Merhaba");
    let full = tok.encode("Merhaba dünya");
    let prompt_usize: Vec<usize> = prompt.iter().map(|&i| i as usize).collect();
    let generated: Vec<usize> = full[prompt.len()..].iter().map(|&i| i as usize).collect();
    let (continuation, text) = decode_continuation(&tok, &prompt_usize, &generated);
    assert_eq!(continuation, " dünya");
    assert_eq!(text, "Merhaba dünya");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn infer_text_mode_argument_and_tokenizer_errors() {
    let dir = temp_dir("infer_errors");
    let cfg = TransformerConfig::demo_micro(); // vocab 256
    let hf = dir.join("hf");
    ahsare_safetensors::write_demo_hf_checkpoint_dir(&hf, &cfg, false).unwrap();
    let out = dir.join("m.ahsq");
    cmd_quantize_opts(
        hf.to_str().unwrap(),
        Some(out.to_str().unwrap()),
        None,
        true,
        false,
        ahsare_safetensors::WeightBits::Ternary,
    )
    .unwrap();
    let out_s = out.to_str().unwrap();
    let tok_path = dir.join("tokenizer.json");
    std::fs::write(&tok_path, sp_byte_tokenizer_json()).unwrap();
    let tok_s = tok_path.to_str().unwrap().to_string();

    // --prompt without --tokenizer and the reverse.
    let e = cmd_infer_opts(
        out_s,
        &InferOptions {
            prompt: Some("x".into()),
            ..InferOptions::default()
        },
    )
    .unwrap_err();
    assert!(e.to_string().contains("--tokenizer"), "{e}");
    let e = cmd_infer_opts(
        out_s,
        &InferOptions {
            tokenizer: Some(tok_s.clone()),
            ..InferOptions::default()
        },
    )
    .unwrap_err();
    assert!(e.to_string().contains("--prompt"), "{e}");
    // The demo model has no vocabulary.
    let e = cmd_infer_opts(
        "--demo",
        &InferOptions {
            tokenizer: Some(tok_s.clone()),
            prompt: Some("x".into()),
            ..InferOptions::default()
        },
    )
    .unwrap_err();
    assert!(e.to_string().contains("demo"), "{e}");
    // `▁` is id 259 but this model has 256 embedding rows: refused, not an index panic.
    let e = cmd_infer_opts(
        out_s,
        &InferOptions {
            tokenizer: Some(tok_s.clone()),
            prompt: Some("hello".into()),
            ..InferOptions::default()
        },
    )
    .unwrap_err();
    assert!(
        e.to_string().contains("does not belong to this model"),
        "{e}"
    );
    // Missing and unsupported tokenizer files.
    let missing = dir.join("nope.json");
    let e = cmd_infer_opts(
        out_s,
        &InferOptions {
            tokenizer: Some(missing.to_str().unwrap().into()),
            prompt: Some("x".into()),
            ..InferOptions::default()
        },
    )
    .unwrap_err();
    assert!(e.to_string().contains("nope.json"), "{e}");
    assert!(matches!(
        cmd_tokenize(missing.to_str().unwrap(), "x", true),
        Err(CliError::FileNotFound(_))
    ));
    let bad = dir.join("bad.json");
    std::fs::write(&bad, r#"{"model": {"type": "Unigram", "vocab": []}}"#).unwrap();
    let e = cmd_tokenize(bad.to_str().unwrap(), "x", true).unwrap_err();
    assert!(e.to_string().contains("Unigram"), "{e}");
    // A prompt longer than the context window: a clear error from the generator.
    let bl = dir.join("bl.json");
    std::fs::write(&bl, byte_level_tokenizer_json()).unwrap();
    let e = cmd_infer_opts(
        out_s,
        &InferOptions {
            tokenizer: Some(bl.to_str().unwrap().into()),
            prompt: Some("a".repeat(cfg.max_seq_len + 10)),
            ..InferOptions::default()
        },
    )
    .unwrap_err();
    assert!(e.to_string().contains("max_seq_len"), "{e}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cli_quantize_refuses_unsupported_hf_checkpoints() {
    let dir = temp_dir("hf_refuse");
    let hf = dir.join("hf");
    ahsare_safetensors::write_demo_hf_checkpoint_dir(&hf, &TransformerConfig::demo_micro(), false)
        .unwrap();
    let cfg_path = hf.join("config.json");
    let mut cfg: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&cfg_path).unwrap()).unwrap();
    cfg["rope_scaling"] = json!({"rope_type": "llama3", "factor": 8.0});
    std::fs::write(&cfg_path, cfg.to_string()).unwrap();
    let out = dir.join("never.ahsq");
    let e = cmd_quantize_opts(
        hf.to_str().unwrap(),
        Some(out.to_str().unwrap()),
        None,
        false,
        false,
        ahsare_safetensors::WeightBits::Ternary,
    )
    .unwrap_err();
    assert!(e.to_string().contains("rope_scaling"), "{e}");
    assert!(
        !out.exists(),
        "a refused import must not leave an output file"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
