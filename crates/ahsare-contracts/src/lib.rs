//! Formal contract verification, worst-case execution time (WCET) analysis,
//! and exact complex-amplitude quantum state simulation for Ahsare.

mod quantum;
mod verifier;
mod wcet;

pub use quantum::QuantumSimulator;
pub use verifier::{ContractSpec, ContractVerifier, VerificationOutcome};
pub use wcet::{RealtimeProfile, TargetCpu, WcetAnalyzer, WcetError, WcetReport};

#[cfg(test)]
mod tests;
