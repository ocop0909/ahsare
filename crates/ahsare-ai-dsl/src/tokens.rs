use crate::ir::{IrOp, TensorIr};
use crate::parser::Activation;

/// Concise high-level PyTorch FFN reference (without Triton tiling or 2-bit packing).
pub const PYTORCH_HIGHLEVEL_FFN_REF: &str = "\
def ffn(x, w1, w2):
    x = x * torch.rsqrt(x.square().mean(-1, keepdim=True) + 1e-5)
    return torch.nn.functional.silu(x @ w1) @ w2";

/// How every token number in this module is obtained. It is a rule-based estimate, not the
/// count of a real tokenizer, and reports must say so next to the number.
pub const TOKEN_METHOD: &str = "heuristic estimate (count_llm_tokens), not a tokenizer measurement";

/// The computation both PyTorch references implement: RMS norm, the first projection, SiLU,
/// the second projection. A savings figure is only meaningful for a kernel that does the same.
pub const FFN_REFERENCE_ID: &str = "pytorch-ffn-rmsnorm-w1-silu-w2";

/// Comparison of LLM token footprint between reference PyTorch code and Ahsare AI-DSL that
/// computes the same thing. Differences are signed: when the Ahsare source is longer the
/// difference and the percentage are negative, never clipped to zero.
#[derive(Debug, Clone, PartialEq)]
pub struct TokenSavingsReport {
    /// Estimated tokens of the reference PyTorch/Triton implementation.
    pub pytorch_tokens: usize,
    /// Estimated tokens of the concise high-level PyTorch reference.
    pub pytorch_highlevel_tokens: usize,
    /// Estimated tokens of the Ahsare AI-DSL kernel.
    pub ahsare_tokens: usize,
    /// `pytorch_tokens - ahsare_tokens`; negative when the Ahsare source is longer.
    pub difference_tokens: i64,
    /// Signed reduction relative to the PyTorch/Triton reference; negative is an overhead.
    pub savings_percent: f64,
    /// Signed reduction relative to the concise high-level PyTorch; negative is an overhead.
    pub savings_vs_highlevel_percent: f64,
}

/// Token estimate for a verified kernel. `reference` is present only when the kernel computes
/// exactly what the PyTorch references compute; otherwise there is no fair baseline and no
/// percentage is reported.
#[derive(Debug, Clone, PartialEq)]
pub struct KernelTokenEstimate {
    /// Always [`TOKEN_METHOD`].
    pub method: &'static str,
    /// Estimated tokens of the kernel source.
    pub ahsare_tokens: usize,
    /// The comparison against [`FFN_REFERENCE_ID`], when the kernel is equivalent to it.
    pub reference: Option<TokenSavingsReport>,
}

impl KernelTokenEstimate {
    /// One line for reports: the estimate, and the signed comparison only when it is fair.
    pub fn describe(&self) -> String {
        match &self.reference {
            None => format!(
                "Token estimate ({}): ahsare={} tokens; no savings figure: this kernel does not compute the reference FFN (rms -> w1 -> silu -> w2), so there is no equivalent baseline",
                self.method, self.ahsare_tokens
            ),
            Some(r) => format!(
                "Token estimate ({}): ahsare={} tokens; vs PyTorch/Triton packing reference {} tokens: {}; vs high-level PyTorch {} tokens: {}",
                self.method,
                self.ahsare_tokens,
                r.pytorch_tokens,
                signed_change(r.pytorch_tokens, r.ahsare_tokens, r.savings_percent),
                r.pytorch_highlevel_tokens,
                signed_change(r.pytorch_highlevel_tokens, r.ahsare_tokens, r.savings_vs_highlevel_percent),
            ),
        }
    }
}

/// `"12 fewer (30.00% saved)"` or `"20 more (20.00% overhead)"`.
fn signed_change(reference: usize, ahsare: usize, percent: f64) -> String {
    if ahsare <= reference {
        format!("{} fewer ({:.2}% saved)", reference - ahsare, percent)
    } else {
        format!("{} more ({:.2}% overhead)", ahsare - reference, -percent)
    }
}

