//! Bidirectional static type checker for the Ahsare programming language.
//!
//! Enforces four compile-time safety guarantees over [`ahsare_ast`] modules:
//! 1. **Zero-cost dimensional analysis** via [`ahsare_ast::DimVec`] exponent algebra.
//! 2. **Transitive capability security** (`uses`) across function calls and effectful ops.
//! 3. **`secret<T>` information-flow control (IFC)** preventing secret-dependent branches and leaks.
//! 4. **Linear `qubit` no-cloning enforcement** disallowing `Shared` ownership and use-after-move.

mod checker;
mod error;

pub use checker::TypeChecker;
pub use error::TypeError;

#[cfg(test)]
mod tests;
