//! Hugging Face `tokenizer.json` BPE tokenizer: encode text to token ids and back.
//!
//! Two flavours of the `"BPE"` model are supported:
//!
//! * **byte-level** (GPT-2, Llama 3, Qwen): the `ByteLevel` byte-to-unicode mapping with a
//!   pre-tokenizer split equivalent to the GPT-2 or Llama 3 regular expression, written by hand
//!   (no regex engine can express the `(?!\S)` look-ahead those patterns use);
//! * **SentencePiece-style** (Llama 2, Mistral): `Metaspace` (`▁`) handled by a `Prepend` /
//!   `Replace` normalizer or a `Metaspace` pre-tokenizer, with `byte_fallback` (`<0xNN>`) tokens.
//!
//! `added_tokens` are matched verbatim in the raw text (honouring `lstrip`, `rstrip` and
//! `single_word`), and the post-processor's single-sequence template supplies the BOS/EOS ids.
//! Anything the loader does not implement (another model type, an unknown normalizer or
//! pre-tokenizer, an unknown split pattern) is refused with an error naming it instead of being
//! silently approximated.
//!
//! Unicode classes use the `unicode-properties` general-category tables (`\p{L}`, `\p{N}`) and
//! `char::is_whitespace` (`\s`), so Turkish and other non-ASCII text splits as in the reference.

use std::collections::HashMap;
use std::path::Path;

use serde_json::Value;
use thiserror::Error;
use unicode_properties::{GeneralCategoryGroup, UnicodeGeneralCategory};

/// Errors from loading a tokenizer.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum TokenizerError {
    /// The file could not be read.
    #[error("tokenizer I/O error: {0}")]
    Io(String),
    /// The JSON is malformed or an essential field is missing or inconsistent.
    #[error("invalid tokenizer.json: {0}")]
    Invalid(String),
    /// A valid tokenizer that uses a feature this loader does not implement.
    #[error("unsupported tokenizer feature: {0}")]
    Unsupported(String),
}

type Result<T> = std::result::Result<T, TokenizerError>;

fn invalid<T>(msg: impl Into<String>) -> Result<T> {
    Err(TokenizerError::Invalid(msg.into()))
}

fn unsupported<T>(msg: impl Into<String>) -> Result<T> {
    Err(TokenizerError::Unsupported(msg.into()))
}

/// Which pre-tokenizer split regex a `Split` step or `ByteLevel` step stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SplitKind {
    /// `'s|'t|'re|'ve|'m|'ll|'d| ?\p{L}+| ?\p{N}+| ?[^\s\p{L}\p{N}]+|\s+(?!\S)|\s+`
    Gpt2,
    /// The Llama 3 pattern with `\p{N}{1,3}` digit groups.
    Llama3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PrependScheme {
    Always,
    First,
    Never,
}

#[derive(Debug, Clone)]
enum PreStep {
    Split(SplitKind),
    ByteLevel {
        add_prefix_space: bool,
        use_regex: bool,
    },
    Metaspace {
        replacement: char,
        prepend: PrependScheme,
        split: bool,
    },
}

#[derive(Debug, Clone)]
enum NormStep {
    Prepend(String),
    Replace { from: String, to: String },
}

#[derive(Debug, Clone)]
struct AddedToken {
    id: u32,
    content: String,
    special: bool,
    lstrip: bool,
    rstrip: bool,
    single_word: bool,
}

/// How token strings turn back into text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Flavour {
    ByteLevel,
    Plain,
}

/// A BPE tokenizer loaded from a Hugging Face `tokenizer.json`.
#[derive(Debug, Clone)]
pub struct Tokenizer {
    vocab: HashMap<String, u32>,
    id_to_token: Vec<Option<String>>,
    /// `(left id, right id) -> (rank, merged id)`.
    merges: HashMap<(u32, u32), (u32, u32)>,
    byte_fallback: bool,
    byte_tokens: [Option<u32>; 256],
    unk: Option<u32>,
    fuse_unk: bool,
    ignore_merges: bool,
    added: Vec<AddedToken>,
    added_by_id: HashMap<u32, usize>,
    normalizer: Vec<NormStep>,
    pre: Vec<PreStep>,
    flavour: Flavour,
    /// Character standing for a space in token strings (`▁`) in the plain flavour.
    space_char: Option<char>,
    /// Decoding removes the single leading space the encoder's prefix introduced.
    strip_leading_space: bool,
    prefix_ids: Vec<u32>,
    suffix_ids: Vec<u32>,
}

/// GPT-2 `bytes_to_unicode`: printable bytes map to themselves, the others to `256 + n`.
fn byte_to_char_table() -> [char; 256] {
    let mut table = ['\0'; 256];
    let mut extra = 0u32;
    for (b, slot) in table.iter_mut().enumerate() {
        let b = b as u32;
        let printable =
            (33..=126).contains(&b) || (161..=172).contains(&b) || (174..=255).contains(&b);
        *slot = if printable {
            char::from_u32(b).unwrap_or('\0')
        } else {
            let c = char::from_u32(256 + extra).unwrap_or('\0');
            extra += 1;
            c
        };
    }
    table
}

fn is_letter(c: char) -> bool {
    c.general_category_group() == GeneralCategoryGroup::Letter
}

fn is_number(c: char) -> bool {
    c.general_category_group() == GeneralCategoryGroup::Number
}

/// `[^\s\p{L}\p{N}]`
fn is_other(c: char) -> bool {
    !c.is_whitespace() && !is_letter(c) && !is_number(c)
}

/// Length of the contraction (`'s`, `'t`, `'re`, `'ve`, `'m`, `'ll`, `'d`) starting at `i`, 0 if none.
fn contraction_len(chars: &[char], i: usize, case_insensitive: bool) -> usize {
    if chars[i] != '\'' {
        return 0;
    }
    let get = |k: usize| {
        chars.get(i + k).map(|&c| {
            if case_insensitive {
                c.to_ascii_lowercase()
            } else {
                c
            }
        })
    };
    match get(1) {
        Some('s') | Some('t') | Some('m') | Some('d') => 2,
        Some('r') if get(2) == Some('e') => 3,
        Some('v') if get(2) == Some('e') => 3,
        Some('l') if get(2) == Some('l') => 3,
        _ => 0,
    }
}

/// End of the maximal run starting at `i` whose characters satisfy `pred`.
fn run_end(chars: &[char], i: usize, pred: impl Fn(char) -> bool) -> usize {
    let mut j = i;
    while j < chars.len() && pred(chars[j]) {
        j += 1;
    }
    j
}