/// Signed percentage change from `reference` to `ahsare` (0 for an empty reference).
fn signed_percent(reference: usize, ahsare: usize) -> f64 {
    if reference == 0 {
        0.0
    } else {
        (reference as f64 - ahsare as f64) / reference as f64 * 100.0
    }
}

/// Whether `ir` computes what the PyTorch FFN references compute.
pub fn matches_ffn_reference(ir: &TensorIr) -> bool {
    matches!(
        ir.ops.as_slice(),
        [
            IrOp::RmsNorm { .. },
            IrOp::MatMul {
                weight_index: 0,
                ..
            },
            IrOp::Activate(Activation::Silu),
            IrOp::MatMul {
                weight_index: 1,
                ..
            },
        ]
    )
}

/// Estimates the tokens of a verified kernel and compares them with the PyTorch FFN
/// references only when the kernel is equivalent to them.
pub fn estimate_kernel_tokens(ir: &TensorIr, source: &str) -> KernelTokenEstimate {
    KernelTokenEstimate {
        method: TOKEN_METHOD,
        ahsare_tokens: count_llm_tokens(source),
        reference: matches_ffn_reference(ir)
            .then(|| compare_tokens(crate::PYTORCH_FFN_REF, source)),
    }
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

/// Compares the estimated tokens of a PyTorch/Triton source, the concise high-level PyTorch
/// reference and an Ahsare AI-DSL source. Use it only for sources that compute the same thing
/// (see [`estimate_kernel_tokens`]); every difference is signed.
pub fn compare_tokens(pytorch_src: &str, ahsare_src: &str) -> TokenSavingsReport {
    let pytorch_tokens = count_llm_tokens(pytorch_src);
    let pytorch_highlevel_tokens = count_llm_tokens(PYTORCH_HIGHLEVEL_FFN_REF);
    let ahsare_tokens = count_llm_tokens(ahsare_src);
    TokenSavingsReport {
        pytorch_tokens,
        pytorch_highlevel_tokens,
        ahsare_tokens,
        difference_tokens: pytorch_tokens as i64 - ahsare_tokens as i64,
        savings_percent: signed_percent(pytorch_tokens, ahsare_tokens),
        savings_vs_highlevel_percent: signed_percent(pytorch_highlevel_tokens, ahsare_tokens),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{lower_to_ir, parse_ai_kernel, AHSARE_FFN_V2};

    fn ir(source: &str) -> TensorIr {
        lower_to_ir(&parse_ai_kernel(source).unwrap()).unwrap()
    }

    #[test]
    fn a_longer_ahsare_source_is_an_overhead_not_zero() {
        let long = format!("{} {}", PYTORCH_HIGHLEVEL_FFN_REF, "x ".repeat(40));
        let r = compare_tokens(PYTORCH_HIGHLEVEL_FFN_REF, &long);
        assert!(r.ahsare_tokens > r.pytorch_tokens);
        assert_eq!(
            r.difference_tokens,
            r.pytorch_tokens as i64 - r.ahsare_tokens as i64
        );
        assert!(r.difference_tokens < 0);
        assert!(r.savings_percent < 0.0);
        assert_eq!(signed_change(100, 120, -20.0), "20 more (20.00% overhead)");
        assert_eq!(signed_change(100, 70, 30.0), "30 fewer (30.00% saved)");
    }

    #[test]
    fn only_the_reference_computation_gets_a_savings_figure() {
        let ffn = estimate_kernel_tokens(&ir(AHSARE_FFN_V2), AHSARE_FFN_V2);
        let r = ffn
            .reference
            .as_ref()
            .expect("the FFN kernel matches the reference");
        assert_eq!(r.ahsare_tokens, ffn.ahsare_tokens);
        assert!(ffn.describe().contains("% saved"));

        let relu = AHSARE_FFN_V2.replace("silu", "relu");
        let other = estimate_kernel_tokens(&ir(&relu), &relu);
        assert!(other.reference.is_none());
        assert!(other.describe().contains("no savings figure"));
        assert!(!other.describe().contains('%'));

        let one = "@bare @noalloc @tile(64)\nfn proj[B,D,H](x:f16[B,D], w1:t158[D,H]) -> f16[B,H]:\n    rms(x) |> (w1 ⊕ silu)";
        assert!(estimate_kernel_tokens(&ir(one), one).reference.is_none());
    }
}
