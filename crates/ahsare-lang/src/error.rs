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

    /// An error the program raised itself with `raise` / `fırlat`. It prints like a runtime
    /// error; it is kept apart so that its text never decides how it is handled.
    #[error("Runtime error: {0}")]
    Raised(String),
}

/// Message prefixes of the runtime's own errors that `a else b` does not recover from:
/// arithmetic overflow, the execution limits of `limits.rs`, size limits, running out of memory
/// and failed file operations. Every engine produces these messages from fixed templates, so
/// the match is anchored at the start; data a message carries later (a path, a key) cannot
/// change the decision. `aot_runtime.c` holds the same lists (a test compares them).
pub(crate) const UNRECOVERABLE_PREFIXES: &[&str] = &[
    "Integer overflow",
    "Dimension exponent overflow",
    "Maximum call depth",
    "Loop iteration limit",
    "Evaluation nesting too deep",
    "Nesting too deep",
    "Range size exceeds limit",
    "List would exceed",
    "String too long",
    "JSON nesting too deep",
    "tensor_t158_bench output size overflow",
    "out of memory",
    "file_read failed",
    "file_write failed",
    "Tool run stopped",
];

/// Unrecoverable messages that start with a quoted built-in name: ``"`lcm` overflowed Int"``,
/// ``"`repeat` would build 9 elements (limit 8)"``, ``"`join` result too long"``.
pub(crate) const UNRECOVERABLE_AFTER_NAME: &[&str] =
    &[" overflowed Int", " would build", " result too long"];

/// How the message of a broken contract line starts: a `requires` / `gerektirir` line the
/// caller did not meet, an `ensures` / `sağlar` line the function itself broke. Such an error
/// is a fault in the program, so neither `a else b` nor `try` takes it: it always reaches
/// whoever runs the program. An error the program raises itself (`raise`) is a
/// [`LangError::Raised`] and is never one of these, whatever its text says.
pub(crate) const REQUIRES_FAILED: &str = "Requirement not met";
/// See [`REQUIRES_FAILED`].
pub(crate) const ENSURES_FAILED: &str = "Guarantee broken";

/// How the message of a broken loop line starts: an `invariant` / `değişmez` line that does
/// not hold at the head of a pass (or where the loop ends), a `decreases` / `azalır` amount
/// that is negative or did not get smaller. Like a broken contract line, no handler takes it.
pub(crate) const INVARIANT_FAILED: &str = "Invariant broken";
/// See [`INVARIANT_FAILED`].
pub(crate) const DECREASES_FAILED: &str = "Loop does not get closer to its end";

/// How the error starts that stops one call made by `ahsare test` when it has run its step
/// budget. Like a broken contract line, no handler in the program takes it.
pub(crate) const TEST_BUDGET: &str = "Test step budget exceeded";

/// Whether a message produced by the runtime itself reports a broken contract line (or the
/// end of a test call's step budget): an error no `a else b` and no `try` takes.
#[cold]
#[inline(never)]
pub(crate) fn contract_message(msg: &str) -> bool {
    msg.starts_with(REQUIRES_FAILED)
        || msg.starts_with(ENSURES_FAILED)
        || msg.starts_with(INVARIANT_FAILED)
        || msg.starts_with(DECREASES_FAILED)
        || msg.starts_with(TEST_BUDGET)
}

/// Whether a message produced by the runtime itself names an unrecoverable error.
#[cold]
#[inline(never)]
pub(crate) fn unrecoverable_message(msg: &str) -> bool {
    if UNRECOVERABLE_PREFIXES.iter().any(|p| msg.starts_with(p)) || contract_message(msg) {
        return true;
    }
    let Some(rest) = msg.strip_prefix('`') else {
        return false;
    };
    match rest.find('`') {
        Some(end) if !rest[..end].contains(' ') => UNRECOVERABLE_AFTER_NAME
            .iter()
            .any(|s| rest[end + 1..].starts_with(s)),
        _ => false,
    }
}

impl LangError {
    /// Whether `a else b` turns this error into `b`. Errors the program raises are always
    /// recoverable, whatever their text says; the runtime's own errors are recoverable unless
    /// they are overflow, a limit, out of memory or a file error. Errors `try` cannot catch
    /// (secret leaks, capability violations, parse errors, broken contract lines) are never
    /// recoverable.
    pub fn is_recoverable(&self) -> bool {
        match self {
            LangError::Raised(_)
            | LangError::DimensionMismatch { .. }
            | LangError::UnknownSymbol(_) => true,
            LangError::RuntimeError(msg) => !unrecoverable_message(msg),
            LangError::LexError { .. }
            | LangError::ParseError { .. }
            | LangError::SecretLeak(_)
            | LangError::CapabilityViolation { .. } => false,
        }
    }
}