/// The three whitespace alternatives shared by both patterns, tried at a whitespace character
/// `i`: `\s*[\r\n]+` (Llama 3 only), `\s+(?!\S)` and `\s+`.
fn whitespace_match(chars: &[char], i: usize, newline_alt: bool) -> usize {
    let e = run_end(chars, i, char::is_whitespace);
    if newline_alt {
        if let Some(k) = (i..e).rev().find(|&k| chars[k] == '\r' || chars[k] == '\n') {
            return k + 1;
        }
    }
    // `\s+(?!\S)`: the whole run when it ends the text or is followed by whitespace (it cannot
    // be, the run is maximal), otherwise all but the last whitespace character.
    if e == chars.len() {
        return e;
    }
    if e - i >= 2 {
        return e - 1;
    }
    e
}

/// End of the match starting at `i` for the Llama 3 pattern.
fn llama3_match(chars: &[char], i: usize) -> usize {
    let c = chars[i];
    let n = chars.len();
    let cl = contraction_len(chars, i, true);
    if cl > 0 {
        return i + cl;
    }
    // [^\r\n\p{L}\p{N}]?\p{L}+
    let letters_from = if is_letter(c) {
        Some(i)
    } else if c != '\r' && c != '\n' && !is_number(c) && i + 1 < n && is_letter(chars[i + 1]) {
        Some(i + 1)
    } else {
        None
    };
    if let Some(j) = letters_from {
        return run_end(chars, j, is_letter);
    }
    // \p{N}{1,3}
    if is_number(c) {
        let mut j = i;
        while j < n && j < i + 3 && is_number(chars[j]) {
            j += 1;
        }
        return j;
    }
    // ` ?[^\s\p{L}\p{N}]+[\r\n]*`
    let j = if c == ' ' { i + 1 } else { i };
    if j < n && is_other(chars[j]) {
        let e = run_end(chars, j, is_other);
        return run_end(chars, e, |x| x == '\r' || x == '\n');
    }
    whitespace_match(chars, i, true)
}

/// End of the match starting at `i` for the GPT-2 pattern.
fn gpt2_match(chars: &[char], i: usize) -> usize {
    let c = chars[i];
    let cl = contraction_len(chars, i, false);
    if cl > 0 {
        return i + cl;
    }
    let j = if c == ' ' { i + 1 } else { i };
    if j < chars.len() {
        if is_letter(chars[j]) {
            return run_end(chars, j, is_letter);
        }
        if is_number(chars[j]) {
            return run_end(chars, j, is_number);
        }
        if is_other(chars[j]) {
            return run_end(chars, j, is_other);
        }
    }
    whitespace_match(chars, i, false)
}

/// Splits `text` into the consecutive matches of the pattern `kind`.
fn regex_split(text: &str, kind: SplitKind) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let end = match kind {
            SplitKind::Gpt2 => gpt2_match(&chars, i),
            SplitKind::Llama3 => llama3_match(&chars, i),
        };
        // Every alternative consumes at least one character; guard against a logic slip anyway.
        let end = end.max(i + 1);
        out.push(chars[i..end].iter().collect());
        i = end;
    }
    out
}

/// Identifies a `Split` regular expression as one of the two supported patterns.
fn classify_split_pattern(pattern: &str) -> Result<SplitKind> {
    let compact: String = pattern.chars().filter(|c| !c.is_whitespace()).collect();
    if compact.contains("\\p{N}{1,3}") && compact.contains("[\\r\\n]") {
        return Ok(SplitKind::Llama3);
    }
    if compact.contains("?\\p{N}+") && compact.contains("\\s+(?!\\S)") {
        return Ok(SplitKind::Gpt2);
    }
    unsupported(format!(
        "pre-tokenizer Split pattern {pattern:?} (only the GPT-2 and Llama 3 patterns are implemented)"
    ))
}

fn jstr<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

fn jbool(v: &Value, key: &str, default: bool) -> bool {
    v.get(key).and_then(Value::as_bool).unwrap_or(default)
}

fn parse_normalizer(v: &Value, out: &mut Vec<NormStep>) -> Result<()> {
    if v.is_null() {
        return Ok(());
    }
    match jstr(v, "type") {
        Some("Sequence") => {
            for n in v
                .get("normalizers")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                parse_normalizer(n, out)?;
            }
            Ok(())
        }
        Some("Prepend") => {
            let s = jstr(v, "prepend").unwrap_or("").to_string();
            out.push(NormStep::Prepend(s));
            Ok(())
        }
        Some("Replace") => {
            let pat = v.get("pattern").cloned().unwrap_or(Value::Null);
            let from = match pat.get("String").and_then(Value::as_str) {
                Some(s) => s.to_string(),
                None => return unsupported("normalizer Replace with a Regex pattern"),
            };
            let to = jstr(v, "content").unwrap_or("").to_string();
            out.push(NormStep::Replace { from, to });
            Ok(())
        }
        Some(other) => unsupported(format!("normalizer {other:?}")),
        None => invalid("normalizer without a type"),
    }
}

fn parse_prepend_scheme(v: &Value) -> Result<PrependScheme> {
    if let Some(s) = jstr(v, "prepend_scheme") {
        return match s {
            "always" => Ok(PrependScheme::Always),
            "first" => Ok(PrependScheme::First),
            "never" => Ok(PrependScheme::Never),
            other => unsupported(format!("Metaspace prepend_scheme {other:?}")),
        };
    }
    // Older files carry `add_prefix_space` instead.
    Ok(if jbool(v, "add_prefix_space", true) {
        PrependScheme::Always
    } else {
        PrependScheme::Never
    })
}

fn parse_replacement(v: &Value) -> Result<char> {
    let s = jstr(v, "replacement").unwrap_or("▁");
    let mut it = s.chars();
    match (it.next(), it.next()) {
        (Some(c), None) => Ok(c),
        _ => unsupported(format!(
            "Metaspace replacement {s:?} (must be one character)"
        )),
    }
}

fn parse_pre_tokenizer(v: &Value, out: &mut Vec<PreStep>) -> Result<()> {
    if v.is_null() {
        return Ok(());
    }
    match jstr(v, "type") {
        Some("Sequence") => {
            for p in v
                .get("pretokenizers")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                parse_pre_tokenizer(p, out)?;
            }
            Ok(())
        }
        Some("ByteLevel") => {
            out.push(PreStep::ByteLevel {
                add_prefix_space: jbool(v, "add_prefix_space", false),
                use_regex: jbool(v, "use_regex", true),
            });
            Ok(())
        }
        Some("Metaspace") => {
            out.push(PreStep::Metaspace {
                replacement: parse_replacement(v)?,
                prepend: parse_prepend_scheme(v)?,
                split: jbool(v, "split", true),
            });
            Ok(())
        }
        Some("Split") => {
            let behavior = jstr(v, "behavior").unwrap_or("Isolated");
            if behavior != "Isolated" || jbool(v, "invert", false) {
                return unsupported(format!(
                    "pre-tokenizer Split with behavior {behavior:?} / invert (only Isolated, not inverted)"
                ));
            }
            let pattern = match v
                .get("pattern")
                .and_then(|p| p.get("Regex"))
                .and_then(Value::as_str)
            {
                Some(p) => p,
                None => return unsupported("pre-tokenizer Split with a non-Regex pattern"),
            };
            out.push(PreStep::Split(classify_split_pattern(pattern)?));
            Ok(())
        }
        Some(other) => unsupported(format!("pre-tokenizer {other:?}")),
        None => invalid("pre_tokenizer without a type"),
    }
}

