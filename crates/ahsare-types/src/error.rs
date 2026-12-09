//! Error diagnostics produced by the Ahsare bidirectional type checker.

use ahsare_ast::{BinOp, CapabilityMask, DimVec, NodeHash, TypeExpr};
use thiserror::Error;

/// Static type, dimensional, capability, IFC, and linear ownership errors.
#[derive(Debug, Clone, Eq, PartialEq, Error)]
pub enum TypeError {
    /// Physical or financial unit dimensions do not match for an operation.
    #[error("dimension mismatch for {op:?}: left {:?}, right {:?}", left.0, right.0)]
    DimensionMismatch {
        /// Binary operator whose operands had incompatible dimensions.
        op: BinOp,
        /// Left operand's seven-element dimension vector.
        left: DimVec,
        /// Right operand's seven-element dimension vector.
        right: DimVec,
    },

    /// A function attempted an operation or call requiring capabilities it does not possess.
    #[error("capability violation in `{caller}` calling `{callee_hash}`: missing {missing}")]
    CapabilityViolation {
        /// Name of the caller function violating capability bounds.
        caller: String,
        /// Semantic hash of the callee, or [`NodeHash::ZERO`] for built-in effectful operations.
        callee_hash: NodeHash,
        /// Capabilities required but absent from the caller's capability mask.
        missing: CapabilityMask,
    },

    /// Attempted to branch on a `Secret<Bool>` condition.
    #[error("branching on a secret value is forbidden (constant-time violation)")]
    SecretBranchForbidden,

    /// Attempted to emit a `Secret<T>` value to an observable sink such as `Log`.
    #[error("logging or leaking a secret value is forbidden (IFC violation)")]
    SecretLeakForbidden,

    /// A linear `Qubit` binding was referenced or moved after already being consumed.
    #[error("linear qubit `{var_name}` (debruijn {debruijn_idx}) used after move")]
    LinearUseAfterMove {
        /// Human-readable variable name at the use site.
        var_name: String,
        /// De Bruijn lexical index of the moved variable.
        debruijn_idx: u32,
    },

    /// Expected a different static type than the one inferred or provided.
    #[error("type mismatch: expected {expected:?}, found {found:?}")]
    TypeMismatch {
        /// Expected static type.
        expected: TypeExpr,
        /// Actual inferred or annotated static type.
        found: TypeExpr,
    },

    /// A `LocalVar` De Bruijn index exceeded the current lexical scope depth.
    #[error("unknown variable `{name}` at debruijn index {debruijn_idx}")]
    UnknownVariable {
        /// Human-readable variable name metadata.
        name: String,
        /// Out-of-bounds De Bruijn index.
        debruijn_idx: u32,
    },

    /// A `Call` targeted a function hash not registered in the type checker.
    #[error("unknown callee function `{0}`")]
    UnknownCallee(NodeHash),

    /// A `Call` passed the wrong number of arguments for the target function.
    #[error("argument arity mismatch: expected {expected}, found {found}")]
    ArityMismatch {
        /// Number of parameters declared by the callee.
        expected: usize,
        /// Number of arguments supplied at the call site.
        found: usize,
    },

    /// A parameter declared `Ownership::Shared` on a linear `Qubit` type.
    #[error("shared ownership is forbidden on linear qubit parameter `{param_name}`")]
    SharedQubitForbidden {
        /// Name of the offending parameter.
        param_name: String,
    },
}
