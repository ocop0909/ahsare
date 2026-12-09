//! Error types for the Ahsare language frontend, checker, and interpreter.

use ahsare_ast::DimVec;
use thiserror::Error;

/// Errors produced during lexing, parsing, static checking, or execution of Ahsare code.
#[derive(Clone, PartialEq, Eq, Debug, Error)]
pub enum LangError {
    /// Lexical analysis error at a specific 1-based source line.
    #[error("Lex error at line {line}: {msg}")]
    LexError {
        /// 1-based line number where the error occurred.
        line: usize,
        /// Human-readable diagnostic message.
        msg: String,
    },

    /// Syntax / parsing error at a specific 1-based source line.
    #[error("Parse error at line {line}: {msg}")]
    ParseError {
        /// 1-based line number where the error occurred.
        line: usize,
        /// Human-readable diagnostic message.
        msg: String,
    },

    /// Dimensional mismatch between physical/currency quantities.
    #[error("Dimension mismatch for `{op}`: left={left:?}, right={right:?}")]
    DimensionMismatch {
        /// Dimensional vector of the left-hand operand.
        left: DimVec,
        /// Dimensional vector of the right-hand operand.
        right: DimVec,
        /// Operator symbol that caused the mismatch.
        op: String,
    },

    /// Attempted leakage of a `secret` / `gizli` value through an observable sink.
    #[error("Secret leak detected: {0}")]
    SecretLeak(String),

    /// Function invoked an operation or callee requiring undeclared capabilities.
    #[error("Capability violation in `{fn_name}`: missing {missing}")]
    CapabilityViolation {
        /// Name of the caller function lacking the required capability.
        fn_name: String,
        /// Missing capability name(s).
        missing: String,
    },

    /// Reference to an undeclared variable, function, or route.
    #[error("Unknown symbol: {0}")]
    UnknownSymbol(String),

    /// Dynamic runtime execution failure.
    #[error("Runtime error: {0}")]
    RuntimeError(String),
}