/// Collects the characters the decoder section names (`Metaspace` replacement, `Strip`, ...).
struct DecoderInfo {
    byte_level: bool,
    metaspace: Option<(char, PrependScheme)>,
    strip_start: bool,
}

fn scan_decoder(v: &Value, info: &mut DecoderInfo) {
    match jstr(v, "type") {
        Some("Sequence") => {
            for d in v
                .get("decoders")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                scan_decoder(d, info);
            }
        }
        Some("ByteLevel") => info.byte_level = true,
        Some("Metaspace") => {
            if let (Ok(r), Ok(p)) = (parse_replacement(v), parse_prepend_scheme(v)) {
                info.metaspace = Some((r, p));
            }
        }
        Some("Strip") if v.get("start").and_then(Value::as_u64).unwrap_or(0) >= 1 => {
            info.strip_start = true;
        }
        _ => {}
    }
}

/// `(prefix, suffix)` ids the post-processor adds around a single sequence.
fn parse_post_processor(
    v: &Value,
    lookup: &dyn Fn(&str) -> Option<u32>,
) -> Result<(Vec<u32>, Vec<u32>)> {
    if v.is_null() {
        return Ok((Vec::new(), Vec::new()));
    }
    match jstr(v, "type") {
        Some("ByteLevel") => Ok((Vec::new(), Vec::new())),
        Some("Sequence") => {
            let (mut prefix, mut suffix) = (Vec::new(), Vec::new());
            for p in v
                .get("processors")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let (pre, suf) = parse_post_processor(p, lookup)?;
                // Each processor wraps the output of the previous one.
                let mut np = pre;
                np.extend(prefix);
                prefix = np;
                suffix.extend(suf);
            }
            Ok((prefix, suffix))
        }
        Some("TemplateProcessing") => {
            let single = v.get("single").and_then(Value::as_array).ok_or_else(|| {
                TokenizerError::Invalid("TemplateProcessing without a 'single' template".into())
            })?;
            let specials = v.get("special_tokens");
            let (mut prefix, mut suffix) = (Vec::new(), Vec::new());
            let mut seen_sequence = false;
            for item in single {
                if item.get("Sequence").is_some() {
                    seen_sequence = true;
                } else if let Some(st) = item.get("SpecialToken") {
                    let name = jstr(st, "id").unwrap_or("");
                    let id = specials
                        .and_then(|s| s.get(name))
                        .and_then(|e| e.get("ids"))
                        .and_then(Value::as_array)
                        .and_then(|a| a.first())
                        .and_then(Value::as_u64)
                        .map(|n| n as u32)
                        .or_else(|| lookup(name));
                    let id = match id {
                        Some(id) => id,
                        None => {
                            return invalid(format!(
                                "post-processor special token {name:?} is not in the vocabulary"
                            ))
                        }
                    };
                    if seen_sequence {
                        suffix.push(id);
                    } else {
                        prefix.push(id);
                    }
                } else {
                    return unsupported(
                        "TemplateProcessing item that is neither Sequence nor SpecialToken",
                    );
                }
            }
            Ok((prefix, suffix))
        }
        Some(kind @ ("BertProcessing" | "RobertaProcessing")) => {
            let pair_id = |key: &str| -> Result<u32> {
                let a = v.get(key).and_then(Value::as_array);
                match a.and_then(|a| a.get(1)).and_then(Value::as_u64) {
                    Some(n) => Ok(n as u32),
                    None => invalid(format!("{kind} is missing '{key}'")),
                }
            };
            Ok((vec![pair_id("cls")?], vec![pair_id("sep")?]))
        }
        Some(other) => unsupported(format!("post-processor {other:?}")),
        None => invalid("post_processor without a type"),
    }
}

fn parse_added_tokens(root: &Value) -> Result<Vec<AddedToken>> {
    let mut out = Vec::new();
    for t in root
        .get("added_tokens")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let id = t
            .get("id")
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok());
        let content = jstr(t, "content");
        match (id, content) {
            (Some(id), Some(content)) if !content.is_empty() => out.push(AddedToken {
                id,
                content: content.to_string(),
                special: jbool(t, "special", false),
                lstrip: jbool(t, "lstrip", false),
                rstrip: jbool(t, "rstrip", false),
                single_word: jbool(t, "single_word", false),
            }),
            _ => return invalid("added_tokens entry without a numeric id and non-empty content"),
        }
    }
    Ok(out)
}

impl Tokenizer {
    /// Loads a `tokenizer.json` file.
    pub fn from_file(path: &Path) -> Result<Self> {
        let bytes = std::fs::read(path)
            .map_err(|e| TokenizerError::Io(format!("{}: {e}", path.display())))?;
        Self::from_json_bytes(&bytes)
    }

