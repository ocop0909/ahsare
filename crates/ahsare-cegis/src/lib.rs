//! Counterexample-guided inductive synthesis (CEGIS) for Ahsare.

mod error;
mod synthesizer;

pub use error::CegisError;
pub use synthesizer::{CegisSynthesizer, IntentSpec, SynthesizedResult};

#[cfg(test)]
mod tests;
