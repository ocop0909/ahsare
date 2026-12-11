//! Core Ahsare AST types and alpha-equivalent De Bruijn semantic hashing.

use crate::limits::{check_string, count_nodes};
use crate::{CapabilityMask, DimVec, NodeHash};
use serde::de::{self, Deserializer, SeqAccess, Visitor};
use serde::{Deserialize, Serialize};
use std::cell::Cell;

/// Maximum nesting depth of [`Expr`] and [`TypeExpr`] trees accepted when deserializing.
///
/// Decoding is recursive, so an unauthenticated (merely re-checksummed) `.ahsr` payload with
/// millions of nested nodes would otherwise overflow the stack and abort the process.
pub(crate) const MAX_DECODE_DEPTH: usize = 512;

thread_local! {
    static DECODE_DEPTH: Cell<usize> = const { Cell::new(0) };
}

/// RAII guard accounting for one level of recursive deserialization.
struct DepthGuard;

impl DepthGuard {
    fn enter<E: de::Error>() -> Result<Self, E> {
        DECODE_DEPTH.with(|depth| {
            if depth.get() >= MAX_DECODE_DEPTH {
                return Err(E::custom(format!(
                    "AST nesting exceeds the maximum depth of {MAX_DECODE_DEPTH}"
                )));
            }
            depth.set(depth.get() + 1);
            Ok(DepthGuard)
        })
    }
}

impl Drop for DepthGuard {
    fn drop(&mut self) {
        DECODE_DEPTH.with(|depth| depth.set(depth.get().saturating_sub(1)));
    }
}

fn de_boxed<'de, D, T>(deserializer: D) -> Result<Box<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    let _guard = DepthGuard::enter()?;
    count_nodes(1)?;
    Box::<T>::deserialize(deserializer)
}

fn de_exprs<'de, D>(deserializer: D) -> Result<Vec<Expr>, D::Error>
where
    D: Deserializer<'de>,
{
    let _guard = DepthGuard::enter()?;
    de_counted_vec(deserializer)
}

/// Deserializes a sequence while charging every element against the node budget.
///
/// The declared length is charged before any element is decoded, so a payload that claims
/// millions of siblings is rejected without allocating them.
fn de_counted_vec<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct CountedVec<T>(std::marker::PhantomData<T>);

    impl<'de, T: Deserialize<'de>> Visitor<'de> for CountedVec<T> {
        type Value = Vec<T>;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a sequence")
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Vec<T>, A::Error> {
            let hint = seq.size_hint();
            if let Some(n) = hint {
                count_nodes(n)?;
            }
            let mut out = Vec::with_capacity(hint.unwrap_or(0).min(1024));
            while let Some(item) = seq.next_element::<T>()? {
                if hint.is_none() {
                    count_nodes(1)?;
                }
                out.push(item);
            }
            Ok(out)
        }
    }

    deserializer.deserialize_seq(CountedVec(std::marker::PhantomData))
}

fn de_string<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    let value = String::deserialize(deserializer)?;
    check_string(value.len())?;
    Ok(value)
}

/// Ownership discipline for a function parameter.
#[derive(Copy, Clone, Eq, PartialEq, Ord, PartialOrd, Hash, Debug, Serialize, Deserialize)]
pub enum Ownership {
    /// Exclusive owned value moved into the callee.
    Own,
    /// Shared immutable borrow.
    Ref,
    /// Exclusive mutable borrow.
    RefMut,
    /// Reference-counted / shared ownership.
    Shared,
}

/// Static type expressions in Ahsare.
#[derive(Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum TypeExpr {
    /// Signed 64-bit integer.
    Int64,
    /// IEEE-754 64-bit floating-point number.
    Float64,
    /// Boolean value.
    Bool,
    /// Unit type `()`.
    Unit,
    /// Linear quantum bit handle.
    Qubit,
    /// Numeric value tagged with a seven-element [`DimVec`].
    Qty(
        #[serde(deserialize_with = "de_boxed")] Box<TypeExpr>,
        DimVec,
    ),
    /// Secret-tainted value subject to constant-time / non-leakage rules.
    Secret(#[serde(deserialize_with = "de_boxed")] Box<TypeExpr>),
    /// Fallible computation returning an `Ok` type or a named error tag.
    Result(
        #[serde(deserialize_with = "de_boxed")] Box<TypeExpr>,
        #[serde(deserialize_with = "de_string")] String,
    ),
}