    /// Parses `tokenizer.json` bytes.
    pub fn from_json_bytes(bytes: &[u8]) -> Result<Self> {
        let root: Value = serde_json::from_slice(bytes)
            .map_err(|e| TokenizerError::Invalid(format!("not valid JSON: {e}")))?;
        let model = root
            .get("model")
            .filter(|m| m.is_object())
            .ok_or_else(|| TokenizerError::Invalid("missing 'model' object".into()))?;
        match jstr(model, "type") {
            Some("BPE") | None => {}
            Some(other) => {
                return unsupported(format!(
                    "model type {other:?} (only \"BPE\" is implemented)"
                ))
            }
        }
        for key in ["continuing_subword_prefix", "end_of_word_suffix"] {
            if jstr(model, key).is_some_and(|s| !s.is_empty()) {
                return unsupported(format!("BPE model field '{key}'"));
            }
        }

        let vocab_obj = model
            .get("vocab")
            .and_then(Value::as_object)
            .ok_or_else(|| TokenizerError::Invalid("model.vocab must be an object".into()))?;
        let mut vocab = HashMap::with_capacity(vocab_obj.len());
        let mut max_id = 0u32;
        for (tok, id) in vocab_obj {
            let id = id
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .ok_or_else(|| {
                    TokenizerError::Invalid(format!("vocab id of {tok:?} is not a u32"))
                })?;
            max_id = max_id.max(id);
            vocab.insert(tok.clone(), id);
        }

        let added = parse_added_tokens(&root)?;
        for a in &added {
            max_id = max_id.max(a.id);
        }
        if max_id as usize >= 1 << 28 {
            return invalid(format!("token id {max_id} is implausibly large"));
        }
        let mut id_to_token: Vec<Option<String>> = vec![None; max_id as usize + 1];
        for (tok, &id) in &vocab {
            id_to_token[id as usize] = Some(tok.clone());
        }
        let mut added_by_id = HashMap::new();
        for (idx, a) in added.iter().enumerate() {
            id_to_token[a.id as usize] = Some(a.content.clone());
            added_by_id.insert(a.id, idx);
        }

        let mut merges = HashMap::new();
        for (rank, m) in model
            .get("merges")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .enumerate()
        {
            let (a, b) = match m {
                Value::String(s) => match s.split_once(' ') {
                    Some((a, b)) => (a.to_string(), b.to_string()),
                    None => return invalid(format!("merge #{rank} {s:?} has no space")),
                },
                Value::Array(p) if p.len() == 2 => match (p[0].as_str(), p[1].as_str()) {
                    (Some(a), Some(b)) => (a.to_string(), b.to_string()),
                    _ => return invalid(format!("merge #{rank} is not a pair of strings")),
                },
                _ => return invalid(format!("merge #{rank} is neither a string nor a pair")),
            };
            let merged = format!("{a}{b}");
            let (ia, ib, im) = match (vocab.get(&a), vocab.get(&b), vocab.get(&merged)) {
                (Some(&ia), Some(&ib), Some(&im)) => (ia, ib, im),
                _ => {
                    return invalid(format!(
                    "merge #{rank} ({a:?} + {b:?}) refers to a token missing from the vocabulary"
                ))
                }
            };
            merges.entry((ia, ib)).or_insert((rank as u32, im));
        }

        let byte_fallback = jbool(model, "byte_fallback", false);
        let mut byte_tokens = [None; 256];
        if byte_fallback {
            for (b, slot) in byte_tokens.iter_mut().enumerate() {
                *slot = vocab.get(&format!("<0x{b:02X}>")).copied();
            }
        }
        let unk = match jstr(model, "unk_token") {
            Some(name) => Some(vocab.get(name).copied().ok_or_else(|| {
                TokenizerError::Invalid(format!("unk_token {name:?} is not in the vocabulary"))
            })?),
            None => None,
        };

        let mut normalizer = Vec::new();
        parse_normalizer(
            root.get("normalizer").unwrap_or(&Value::Null),
            &mut normalizer,
        )?;
        let mut pre = Vec::new();
        parse_pre_tokenizer(root.get("pre_tokenizer").unwrap_or(&Value::Null), &mut pre)?;

        let mut dec = DecoderInfo {
            byte_level: false,
            metaspace: None,
            strip_start: false,
        };
        if let Some(d) = root.get("decoder") {
            scan_decoder(d, &mut dec);
        }
        let pre_byte_level = pre.iter().any(|p| matches!(p, PreStep::ByteLevel { .. }));
        let flavour = if dec.byte_level || pre_byte_level {
            Flavour::ByteLevel
        } else {
            Flavour::Plain
        };

        // The character that stands for a space, and whether the encoder prepends one.
        let mut space_char = dec.metaspace.map(|(c, _)| c);
        let mut prepends_space = dec.strip_start;
        for p in &pre {
            if let PreStep::Metaspace {
                replacement,
                prepend,
                ..
            } = p
            {
                space_char = Some(*replacement);
                prepends_space |= *prepend != PrependScheme::Never;
            }
        }
        for n in &normalizer {
            match n {
                NormStep::Replace { from, to } if from == " " && to.chars().count() == 1 => {
                    space_char = to.chars().next();
                }
                NormStep::Prepend(s) if !s.is_empty() => prepends_space = true,
                _ => {}
            }
        }
        if let Some((_, p)) = dec.metaspace {
            prepends_space |= p != PrependScheme::Never;
        }

        let lookup = |name: &str| -> Option<u32> {
            vocab
                .get(name)
                .copied()
                .or_else(|| added.iter().find(|a| a.content == name).map(|a| a.id))
        };
        let (prefix_ids, suffix_ids) =
            parse_post_processor(root.get("post_processor").unwrap_or(&Value::Null), &lookup)?;

        Ok(Self {
            vocab,
            id_to_token,
            merges,
            byte_fallback,
            byte_tokens,
            unk,
            fuse_unk: jbool(model, "fuse_unk", false),
            ignore_merges: jbool(model, "ignore_merges", false),
            added,
            added_by_id,
            normalizer,
            pre,
            flavour,
            space_char: if flavour == Flavour::Plain {
                space_char
            } else {
                None
            },
            strip_leading_space: flavour == Flavour::Plain && prepends_space,
            prefix_ids,
            suffix_ids,
        })
    }

    /// One more than the largest token id (the embedding rows a model needs to cover).
    pub fn vocab_size(&self) -> usize {
        self.id_to_token.len()
    }

    /// Id of the token with exactly this text (model vocabulary or added token).
    pub fn token_to_id(&self, token: &str) -> Option<u32> {
        self.vocab
            .get(token)
            .copied()
            .or_else(|| self.added.iter().find(|a| a.content == token).map(|a| a.id))
    }

    /// The text of token `id`, as stored in the vocabulary (byte-level tokens use the
    /// byte-to-unicode alphabet).
    pub fn id_to_token(&self, id: u32) -> Option<&str> {
        self.id_to_token.get(id as usize)?.as_deref()
    }

    /// Ids the post-processor puts before a single sequence (typically BOS).
    pub fn prefix_ids(&self) -> &[u32] {
        &self.prefix_ids
    }

    /// Ids the post-processor puts after a single sequence (typically EOS, usually empty).
    pub fn suffix_ids(&self) -> &[u32] {
        &self.suffix_ids
    }

    /// Encodes `text`, adding the post-processor's special tokens (BOS) when the tokenizer has any.
    pub fn encode(&self, text: &str) -> Vec<u32> {
        self.encode_with(text, true)
    }

    /// Encodes `text`; `add_special_tokens` controls the post-processor's prefix and suffix.
    /// Added tokens that appear in the text itself are always matched.
    pub fn encode_with(&self, text: &str, add_special_tokens: bool) -> Vec<u32> {
        let mut out = Vec::new();
        if add_special_tokens {
            out.extend_from_slice(&self.prefix_ids);
        }
        for seg in self.split_added(text) {
            match seg {
                Segment::Token(id) => out.push(id),
                Segment::Text { text, first } => self.encode_text_segment(text, first, &mut out),
            }
        }
        if add_special_tokens {
            out.extend_from_slice(&self.suffix_ids);
        }
        out
    }

