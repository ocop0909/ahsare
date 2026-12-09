//! Polyglot capability sandbox and ABI bridge generator for Ahsare.

mod error;
mod sandbox;

pub use error::PolyglotError;
pub use sandbox::{ForeignEcosystem, ForeignImport, PolyglotSandbox};

#[cfg(test)]
mod tests;
