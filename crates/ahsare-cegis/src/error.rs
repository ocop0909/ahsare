//! Error types for counterexample-guided inductive synthesis (CEGIS).

/// Errors returned by [`crate::CegisSynthesizer::synthesize`].
#[derive(Clone, Eq, PartialEq, Debug, thiserror::Error)]
pub enum CegisError {
    /// None of the generated AST candidates satisfied the formal contract.
    #[error(
        "no candidate satisfied contract for intent `{prompt}` after pruning {pruned} counterexample(s)"
    )]
    NoSatisfyingCandidate {
        /// Original natural-language intent prompt.
        prompt: String,
        /// Number of candidate ASTs pruned due to counterexamples.
        pruned: usize,
    },
    /// A candidate passed contract verification but failed static type checking.
    #[error("type checking failed for synthesized candidate: {0}")]
    TypeCheckFailed(String),
}
