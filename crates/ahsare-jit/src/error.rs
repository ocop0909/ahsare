//! Error types produced during Cranelift JIT compilation and dispatch.

use thiserror::Error;

/// Errors that can occur when compiling an Ahsare [`FnDef`](ahsare_ast::FnDef) with Cranelift.
#[derive(Debug, Error)]
pub enum JitError {
    /// Cranelift module initialization, declaration, or finalization error.
    #[error("JIT module error: {0}")]
    Module(#[from] Box<cranelift_module::ModuleError>),

    /// Cranelift codegen error.
    #[error("JIT codegen error: {0}")]
    Codegen(#[from] Box<cranelift_codegen::CodegenError>),

    /// JIT backend / target ISA initialization error.
    #[error("JIT initialization error: {0}")]
    Init(String),

    /// Function parameter count did not match the requested native signature.
    #[error("invalid function arity: expected {expected} parameters, found {actual}")]
    InvalidArity {
        /// Expected parameter count.
        expected: usize,
        /// Actual parameter count in the AST function.
        actual: usize,
    },

    /// A parameter or return type cannot be lowered to a 64-bit integer ABI slot.
    #[error("unsupported type for i64 JIT compilation: {0}")]
    UnsupportedType(String),

    /// An AST expression variant is not yet supported by the baseline JIT backend.
    #[error("unsupported expression in JIT backend: {0}")]
    UnsupportedExpr(&'static str),

    /// A [`LocalVar`](ahsare_ast::Expr::LocalVar) De Bruijn index could not be resolved in scope.
    #[error("unbound local variable `{name}` at De Bruijn index {debruijn_idx}")]
    UnboundVariable {
        /// Human-readable variable name from the AST node.
        name: String,
        /// Out-of-range De Bruijn index.
        debruijn_idx: u32,
    },
}

impl From<cranelift_module::ModuleError> for JitError {
    fn from(err: cranelift_module::ModuleError) -> Self {
        Self::Module(Box::new(err))
    }
}

impl From<cranelift_codegen::CodegenError> for JitError {
    fn from(err: cranelift_codegen::CodegenError) -> Self {
        Self::Codegen(Box::new(err))
    }
}
