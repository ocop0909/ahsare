//! Bidirectional static type checker for the Ahsare programming language.
//!
//! Enforces four compile-time safety guarantees over [`ahsare_ast`] modules:
//! 1. **Zero-cost dimensional analysis** via [`ahsare_ast::DimVec`] exponent algebra.
//! 2. **Transitive capability security** (`uses`) across function calls and effectful ops.
//! 3. **`secret<T>` information-flow control (IFC)** preventing secret-dependent branches and leaks.
//! 4. **Linear `qubit` no-cloning enforcement** disallowing `Shared` ownership and use-after-move.
//! 5. **Hybrid borrow checking** preventing escaping lexical borrows and shared reference cycles.
//! 6. **Zero-knowledge R1CS witness proving & verification** via BLAKE3 Fiat-Shamir commitments.

mod borrowck;
mod checker;
mod error;
mod zk;

pub use borrowck::{BorrowChecker, BorrowError, FieldRefKind, StructGraphNode};
pub use checker::TypeChecker;
pub use error::TypeError;
pub use zk::{prove_r1cs, verify_r1cs, R1csConstraint, ZkError, ZkProof, ZkRoundProof, ZkWitness};

#[cfg(test)]
mod tests;
