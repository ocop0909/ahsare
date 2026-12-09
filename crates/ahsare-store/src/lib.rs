//! Content-addressed AST vault, bilingual symbol name index, conflict-free CRDT
//! replication log, and cryptographic revocation ledger for the Ahsare language.

mod crdt;
mod error;
mod name_index;
mod revocation;
mod vault;

pub use crdt::{AstCrdtLog, AstOp, CrdtEntry};
pub use error::StoreError;
pub use name_index::{Lang, NameIndex};
pub use revocation::{RevocationLedger, RevocationRecord, Severity};
pub use vault::AhsareVault;

#[cfg(test)]
mod tests;
