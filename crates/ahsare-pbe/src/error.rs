//! Error types for Ahsare Programming-by-Example synthesis.

use thiserror::Error;

/// Errors returned by [`crate::PbeSynthesizer::infer_rule`].
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum PbeError {
    /// No input/output examples were provided.
    #[error("cannot infer rule from empty examples")]
    EmptyExamples,

    /// No rule in the synthesizer's hypothesis space matched all examples consistently.
    #[error("no consistent rule found: {0}")]
    NoConsistentRule(String),
}