impl LangError {
    /// What went wrong, on one line and without the place or the help.
    pub fn told(&self) -> String {
        let text = self.format_diagnostic("", "");
        let first = text.lines().next().unwrap_or("");
        first.strip_prefix("error: ").unwrap_or(first).to_string()
    }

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
            LangError::UnknownSymbol(sym) if crate::lexer::has_python_rules(source) => {
                format!(
                    "error: unknown symbol `{sym}`\n  --> {filename}\n   = help: {}",
                    crate::hints::PYTHON_NAME
                )
            }
            LangError::UnknownSymbol(sym) => match crate::hints::hint(self) {
                Some(help) => format!(
                    "error: unknown symbol `{sym}`\n  --> {filename}\n   = help: {help}"
                ),
                None => match set_in_inner_block(source, sym) {
                    Some(line) => format!(
                        "error: unknown symbol `{sym}`\n  --> {filename}\n   = help: `{sym}` gets its value inside an indented block (line {line}) and a name set there ends with that block; give `{sym}` a first value before the block"
                    ),
                    None => format!(
                        "error: unknown symbol `{sym}`\n  --> {filename}\n   = note: ensure the identifier is declared before use"
                    ),
                },
            },
            LangError::RuntimeError(msg) | LangError::Raised(msg) => {
                match crate::hints::hint(self) {
                    Some(help) => format!("error: {msg}\n  --> {filename}\n   = help: {help}"),
                    None => format!("error: {msg}\n  --> {filename}"),
                }
            }
        }
    }
}

/// First line that assigns `name` inside an indented block, for the hint of an unknown name:
/// the usual cause is a value set in an `if` or loop body and read after it.
fn set_in_inner_block(source: &str, name: &str) -> Option<usize> {
    source.lines().enumerate().find_map(|(at, text)| {
        let rest = text.trim_start().strip_prefix(name)?;
        let indented = text.starts_with([' ', '\t']);
        let rest = rest.trim_start();
        let assigns = rest.starts_with('=') && !rest.starts_with("==");
        (indented && assigns).then_some(at + 1)
    })
}

thread_local! {
    /// Source line of the statement that raised the error now travelling up the interpreter
    /// (0: none). The innermost statement sets it and a handler that catches the error clears
    /// it, so after a failed run it names the line the uncaught error came from.
    static FAULT_LINE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Line of the `requires` line that just failed (0: none). The statements on that line are
    /// the check itself, inside the called function; the fault is the caller's, so the first
    /// statement on another line (the call) becomes the origin.
    static CALLER_FAULT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Records `line` as the origin of the error being raised, unless one is recorded already.
/// `false`: the line is that of a `requires` check, which is not where the fault lies.
#[cold]
#[inline(never)]
pub(crate) fn note_fault(line: usize) -> bool {
    if CALLER_FAULT.with(std::cell::Cell::get) == line {
        return false;
    }
    FAULT_LINE.with(|l| {
        if l.get() == 0 {
            l.set(line);
        }
    });
    true
}

/// A `requires` line on `line` failed: the origin of the error is the statement that made
/// the call, not the line of the requirement.
#[cold]
#[inline(never)]
pub(crate) fn blame_caller(line: usize) {
    crate::fault::clear();
    FAULT_LINE.with(|l| l.set(0));
    CALLER_FAULT.with(|l| l.set(line));
}

/// Forgets the recorded origin: the error was handled, or a new run starts.
#[cold]
#[inline(never)]
pub(crate) fn clear_fault() {
    crate::fault::clear();
    FAULT_LINE.with(|l| l.set(0));
    CALLER_FAULT.with(|l| l.set(0));
}

/// The recorded origin of the last uncaught error on this thread, if any. A requirement that
/// failed in a function the host called itself has no calling statement: its own line stands.
pub(crate) fn fault_line() -> Option<usize> {
    Some(FAULT_LINE.with(std::cell::Cell::get))
        .filter(|l| *l > 0)
        .or_else(|| Some(CALLER_FAULT.with(std::cell::Cell::get)).filter(|l| *l > 0))
}

/// The source excerpt lines of a diagnostic: the `-->` location and the marked line.
pub(crate) fn format_location(filename: &str, line: usize, source: &str) -> String {
    let full = format_line_diagnostic("", filename, line, source);
    full.split_once('\n')
        .map_or(String::new(), |(_, rest)| rest.to_string())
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
