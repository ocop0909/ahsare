//! Error types for the Ahsare polyglot FFI sandbox.

use ahsare_ast::CapabilityMask;

/// Errors raised when resolving or invoking foreign imports inside [`crate::PolyglotSandbox`].
#[derive(Clone, Eq, PartialEq, Debug, thiserror::Error)]
pub enum PolyglotError {
    /// Requested import alias has not been registered in the sandbox.
    #[error("unknown foreign import alias `{0}`")]
    UnknownImport(String),
    /// Foreign symbol invocation attempted capabilities exceeding the import's sandbox allowlist.
    #[error(
        "sandbox violation on `{alias}`: attempted capabilities `{attempted}` exceed allowed `{allowed}`"
    )]
    SandboxViolation {
        /// Alias of the foreign import that triggered the violation.
        alias: String,
        /// Capabilities requested by the invocation.
        attempted: CapabilityMask,
        /// Capabilities permitted by the import's sandbox policy.
        allowed: CapabilityMask,
    },
}