    /// Splits `text` around verbatim occurrences of the added tokens (leftmost, longest).
    fn split_added<'t>(&self, text: &'t str) -> Vec<Segment<'t>> {
        if self.added.is_empty() {
            return if text.is_empty() {
                Vec::new()
            } else {
                vec![Segment::Text { text, first: true }]
            };
        }
        let mut segs = Vec::new();
        let mut last = 0usize;
        let mut pos = 0usize;
        let push_text = |segs: &mut Vec<Segment<'t>>, start: usize, end: usize, strip_end: bool| {
            let mut s = &text[start..end];
            if strip_end {
                s = s.trim_end();
            }
            if !s.is_empty() {
                segs.push(Segment::Text {
                    text: s,
                    first: start == 0,
                });
            }
        };
        while pos < text.len() {
            let rest = &text[pos..];
            let mut best: Option<&AddedToken> = None;
            for a in &self.added {
                if rest.starts_with(a.content.as_str())
                    && best.is_none_or(|b| a.content.len() > b.content.len())
                    && (!a.single_word || word_boundary(text, pos, pos + a.content.len()))
                {
                    best = Some(a);
                }
            }
            match best {
                Some(a) => {
                    push_text(&mut segs, last, pos, a.lstrip);
                    segs.push(Segment::Token(a.id));
                    pos += a.content.len();
                    if a.rstrip {
                        pos += text[pos..].len() - text[pos..].trim_start().len();
                    }
                    last = pos;
                }
                None => {
                    pos += rest.chars().next().map_or(1, char::len_utf8);
                }
            }
        }
        push_text(&mut segs, last, text.len(), false);
        segs
    }

    fn encode_text_segment(&self, text: &str, first: bool, out: &mut Vec<u32>) {
        let mut normalized = text.to_string();
        for step in &self.normalizer {
            match step {
                NormStep::Prepend(p) => {
                    if !normalized.is_empty() {
                        normalized.insert_str(0, p);
                    }
                }
                NormStep::Replace { from, to } => {
                    normalized = normalized.replace(from.as_str(), to);
                }
            }
        }
        let mut pieces = vec![normalized];
        for step in &self.pre {
            pieces = self.apply_pre_step(step, pieces, first);
        }
        for piece in pieces {
            if piece.is_empty() {
                continue;
            }
            if self.ignore_merges {
                if let Some(&id) = self.vocab.get(&piece) {
                    out.push(id);
                    continue;
                }
            }
            self.bpe(&piece, out);
        }
    }

    fn apply_pre_step(&self, step: &PreStep, pieces: Vec<String>, first: bool) -> Vec<String> {
        match step {
            PreStep::Split(kind) => pieces.iter().flat_map(|p| regex_split(p, *kind)).collect(),
            PreStep::ByteLevel {
                add_prefix_space,
                use_regex,
            } => {
                let table = byte_to_char_table();
                let mut pieces = pieces;
                if *add_prefix_space {
                    if let Some(p0) = pieces.first_mut() {
                        if !p0.starts_with(' ') {
                            p0.insert(0, ' ');
                        }
                    }
                }
                if *use_regex {
                    pieces = pieces
                        .iter()
                        .flat_map(|p| regex_split(p, SplitKind::Gpt2))
                        .collect();
                }
                pieces
                    .iter()
                    .map(|p| p.bytes().map(|b| table[b as usize]).collect())
                    .collect()
            }
            PreStep::Metaspace {
                replacement,
                prepend,
                split,
            } => {
                let mut out = Vec::new();
                for (idx, p) in pieces.iter().enumerate() {
                    let mut s: String = p
                        .chars()
                        .map(|c| if c == ' ' { *replacement } else { c })
                        .collect();
                    let do_prepend = match prepend {
                        PrependScheme::Always => true,
                        PrependScheme::First => first && idx == 0,
                        PrependScheme::Never => false,
                    };
                    if do_prepend && !s.is_empty() && !s.starts_with(*replacement) {
                        s.insert(0, *replacement);
                    }
                    if *split {
                        // MergedWithNext: every replacement character starts a new piece.
                        let mut cur = String::new();
                        for c in s.chars() {
                            if c == *replacement && !cur.is_empty() {
                                out.push(std::mem::take(&mut cur));
                            }
                            cur.push(c);
                        }
                        if !cur.is_empty() {
                            out.push(cur);
                        }
                    } else {
                        out.push(s);
                    }
                }
                out
            }
        }
    }

    /// Byte-pair-encodes one pre-token and appends its ids to `out`.
    fn bpe(&self, piece: &str, out: &mut Vec<u32>) {
        let mut syms: Vec<u32> = Vec::with_capacity(piece.len());
        let mut last_was_unk = false;
        let mut buf = [0u8; 4];
        for ch in piece.chars() {
            let s: &str = ch.encode_utf8(&mut buf);
            if let Some(&id) = self.vocab.get(s) {
                syms.push(id);
                last_was_unk = false;
                continue;
            }
            if self.byte_fallback {
                let bytes = s.as_bytes();
                if bytes
                    .iter()
                    .all(|&b| self.byte_tokens[b as usize].is_some())
                {
                    syms.extend(bytes.iter().filter_map(|&b| self.byte_tokens[b as usize]));
                    last_was_unk = false;
                    continue;
                }
            }
            if let Some(unk) = self.unk {
                if !(self.fuse_unk && last_was_unk) {
                    syms.push(unk);
                }
                last_was_unk = true;
            }
        }
        loop {
            let mut best: Option<(u32, usize, u32)> = None;
            for i in 0..syms.len().saturating_sub(1) {
                if let Some(&(rank, merged)) = self.merges.get(&(syms[i], syms[i + 1])) {
                    if best.is_none_or(|(r, _, _)| rank < r) {
                        best = Some((rank, i, merged));
                    }
                }
            }
            match best {
                Some((_, i, merged)) => {
                    syms[i] = merged;
                    syms.remove(i + 1);
                }
                None => break,
            }
        }
        out.extend(syms);
    }

    /// Decodes `ids` to text, dropping special tokens (BOS, EOS, chat markers).
    /// Ids outside the vocabulary are skipped. Invalid UTF-8 (a multi-byte character cut
    /// between tokens) becomes U+FFFD.
    pub fn decode(&self, ids: &[u32]) -> String {
        self.decode_with(ids, true)
    }

    /// [`decode`](Self::decode) with control over whether special tokens are kept as text.
    pub fn decode_with(&self, ids: &[u32], skip_special_tokens: bool) -> String {
        let table = byte_to_char_table();
        let mut inverse: HashMap<char, u8> = HashMap::new();
        if self.flavour == Flavour::ByteLevel {
            for (b, &c) in table.iter().enumerate() {
                inverse.insert(c, b as u8);
            }
        }
        let mut bytes: Vec<u8> = Vec::new();
        let mut strip_pending = self.strip_leading_space;
        for &id in ids {
            let Some(tok) = self.id_to_token(id) else {
                continue;
            };
            if let Some(&idx) = self.added_by_id.get(&id) {
                if self.added[idx].special && skip_special_tokens {
                    continue;
                }
                bytes.extend_from_slice(tok.as_bytes());
                continue;
            }
            match self.flavour {
                Flavour::ByteLevel => {
                    for c in tok.chars() {
                        match inverse.get(&c) {
                            Some(&b) => bytes.push(b),
                            None => {
                                let mut buf = [0u8; 4];
                                bytes.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
                            }
                        }
                    }
                }
                Flavour::Plain => {
                    let mut piece: Vec<u8> = Vec::new();
                    match self.byte_fallback.then(|| parse_byte_token(tok)).flatten() {
                        Some(b) => piece.push(b),
                        None => {
                            for c in tok.chars() {
                                let c = if Some(c) == self.space_char { ' ' } else { c };
                                let mut buf = [0u8; 4];
                                piece.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
                            }
                        }
                    }
                    // The encoder's prefix space belongs to the first ordinary token.
                    if strip_pending {
                        strip_pending = false;
                        if piece.first() == Some(&b' ') {
                            piece.remove(0);
                        }
                    }
                    bytes.extend_from_slice(&piece);
                }
            }
        }
        String::from_utf8_lossy(&bytes).into_owned()
    }
}

