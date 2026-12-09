//! Cranelift-based JIT compiler and lock-free hot-patching dispatch table for Ahsare.

mod compiler;
mod dispatch;
mod error;

pub use compiler::AhsareJit;
pub use dispatch::AtomicDispatchTable;
pub use error::JitError;

#[cfg(test)]
mod tests;
