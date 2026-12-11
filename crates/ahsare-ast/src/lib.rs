//! Core AST definitions, capability masks, physical dimension vectors,
//! alpha-equivalent De Bruijn semantic hashing, and `.ahsr` binary serialization
//! for the Ahsare programming language.

mod ast;
mod capability;
mod codec;
mod dim;
mod error;
mod limits;
mod node_hash;

pub use ast::{AstModule, BinOp, Expr, FnDef, Ownership, Param, TypeExpr};
pub use capability::CapabilityMask;
pub use codec::AHSR_MAGIC;
pub use dim::DimVec;
pub use error::AstError;
pub use limits::DecodeLimits;
pub use node_hash::NodeHash;

#[cfg(test)]
mod tests;