/// Binary operators supported in expressions.
#[derive(Copy, Clone, Eq, PartialEq, Ord, PartialOrd, Hash, Debug, Serialize, Deserialize)]
pub enum BinOp {
    /// Addition (`+`).
    Add,
    /// Subtraction (`-`).
    Sub,
    /// Multiplication (`*`).
    Mul,
    /// Division (`/`).
    Div,
    /// Equality comparison (`==`).
    Eq,
    /// Less-than comparison (`<`).
    Lt,
    /// Greater-than comparison (`>`).
    Gt,
    /// Logical conjunction (`&&`).
    And,
    /// Logical disjunction (`||`).
    Or,
}

/// Function parameter binding.
#[derive(Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub struct Param {
    /// Human-readable parameter name (ignored by semantic hashing).
    #[serde(deserialize_with = "de_string")]
    pub name: String,
    /// Parameter ownership discipline.
    pub ownership: Ownership,
    /// Parameter type.
    pub ty: TypeExpr,
}

/// Expression node in the Ahsare AST.
#[derive(Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub enum Expr {
    /// 64-bit signed integer literal.
    IntLit(i64),
    /// 64-bit float literal stored as `f64::to_bits()` for exact equality and canonical hashing.
    FloatLit(u64),
    /// Boolean literal.
    BoolLit(bool),
    /// Reference to a lexical variable via its De Bruijn index (`name` is metadata only).
    LocalVar {
        /// Human-readable variable name (ignored by semantic hashing).
        #[serde(deserialize_with = "de_string")]
        name: String,
        /// Zero-based De Bruijn lexical binding index.
        debruijn_idx: u32,
    },
    /// Lexical binding introducing a local variable (`name` is metadata only).
    Let {
        /// Human-readable binding name (ignored by semantic hashing).
        #[serde(deserialize_with = "de_string")]
        name: String,
        /// Optional explicit type annotation.
        ty: Option<TypeExpr>,
        /// Bound initializer expression.
        #[serde(deserialize_with = "de_boxed")]
        value: Box<Expr>,
    },
    /// Binary operation.
    BinOp {
        /// Operator kind.
        op: BinOp,
        /// Left operand.
        #[serde(deserialize_with = "de_boxed")]
        left: Box<Expr>,
        /// Right operand.
        #[serde(deserialize_with = "de_boxed")]
        right: Box<Expr>,
    },
    /// Conditional branch expression.
    If {
        /// Condition expression.
        #[serde(deserialize_with = "de_boxed")]
        cond: Box<Expr>,
        /// Evaluated when `cond` is true.
        #[serde(deserialize_with = "de_boxed")]
        then_branch: Box<Expr>,
        /// Evaluated when `cond` is false.
        #[serde(deserialize_with = "de_boxed")]
        else_branch: Box<Expr>,
    },
    /// Content-addressed call to another function identified by its semantic hash.
    Call {
        /// Semantic [`NodeHash`] of the callee function.
        target_hash: NodeHash,
        /// Call arguments.
        #[serde(deserialize_with = "de_exprs")]
        args: Vec<Expr>,
    },
    /// Wraps an inner value in a `Secret<T>` taint boundary.
    SecretWrap(#[serde(deserialize_with = "de_boxed")] Box<Expr>),
    /// Constant-time equality comparison on secret values.
    CtEq(
        #[serde(deserialize_with = "de_boxed")] Box<Expr>,
        #[serde(deserialize_with = "de_boxed")] Box<Expr>,
    ),
    /// Emits a value to an observable log sink (disallowed on secrets).
    Log(#[serde(deserialize_with = "de_boxed")] Box<Expr>),
    /// Allocates a new linear qubit.
    QubitNew,
    /// Consumes and measures a linear qubit into a classical boolean.
    QubitMeasure(#[serde(deserialize_with = "de_boxed")] Box<Expr>),
    /// Reads a replicated mesh state key.
    SyncRead {
        /// Replicated key identifier.
        #[serde(deserialize_with = "de_string")]
        key: String,
    },
    /// Writes a value to a replicated mesh state key.
    SyncWrite {
        /// Replicated key identifier.
        #[serde(deserialize_with = "de_string")]
        key: String,
        /// Value expression to persist.
        #[serde(deserialize_with = "de_boxed")]
        value: Box<Expr>,
    },
    /// Early return from the enclosing function.
    Return(#[serde(deserialize_with = "de_boxed")] Box<Expr>),
    /// Sequential block of expressions evaluating to the final expression (or `Unit` if empty).
    Block(#[serde(deserialize_with = "de_exprs")] Vec<Expr>),
}

impl Expr {
    /// Convenience constructor for [`Expr::FloatLit`] using `f64::to_bits()`.
    pub fn float(value: f64) -> Self {
        Self::FloatLit(value.to_bits())
    }
}

/// Function definition with capability annotations and content-addressed semantic hashing.
#[derive(Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub struct FnDef {
    /// Human-readable function name (ignored by [`FnDef::semantic_hash`]).
    #[serde(deserialize_with = "de_string")]
    pub name: String,
    /// Parameter list.
    #[serde(deserialize_with = "de_counted_vec")]
    pub params: Vec<Param>,
    /// Return type.
    pub return_type: TypeExpr,
    /// Required runtime capabilities.
    pub capabilities: CapabilityMask,
    /// Function body expression.
    pub body: Expr,
}

impl FnDef {
    /// Computes the alpha-equivalent BLAKE3 semantic hash of this function.
    ///
    /// Canonical hashing covers parameter ownership and types, `return_type`,
    /// `capabilities`, and `body` recursively, while ignoring human-readable names
    /// (`FnDef::name`, `Param::name`, `LocalVar::name`, and `Let::name`).
    pub fn semantic_hash(&self) -> NodeHash {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"ahsare.ast.FnDef.v1");

        hash_u64(&mut hasher, self.params.len() as u64);
        for param in &self.params {
            hash_ownership(&mut hasher, param.ownership);
            hash_type_expr(&mut hasher, &param.ty);
        }

        hash_type_expr(&mut hasher, &self.return_type);
        hash_u64(&mut hasher, self.capabilities.0);
        hash_expr(&mut hasher, &self.body);

        NodeHash(*hasher.finalize().as_bytes())
    }
}

/// Top-level Ahsare module containing a collection of function definitions.
#[derive(Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub struct AstModule {
    /// Module name.
    #[serde(deserialize_with = "de_string")]
    pub name: String,
    /// Functions defined in the module.
    #[serde(deserialize_with = "de_counted_vec")]
    pub functions: Vec<FnDef>,
}

fn hash_u64(hasher: &mut blake3::Hasher, value: u64) {
    hasher.update(&value.to_le_bytes());
}

fn hash_bytes(hasher: &mut blake3::Hasher, bytes: &[u8]) {
    hash_u64(hasher, bytes.len() as u64);
    hasher.update(bytes);
}

fn hash_ownership(hasher: &mut blake3::Hasher, ownership: Ownership) {
    let tag: u8 = match ownership {
        Ownership::Own => 0,
        Ownership::Ref => 1,
        Ownership::RefMut => 2,
        Ownership::Shared => 3,
    };
    hasher.update(&[tag]);
}

fn hash_bin_op(hasher: &mut blake3::Hasher, op: BinOp) {
    let tag: u8 = match op {
        BinOp::Add => 0,
        BinOp::Sub => 1,
        BinOp::Mul => 2,
        BinOp::Div => 3,
        BinOp::Eq => 4,
        BinOp::Lt => 5,
        BinOp::Gt => 6,
        BinOp::And => 7,
        BinOp::Or => 8,
    };
    hasher.update(&[tag]);
}

fn hash_type_expr(hasher: &mut blake3::Hasher, ty: &TypeExpr) {
    match ty {
        TypeExpr::Int64 => {
            hasher.update(&[0]);
        }
        TypeExpr::Float64 => {
            hasher.update(&[1]);
        }
        TypeExpr::Bool => {
            hasher.update(&[2]);
        }
        TypeExpr::Unit => {
            hasher.update(&[3]);
        }
        TypeExpr::Qubit => {
            hasher.update(&[4]);
        }
        TypeExpr::Qty(inner, dims) => {
            hasher.update(&[5]);
            hash_type_expr(hasher, inner);
            for exp in dims.0 {
                hasher.update(&exp.to_le_bytes());
            }
        }
        TypeExpr::Secret(inner) => {
            hasher.update(&[6]);
            hash_type_expr(hasher, inner);
        }
        TypeExpr::Result(ok_ty, err_name) => {
            hasher.update(&[7]);
            hash_type_expr(hasher, ok_ty);
            hash_bytes(hasher, err_name.as_bytes());
        }
    }
}

fn hash_expr(hasher: &mut blake3::Hasher, expr: &Expr) {
    match expr {
        Expr::IntLit(v) => {
            hasher.update(&[0]);
            hasher.update(&v.to_le_bytes());
        }
        Expr::FloatLit(bits) => {
            hasher.update(&[1]);
            hasher.update(&bits.to_le_bytes());
        }
        Expr::BoolLit(b) => {
            hasher.update(&[2, u8::from(*b)]);
        }
        Expr::LocalVar {
            name: _,
            debruijn_idx,
        } => {
            hasher.update(&[3]);
            hasher.update(&debruijn_idx.to_le_bytes());
        }
        Expr::Let { name: _, ty, value } => {
            hasher.update(&[4]);
            match ty {
                None => {
                    hasher.update(&[0]);
                }
                Some(t) => {
                    hasher.update(&[1]);
                    hash_type_expr(hasher, t);
                }
            }
            hash_expr(hasher, value);
        }
        Expr::BinOp { op, left, right } => {
            hasher.update(&[5]);
            hash_bin_op(hasher, *op);
            hash_expr(hasher, left);
            hash_expr(hasher, right);
        }
        Expr::If {
            cond,
            then_branch,
            else_branch,
        } => {
            hasher.update(&[6]);
            hash_expr(hasher, cond);
            hash_expr(hasher, then_branch);
            hash_expr(hasher, else_branch);
        }
        Expr::Call { target_hash, args } => {
            hasher.update(&[7]);
            hasher.update(&target_hash.0);
            hash_u64(hasher, args.len() as u64);
            for arg in args {
                hash_expr(hasher, arg);
            }
        }
        Expr::SecretWrap(inner) => {
            hasher.update(&[8]);
            hash_expr(hasher, inner);
        }
        Expr::CtEq(lhs, rhs) => {
            hasher.update(&[9]);
            hash_expr(hasher, lhs);
            hash_expr(hasher, rhs);
        }
        Expr::Log(inner) => {
            hasher.update(&[10]);
            hash_expr(hasher, inner);
        }
        Expr::QubitNew => {
            hasher.update(&[11]);
        }
        Expr::QubitMeasure(inner) => {
            hasher.update(&[12]);
            hash_expr(hasher, inner);
        }
        Expr::SyncRead { key } => {
            hasher.update(&[13]);
            hash_bytes(hasher, key.as_bytes());
        }
        Expr::SyncWrite { key, value } => {
            hasher.update(&[14]);
            hash_bytes(hasher, key.as_bytes());
            hash_expr(hasher, value);
        }
        Expr::Return(inner) => {
            hasher.update(&[15]);
            hash_expr(hasher, inner);
        }
        Expr::Block(exprs) => {
            hasher.update(&[16]);
            hash_u64(hasher, exprs.len() as u64);
            for item in exprs {
                hash_expr(hasher, item);
            }
        }
    }
}
