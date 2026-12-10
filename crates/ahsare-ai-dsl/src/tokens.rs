/// Concise high-level PyTorch FFN reference (without Triton tiling or 2-bit packing).
pub const PYTORCH_HIGHLEVEL_FFN_REF: &str = "\
def ffn(x, w1, w2):
    x = x * torch.rsqrt(x.square().mean(-1, keepdim=True) + 1e-5)
    return torch.nn.functional.silu(x @ w1) @ w2";

/// Comparison of LLM token footprint between reference PyTorch code and Ahsare AI-DSL.
#[derive(Debug, Clone, PartialEq)]
pub struct TokenSavingsReport {
    /// Subword token count of the reference PyTorch/Triton implementation.
    pub pytorch_tokens: usize,
    /// Subword token count of the concise high-level PyTorch reference.
    pub pytorch_highlevel_tokens: usize,
    /// Subword token count of the Ahsare AI-DSL kernel.
    pub ahsare_tokens: usize,
    /// Absolute number of tokens saved (`pytorch_tokens - ahsare_tokens`).
    pub saved_tokens: usize,
    /// Percentage reduction in token count relative to the full PyTorch/Triton reference.
    pub savings_percent: f64,
    /// Percentage reduction (or overhead if negative/zero) relative to concise high-level PyTorch.
    pub savings_vs_highlevel_percent: f64,
}

/// Estimates BPE-like LLM subword token count for source code.
///
/// Splits identifiers along underscore/CamelCase boundaries (chunking stems longer
/// than 6 chars into 5-char subwords), chunks numeric literals into 3-digit groups,
/// and treats multi-character operators (`|>`, `->`, `+^`, `==`, etc.) and single
/// punctuation symbols as individual tokens.
pub fn count_llm_tokens(src: &str) -> usize {
    const MULTI_OPS: [&str; 16] = [
        "|>", "->", "+^", "==", "!=", "<=", ">=", "**", "//", "<<", ">>", "+=", "-=", "*=", "/=",
        "::",
    ];

    let mut total = 0usize;
    let chars: Vec<char> = src.chars().collect();
    let mut i = 0usize;

    while i < chars.len() {
        let ch = chars[i];
        if ch.is_whitespace() {
            i += 1;
            continue;
        }

        // Identifier / word token
        if ch.is_ascii_alphabetic() || ch == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let ident: String = chars[start..i].iter().collect();
            total += count_ident_subwords(&ident);
            continue;
        }

        // Numeric literal
        if ch.is_ascii_digit() {
            let start = i;
            while i < chars.len()
                && (chars[i].is_ascii_alphanumeric() || chars[i] == '.' || chars[i] == '_')
            {
                i += 1;
            }
            let len = i - start;
            total += len.div_ceil(3).max(1);
            continue;
        }

        // Multi-character operators
        if i + 1 < chars.len() {
            let pair = [chars[i], chars[i + 1]];
            let pair_str: String = pair.iter().collect();
            if MULTI_OPS.contains(&pair_str.as_str()) {
                total += 1;
                i += 2;
                continue;
            }
        }

        // Single punctuation / Unicode operator (e.g. `⊕`)
        total += 1;
        i += 1;
    }

    total
}

fn count_ident_subwords(ident: &str) -> usize {
    let mut count = 0usize;
    for part in ident.split('_') {
        if part.is_empty() {
            count += 1;
            continue;
        }
        // Split CamelCase segments
        let mut seg_len = 0usize;
        let mut prev_lower = false;
        for c in part.chars() {
            if c.is_ascii_uppercase() && prev_lower && seg_len > 0 {
                count += seg_len.div_ceil(6);
                seg_len = 1;
            } else {
                seg_len += 1;
            }
            prev_lower = c.is_ascii_lowercase();
        }
        if seg_len > 0 {
            count += seg_len.div_ceil(6);
        }
    }
    count.max(1)
}

/// Compares the subword token counts of PyTorch/Triton and high-level PyTorch vs. Ahsare AI-DSL.
pub fn compare_tokens(pytorch_src: &str, ahsare_src: &str) -> TokenSavingsReport {
    let pytorch_tokens = count_llm_tokens(pytorch_src);
    let pytorch_highlevel_tokens = count_llm_tokens(PYTORCH_HIGHLEVEL_FFN_REF);
    let ahsare_tokens = count_llm_tokens(ahsare_src);
    let saved_tokens = pytorch_tokens.saturating_sub(ahsare_tokens);
    let savings_percent = if pytorch_tokens == 0 {
        0.0
    } else {
        (saved_tokens as f64 / pytorch_tokens as f64) * 100.0
    };
    let savings_vs_highlevel_percent = if pytorch_highlevel_tokens == 0 {
        0.0
    } else {
        ((pytorch_highlevel_tokens as f64 - ahsare_tokens as f64)
            / pytorch_highlevel_tokens as f64)
            * 100.0
    };

    TokenSavingsReport {
        pytorch_tokens,
        pytorch_highlevel_tokens,
        ahsare_tokens,
        saved_tokens,
        savings_percent,
        savings_vs_highlevel_percent,
    }
}
