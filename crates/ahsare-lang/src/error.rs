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

impl LangError {
    /// Formats this error as a rustc/Gleam-style source-mapped diagnostic.
    pub fn format_diagnostic(&self, filename: &str, source: &str) -> String {
        match self {
            LangError::LexError { line, msg } | LangError::ParseError { line, msg } => {
                format_line_diagnostic(msg, filename, *line, source)
            }
            LangError::DimensionMismatch { left, right, op } => {
                let left_dim = crate::value::format_dim(*left);
                let right_dim = crate::value::format_dim(*right);
                format!(
                    "error: dimension mismatch for `{op}`\n  --> {filename}\n   = note: left operand has unit `{left_dim}`, right operand has unit `{right_dim}`"
                )
            }
            LangError::SecretLeak(msg) => {
                format!(
                    "error: secret leak detected: {msg}\n  --> {filename}\n   = note: values marked `secret` / `gizli` cannot flow to observable sinks or non-constant-time branches"
                )
            }
            LangError::CapabilityViolation { fn_name, missing } => {
                format!(
                    "error: capability violation in `{fn_name}`: missing {missing}\n  --> {filename}\n   = note: declare required permissions with `uses {missing}` / `yetki {missing}`"
                )
            }
            LangError::UnknownSymbol(sym) => {
                format!(
                    "error: unknown symbol `{sym}`\n  --> {filename}\n   = note: ensure the identifier is declared before use"
                )
            }
            LangError::RuntimeError(msg) => {
                format!("error: {msg}\n  --> {filename}")
            }
        }
    }
}

fn format_line_diagnostic(msg: &str, filename: &str, line: usize, source: &str) -> String {
    let display_line = line.max(1);
    let line_str = display_line.to_string();
    let pad = " ".repeat(line_str.len());
    let src_line = source
        .split('\n')
        .nth(display_line - 1)
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .unwrap_or("");

    if src_line.is_empty() {
        format!(
            "error: {msg}\n  --> {filename}:{display_line}\n  {pad}|\n {line_str} |\n  {pad}| ^^^"
        )
    } else {
        format!(
            "error: {msg}\n  --> {filename}:{display_line}\n  {pad}|\n {line_str} | {src_line}\n  {pad}| ^^^"
        )
    }
}