enum Segment<'t> {
    Text { text: &'t str, first: bool },
    Token(u32),
}

/// `true` when `text[start..end]` is delimited by non-word characters on both sides.
fn word_boundary(text: &str, start: usize, end: usize) -> bool {
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let before = text[..start].chars().next_back();
    let after = text[end..].chars().next();
    !before.is_some_and(is_word) && !after.is_some_and(is_word)
}

/// `<0xNN>` -> `NN`.
fn parse_byte_token(tok: &str) -> Option<u8> {
    let hex = tok.strip_prefix("<0x")?.strip_suffix('>')?;
    if hex.len() != 2 {
        return None;
    }
    u8::from_str_radix(hex, 16).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn splits(kind: SplitKind, s: &str) -> Vec<String> {
        regex_split(s, kind)
    }

    #[test]
    fn llama3_split_matches_reference_pattern() {
        let k = SplitKind::Llama3;
        assert_eq!(
            splits(k, "Hello, world! 12345"),
            ["Hello", ",", " world", "!", " ", "123", "45"]
        );
        assert_eq!(splits(k, "I'M don't"), ["I", "'M", " don", "'t"]);
        assert_eq!(splits(k, "(abc)"), ["(abc", ")"]);
        assert_eq!(splits(k, "a\n\n  b"), ["a", "\n\n", " ", " b"]);
        assert_eq!(splits(k, "x!!\n"), ["x", "!!\n"]);
        assert_eq!(splits(k, "end  "), ["end", "  "]);
        assert_eq!(splits(k, "a   b"), ["a", "  ", " b"]);
        // Turkish letters (dotted/dotless i, cedilla, breve) are letters, not separators.
        assert_eq!(splits(k, "Şanlı İstanbul"), ["Şanlı", " İstanbul"]);
        assert!(splits(k, "").is_empty());
    }

    #[test]
    fn gpt2_split_matches_reference_pattern() {
        let k = SplitKind::Gpt2;
        assert_eq!(
            splits(k, "Hello, world! 12345"),
            ["Hello", ",", " world", "!", " 12345"]
        );
        // Contractions are case-sensitive in the GPT-2 pattern.
        assert_eq!(splits(k, "it's IT'S"), ["it", "'s", " IT", "'", "S"]);
        assert_eq!(splits(k, "a  b"), ["a", " ", " b"]);
        assert_eq!(splits(k, "ğüşiöç x"), ["ğüşiöç", " x"]);
        assert_eq!(splits(k, "tab\t\tend"), ["tab", "\t", "\t", "end"]);
    }

    /// Byte-level fixture: the 256 byte symbols (ids 0..=255) followed by merged tokens.
    fn byte_level_json(merges: &[(&str, &str)], extra: Value, pre: Value) -> Value {
        let table = byte_to_char_table();
        let mut vocab = serde_json::Map::new();
        for (b, c) in table.iter().enumerate() {
            vocab.insert(c.to_string(), json!(b));
        }
        let mut next = 256;
        let mut merge_list = Vec::new();
        for (a, b) in merges {
            let merged = format!("{a}{b}");
            if !vocab.contains_key(&merged) {
                vocab.insert(merged, json!(next));
                next += 1;
            }
            merge_list.push(json!(format!("{a} {b}")));
        }
        let mut root = json!({
            "added_tokens": [],
            "normalizer": null,
            "pre_tokenizer": pre,
            "post_processor": null,
            "decoder": {"type": "ByteLevel", "add_prefix_space": true, "trim_offsets": true, "use_regex": true},
            "model": {"type": "BPE", "vocab": vocab, "merges": merge_list}
        });
        if let Some(obj) = extra.as_object() {
            for (k, v) in obj {
                root[k] = v.clone();
            }
        }
        root
    }

    fn gpt2_pre() -> Value {
        json!({"type": "ByteLevel", "add_prefix_space": false, "trim_offsets": true, "use_regex": true})
    }

    fn tok(v: &Value) -> Tokenizer {
        Tokenizer::from_json_bytes(v.to_string().as_bytes()).unwrap()
    }

    fn bl(s: &str) -> String {
        let t = byte_to_char_table();
        s.bytes().map(|b| t[b as usize]).collect()
    }

    #[test]
    fn byte_level_applies_merges_in_rank_order() {
        let t1 = tok(&byte_level_json(
            &[("b", "c"), ("a", "b")],
            json!({}),
            gpt2_pre(),
        ));
        let abc = |t: &Tokenizer| -> Vec<String> {
            t.encode("abc")
                .iter()
                .map(|&i| t.id_to_token(i).unwrap().to_string())
                .collect()
        };
        assert_eq!(abc(&t1), ["a", "bc"]);
        let t2 = tok(&byte_level_json(
            &[("a", "b"), ("b", "c")],
            json!({}),
            gpt2_pre(),
        ));
        assert_eq!(abc(&t2), ["ab", "c"]);
        // Chained merges keep merging: (b c) then (a bc).
        let t3 = tok(&byte_level_json(
            &[("b", "c"), ("a", "bc")],
            json!({}),
            gpt2_pre(),
        ));
        assert_eq!(abc(&t3), ["abc"]);
        assert_eq!(t3.decode(&t3.encode("abc")), "abc");
    }

    #[test]
    fn byte_level_turkish_and_emoji_round_trip() {
        // Merge the two UTF-8 bytes of 'ş' (C5 9F) and of 'ü' (C3 BC) into single tokens.
        let sh = bl("ş");
        let ue = bl("ü");
        let (s1, s2) = {
            let mut it = sh.chars();
            (
                it.next().unwrap().to_string(),
                it.next().unwrap().to_string(),
            )
        };
        let (u1, u2) = {
            let mut it = ue.chars();
            (
                it.next().unwrap().to_string(),
                it.next().unwrap().to_string(),
            )
        };
        let t = tok(&byte_level_json(
            &[(&s1, &s2), (&u1, &u2)],
            json!({}),
            gpt2_pre(),
        ));
        let ids = t.encode("şüş");
        assert_eq!(ids.len(), 3, "each merged letter is one token: {ids:?}");
        assert_eq!(t.decode(&ids), "şüş");
        // Unmerged characters fall back to their bytes and still round-trip.
        for text in [
            "Merhaba dünya, nasılsın? İstanbul'da hava çok güzel.",
            "ığğ ÇĞİÖŞÜ 😀 日本語\n\ttab",
            "",
            "  leading and trailing  ",
        ] {
            assert_eq!(t.decode(&t.encode(text)), text, "round trip of {text:?}");
        }
    }

    #[test]
    fn byte_level_special_tokens_are_matched_verbatim() {
        let mut j = byte_level_json(&[("a", "b")], json!({}), gpt2_pre());
        j["added_tokens"] = json!([
            {"id": 500, "content": "<|eot|>", "special": true, "lstrip": false, "rstrip": false, "normalized": false, "single_word": false},
            {"id": 501, "content": "<|begin|>", "special": true, "lstrip": false, "rstrip": false, "normalized": false, "single_word": false}
        ]);
        j["post_processor"] = json!({
            "type": "TemplateProcessing",
            "single": [{"SpecialToken": {"id": "<|begin|>", "type_id": 0}}, {"Sequence": {"id": "A", "type_id": 0}}],
            "pair": [],
            "special_tokens": {"<|begin|>": {"id": "<|begin|>", "ids": [501], "tokens": ["<|begin|>"]}}
        });
        let t = tok(&j);
        assert_eq!(t.vocab_size(), 502);
        let ids = t.encode("ab<|eot|>ab");
        let ab = t.token_to_id(&bl("ab")).unwrap();
        assert_eq!(ids, [501, ab, 500, ab]);
        assert_eq!(t.encode_with("ab", false), [ab]);
        // Specials are dropped by decode and kept by decode_with(.., false).
        assert_eq!(t.decode(&ids), "abab");
        assert_eq!(t.decode_with(&ids, false), "<|begin|>ab<|eot|>ab");
        assert_eq!(t.prefix_ids(), [501]);
        assert!(t.suffix_ids().is_empty());
    }

    #[test]
    fn llama3_style_sequence_pre_tokenizer_and_ignore_merges() {
        let pre = json!({"type": "Sequence", "pretokenizers": [
            {"type": "Split",
             "pattern": {"Regex": "(?i:'s|'t|'re|'ve|'m|'ll|'d)|[^\\r\\n\\p{L}\\p{N}]?\\p{L}+|\\p{N}{1,3}| ?[^\\s\\p{L}\\p{N}]+[\\r\\n]*|\\s*[\\r\\n]+|\\s+(?!\\S)|\\s+"},
             "behavior": "Isolated", "invert": false},
            {"type": "ByteLevel", "add_prefix_space": false, "trim_offsets": true, "use_regex": false}
        ]});
        // Merges that would build " ab" from pieces, but only through "Ġ"+"a" then +"b".
        let sp = bl(" ");
        let mut j = byte_level_json(&[(&sp, "a"), (&format!("{sp}a"), "b")], json!({}), pre);
        j["model"]["ignore_merges"] = json!(true);
        let t = tok(&j);
        let ids = t.encode("x ab 123456");
        let toks: Vec<String> = ids
            .iter()
            .map(|&i| t.id_to_token(i).unwrap().to_string())
            .collect();
        assert_eq!(
            toks,
            ["x", &bl(" ab"), &bl(" "), "1", "2", "3", "4", "5", "6"]
        );
        assert_eq!(t.decode(&ids), "x ab 123456");
    }

    #[test]
    fn byte_level_add_prefix_space() {
        let pre = json!({"type": "ByteLevel", "add_prefix_space": true, "use_regex": true});
        let sp = bl(" ");
        let t = tok(&byte_level_json(&[(&sp, "a")], json!({}), pre));
        let ids = t.encode("a");
        assert_eq!(t.id_to_token(ids[0]).unwrap(), format!("{sp}a"));
    }

    /// SentencePiece-style fixture: `<unk>`, `<s>`, `</s>`, 256 byte tokens, then pieces.
    fn sp_json(byte_fallback: bool, flavour_pre: bool) -> Value {
        let mut vocab = serde_json::Map::new();
        vocab.insert("<unk>".into(), json!(0));
        vocab.insert("<s>".into(), json!(1));
        vocab.insert("</s>".into(), json!(2));
        let mut next = 3;
        if byte_fallback {
            for b in 0..256 {
                vocab.insert(format!("<0x{b:02X}>"), json!(next));
                next += 1;
            }
        }
        let pieces = [
            "▁",
            "M",
            "e",
            "r",
            "h",
            "a",
            "b",
            "d",
            "n",
            "y",
            "▁M",
            "▁Me",
            "▁Mer",
            "er",
            "ha",
            "ba",
            "▁Merha",
            "▁Merhaba",
            "▁d",
            "ya",
            "ny",
            "nya",
        ];
        for p in pieces {
            vocab.insert(p.into(), json!(next));
            next += 1;
        }
        let merges = [
            "▁ M",
            "▁M e",
            "▁Me r",
            "h a",
            "b a",
            "▁Mer ha",
            "▁Merha ba",
            "e r",
            "▁ d",
            "n y",
            "y a",
            "ny a",
        ];
        let (normalizer, pre) = if flavour_pre {
            (
                Value::Null,
                json!({"type": "Metaspace", "replacement": "▁", "prepend_scheme": "first", "split": true}),
            )
        } else {
            (
                json!({"type": "Sequence", "normalizers": [
                    {"type": "Prepend", "prepend": "▁"},
                    {"type": "Replace", "pattern": {"String": " "}, "content": "▁"}
                ]}),
                Value::Null,
            )
        };
        json!({
            "added_tokens": [
                {"id": 0, "content": "<unk>", "special": true, "lstrip": false, "rstrip": false, "normalized": false, "single_word": false},
                {"id": 1, "content": "<s>", "special": true, "lstrip": false, "rstrip": false, "normalized": false, "single_word": false},
                {"id": 2, "content": "</s>", "special": true, "lstrip": false, "rstrip": false, "normalized": false, "single_word": false}
            ],
            "normalizer": normalizer,
            "pre_tokenizer": pre,
            "post_processor": {
                "type": "TemplateProcessing",
                "single": [{"SpecialToken": {"id": "<s>", "type_id": 0}}, {"Sequence": {"id": "A", "type_id": 0}}],
                "pair": [],
                "special_tokens": {"<s>": {"id": "<s>", "ids": [1], "tokens": ["<s>"]}}
            },
            "decoder": {"type": "Sequence", "decoders": [
                {"type": "Replace", "pattern": {"String": "▁"}, "content": " "},
                {"type": "ByteFallback"},
                {"type": "Fuse"},
                {"type": "Strip", "content": " ", "start": 1, "stop": 0}
            ]},
            "model": {"type": "BPE", "unk_token": "<unk>", "byte_fallback": byte_fallback,
                      "fuse_unk": true, "vocab": vocab, "merges": merges}
        })
    }

    #[test]
    fn sentencepiece_merges_bos_and_round_trip() {
        for metaspace in [false, true] {
            let t = tok(&sp_json(true, metaspace));
            let ids = t.encode("Merhaba dnya");
            let toks: Vec<&str> = ids.iter().map(|&i| t.id_to_token(i).unwrap()).collect();
            assert_eq!(
                toks,
                ["<s>", "▁Merhaba", "▁d", "nya"],
                "metaspace={metaspace}"
            );
            assert_eq!(t.decode(&ids), "Merhaba dnya");
            assert_eq!(t.decode_with(&ids, false), "<s>Merhaba dnya");
            assert_eq!(
                t.encode_with("Merhaba", false)[0],
                t.token_to_id("▁Merhaba").unwrap()
            );
        }
    }

    #[test]
    fn sentencepiece_byte_fallback_covers_turkish_and_newlines() {
        let t = tok(&sp_json(true, false));
        let ids = t.encode("Merhaba dünya\n");
        let toks: Vec<&str> = ids.iter().map(|&i| t.id_to_token(i).unwrap()).collect();
        // 'ü' is not a piece: its two UTF-8 bytes C3 BC become byte tokens; '\n' is 0x0A.
        assert!(
            toks.contains(&"<0xC3>") && toks.contains(&"<0xBC>"),
            "{toks:?}"
        );
        assert_eq!(*toks.last().unwrap(), "<0x0A>");
        assert!(!ids.contains(&0), "no <unk> when byte fallback applies");
        for text in [
            "Merhaba dünya\n",
            "şğıİ çöü ŞĞ",
            "日本語 😀",
            "a  b",
            " x",
            "",
        ] {
            assert_eq!(t.decode(&t.encode(text)), text, "round trip of {text:?}");
        }
        let t2 = tok(&sp_json(true, true));
        // A leading space is not representable here: Metaspace does not double the prefix, so
        // " x" and "x" encode alike (as in the reference implementation).
        for text in ["Merhaba dünya\n", "şğıİ çöü ŞĞ", "a  b"] {
            assert_eq!(
                t2.decode(&t2.encode(text)),
                text,
                "metaspace round trip of {text:?}"
            );
        }
    }

    #[test]
    fn sentencepiece_without_byte_fallback_uses_fused_unk() {
        let t = tok(&sp_json(false, false));
        let ids = t.encode("Mşş");
        let toks: Vec<&str> = ids.iter().map(|&i| t.id_to_token(i).unwrap()).collect();
        // Two consecutive unknown characters fuse into one <unk>.
        assert_eq!(toks, ["<s>", "▁M", "<unk>"]);
    }

    #[test]
    fn sentencepiece_special_tokens_in_text_and_lstrip() {
        let mut j = sp_json(true, false);
        j["added_tokens"][2]["lstrip"] = json!(true);
        let t = tok(&j);
        let ids = t.encode_with("Merhaba </s>Merhaba", false);
        let m = t.token_to_id("▁Merhaba").unwrap();
        // lstrip eats the space before </s>; legacy Prepend adds ▁ to the second segment.
        assert_eq!(ids, [m, 2, m]);
    }

    #[test]
    fn array_form_merges_are_accepted() {
        let mut j = byte_level_json(&[("a", "b")], json!({}), gpt2_pre());
        j["model"]["merges"] = json!([["a", "b"]]);
        let t = tok(&j);
        assert_eq!(t.encode("ab").len(), 1);
    }

    #[test]
    fn unsupported_and_invalid_tokenizers_are_refused_by_name() {
        let err =
            Tokenizer::from_json_bytes(br#"{"model":{"type":"Unigram","vocab":[["a",0.0]]}}"#)
                .unwrap_err();
        assert!(
            matches!(&err, TokenizerError::Unsupported(m) if m.contains("Unigram")),
            "{err}"
        );

        let mut j = byte_level_json(&[], json!({}), gpt2_pre());
        j["normalizer"] = json!({"type": "Lowercase"});
        let err = Tokenizer::from_json_bytes(j.to_string().as_bytes()).unwrap_err();
        assert!(
            matches!(&err, TokenizerError::Unsupported(m) if m.contains("Lowercase")),
            "{err}"
        );

        let mut j = byte_level_json(&[], json!({}), gpt2_pre());
        j["pre_tokenizer"] = json!({"type": "Digits", "individual_digits": true});
        let err = Tokenizer::from_json_bytes(j.to_string().as_bytes()).unwrap_err();
        assert!(
            matches!(&err, TokenizerError::Unsupported(m) if m.contains("Digits")),
            "{err}"
        );

        let mut j = byte_level_json(&[], json!({}), gpt2_pre());
        j["pre_tokenizer"] = json!({"type": "Split", "pattern": {"Regex": "\\w+"}, "behavior": "Isolated", "invert": false});
        let err = Tokenizer::from_json_bytes(j.to_string().as_bytes()).unwrap_err();
        assert!(
            matches!(&err, TokenizerError::Unsupported(m) if m.contains("Split")),
            "{err}"
        );

        let mut j = byte_level_json(&[], json!({}), gpt2_pre());
        j["model"]["merges"] = json!(["a zz"]);
        let err = Tokenizer::from_json_bytes(j.to_string().as_bytes()).unwrap_err();
        assert!(matches!(err, TokenizerError::Invalid(_)));

        assert!(matches!(
            Tokenizer::from_json_bytes(b"not json"),
            Err(TokenizerError::Invalid(_))
        ));
        assert!(matches!(
            Tokenizer::from_file(Path::new("/nonexistent/tokenizer.json")),
            Err(TokenizerError::Io(_))
        ));
    }

    #[test]
    fn from_file_reads_a_tokenizer_json() {
        let dir = std::env::temp_dir().join(format!("ahsare_tok_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tokenizer.json");
        std::fs::write(
            &path,
            byte_level_json(&[("a", "b")], json!({}), gpt2_pre()).to_string(),
        )
        .unwrap();
        let t = Tokenizer::from_file(&path).unwrap();
        assert_eq!(t.decode(&t.encode("abc")), "abc");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
