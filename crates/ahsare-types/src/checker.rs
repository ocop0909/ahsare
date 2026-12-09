//! Type checker implementation covering dimensional analysis, transitive
//! capabilities, `secret<T>` information-flow control, and linear `qubit` tracking.

use crate::error::TypeError;
use ahsare_ast::{
    AstModule, BinOp, CapabilityMask, DimVec, Expr, FnDef, NodeHash, Ownership, TypeExpr,
};
use std::collections::HashMap;

/// Lexical variable binding tracked during function checking.
#[derive(Clone, Debug)]
struct Binding {
    name: String,
    ty: TypeExpr,
    moved: bool,
}

impl Binding {
    fn is_linear(&self) -> bool {
        contains_qubit(&self.ty)
    }
}

/// Evaluation mode for linear bindings (`Qubit`).
#[derive(Copy, Clone, Eq, PartialEq)]
enum MoveMode {
    /// Consumes a linear binding (`own` move, `QubitMeasure`, `Let`, `Return`, etc.).
    Consume,
    /// Borrows a binding (`Ownership::Ref` or `Ownership::RefMut` call argument).
    Borrow,
}

/// Result of checking an expression, including whether control flow unconditionally returns.
#[derive(Clone, Debug)]
struct ExprOutcome {
    ty: TypeExpr,
    diverges: bool,
}

/// Static type checker for Ahsare AST modules and functions.
///
/// Enforces:
/// - **Zero-cost dimensional analysis** on [`TypeExpr::Qty`] arithmetic and comparisons.
/// - **Transitive capability security** across function calls (`uses`) and built-in
///   capabilities (`DB` for `SyncRead`/`SyncWrite`; `QUANTUM` for `QubitNew`/`QubitMeasure`).
///   `SecretWrap` and `CtEq` are permitted in both pure and enclave contexts so secret
///   information-flow rules apply uniformly.
/// - **`secret<T>` information-flow control (IFC)** forbidding branching (`If`) and logging
///   (`Log`) on secret values while permitting constant-time equality (`CtEq`).
/// - **Linear `qubit` no-cloning checks** forbidding `Ownership::Shared` on qubits and
///   rejecting any reference to a `Qubit` binding after it has been consumed.
#[derive(Debug, Default, Clone)]
pub struct TypeChecker {
    functions: HashMap<NodeHash, FnDef>,
}

impl TypeChecker {
    /// Creates an empty [`TypeChecker`] with no registered functions.
    pub fn new() -> Self {
        Self {
            functions: HashMap::new(),
        }
    }

    /// Registers a function definition indexed by its alpha-equivalent [`FnDef::semantic_hash`].
    pub fn register_fn(&mut self, func: &FnDef) {
        self.functions.insert(func.semantic_hash(), func.clone());
    }

    /// Returns a previously registered function definition by its semantic hash, if present.
    pub fn lookup_fn(&self, hash: &NodeHash) -> Option<&FnDef> {
        self.functions.get(hash)
    }

    /// Registers all functions in `module` and type-checks every function body.
    ///
    /// Registering the entire module up front enables forward calls and mutual recursion
    /// between functions defined in the same module.
    pub fn check_module(&mut self, module: &AstModule) -> Result<(), TypeError> {
        for func in &module.functions {
            self.register_fn(func);
        }
        for func in &module.functions {
            self.check_fn(func)?;
        }
        Ok(())
    }

    /// Type-checks a single function definition and returns its verified return type.
    pub fn check_fn(&self, func: &FnDef) -> Result<TypeExpr, TypeError> {
        let mut env = Vec::with_capacity(func.params.len());

        // Validate parameter ownership constraints before checking the body.
        for param in &func.params {
            if param.ownership == Ownership::Shared && contains_qubit(&param.ty) {
                return Err(TypeError::SharedQubitForbidden {
                    param_name: param.name.clone(),
                });
            }
        }

        // Push parameters in reverse so `params[0]` sits at De Bruijn index 0,
        // `params[1]` at index 1, etc., matching `ahsare-ast` De Bruijn conventions.
        for param in func.params.iter().rev() {
            env.push(Binding {
                name: param.name.clone(),
                ty: param.ty.clone(),
                moved: false,
            });
        }

        let outcome = self.check_expr(func, &func.body, &mut env, MoveMode::Consume)?;
        if !outcome.diverges && outcome.ty != func.return_type {
            return Err(TypeError::TypeMismatch {
                expected: func.return_type.clone(),
                found: outcome.ty,
            });
        }

        Ok(func.return_type.clone())
    }

    fn check_expr(
        &self,
        caller: &FnDef,
        expr: &Expr,
        env: &mut Vec<Binding>,
        mode: MoveMode,
    ) -> Result<ExprOutcome, TypeError> {
        match expr {
            Expr::IntLit(_) => Ok(ExprOutcome {
                ty: TypeExpr::Int64,
                diverges: false,
            }),
            Expr::FloatLit(_) => Ok(ExprOutcome {
                ty: TypeExpr::Float64,
                diverges: false,
            }),
            Expr::BoolLit(_) => Ok(ExprOutcome {
                ty: TypeExpr::Bool,
                diverges: false,
            }),
            Expr::LocalVar { name, debruijn_idx } => {
                let idx = *debruijn_idx as usize;
                if idx >= env.len() {
                    return Err(TypeError::UnknownVariable {
                        name: name.clone(),
                        debruijn_idx: *debruijn_idx,
                    });
                }
                let slot = env.len() - 1 - idx;
                let binding = &mut env[slot];
                if binding.is_linear() {
                    if binding.moved {
                        let reported_name = if name.is_empty() {
                            binding.name.clone()
                        } else {
                            name.clone()
                        };
                        return Err(TypeError::LinearUseAfterMove {
                            var_name: reported_name,
                            debruijn_idx: *debruijn_idx,
                        });
                    }
                    if mode == MoveMode::Consume {
                        binding.moved = true;
                    }
                }
                Ok(ExprOutcome {
                    ty: binding.ty.clone(),
                    diverges: false,
                })
            }
            Expr::Let { name, ty, value } => {
                let val_outcome = self.check_expr(caller, value, env, MoveMode::Consume)?;
                let bound_ty = match ty {
                    Some(annotated) => {
                        if !val_outcome.diverges && val_outcome.ty != *annotated {
                            return Err(TypeError::TypeMismatch {
                                expected: annotated.clone(),
                                found: val_outcome.ty,
                            });
                        }
                        annotated.clone()
                    }
                    None => val_outcome.ty,
                };
                env.push(Binding {
                    name: name.clone(),
                    ty: bound_ty,
                    moved: false,
                });
                Ok(ExprOutcome {
                    ty: TypeExpr::Unit,
                    diverges: val_outcome.diverges,
                })
            }
            Expr::BinOp { op, left, right } => {
                let lhs = self.check_expr(caller, left, env, MoveMode::Consume)?;
                let rhs = self.check_expr(caller, right, env, MoveMode::Consume)?;
                let result_ty = check_binop(*op, lhs.ty, rhs.ty)?;
                Ok(ExprOutcome {
                    ty: result_ty,
                    diverges: lhs.diverges || rhs.diverges,
                })
            }
            Expr::If {
                cond,
                then_branch,
                else_branch,
            } => self.check_if(caller, cond, then_branch, else_branch, env),
            Expr::Call { target_hash, args } => {
                self.check_call(caller, *target_hash, args, env)
            }
            Expr::SecretWrap(inner) => {
                let inner_outcome = self.check_expr(caller, inner, env, MoveMode::Consume)?;
                Ok(ExprOutcome {
                    ty: TypeExpr::Secret(Box::new(inner_outcome.ty)),
                    diverges: inner_outcome.diverges,
                })
            }
            Expr::CtEq(lhs, rhs) => {
                let lhs_out = self.check_expr(caller, lhs, env, MoveMode::Consume)?;
                let rhs_out = self.check_expr(caller, rhs, env, MoveMode::Consume)?;
                if !lhs_out.diverges && !rhs_out.diverges {
                    let ty = check_ct_eq(lhs_out.ty, rhs_out.ty)?;
                    Ok(ExprOutcome {
                        ty,
                        diverges: false,
                    })
                } else {
                    Ok(ExprOutcome {
                        ty: TypeExpr::Secret(Box::new(TypeExpr::Bool)),
                        diverges: lhs_out.diverges || rhs_out.diverges,
                    })
                }
            }
            Expr::Log(inner) => {
                let val_out = self.check_expr(caller, inner, env, MoveMode::Consume)?;
                if !val_out.diverges && contains_secret(&val_out.ty) {
                    return Err(TypeError::SecretLeakForbidden);
                }
                Ok(ExprOutcome {
                    ty: TypeExpr::Unit,
                    diverges: val_out.diverges,
                })
            }
            Expr::QubitNew => {
                require_capability(caller, CapabilityMask::QUANTUM)?;
                Ok(ExprOutcome {
                    ty: TypeExpr::Qubit,
                    diverges: false,
                })
            }
            Expr::QubitMeasure(inner) => {
                require_capability(caller, CapabilityMask::QUANTUM)?;
                let inner_out = self.check_expr(caller, inner, env, MoveMode::Consume)?;
                if !inner_out.diverges && inner_out.ty != TypeExpr::Qubit {
                    return Err(TypeError::TypeMismatch {
                        expected: TypeExpr::Qubit,
                        found: inner_out.ty,
                    });
                }
                Ok(ExprOutcome {
                    ty: TypeExpr::Bool,
                    diverges: inner_out.diverges,
                })
            }
            Expr::SyncRead { key: _ } => {
                // Replicated state reads require DB capability (`uses Db`).
                require_capability(caller, CapabilityMask::DB)?;
                // `Expr::SyncRead` carries no inline type annotation; default to scalar `Int64`.
                Ok(ExprOutcome {
                    ty: TypeExpr::Int64,
                    diverges: false,
                })
            }
            Expr::SyncWrite { key: _, value } => {
                // Replicated state writes require DB capability (`uses Db`).
                require_capability(caller, CapabilityMask::DB)?;
                let val_out = self.check_expr(caller, value, env, MoveMode::Consume)?;
                Ok(ExprOutcome {
                    ty: TypeExpr::Unit,
                    diverges: val_out.diverges,
                })
            }
            Expr::Return(inner) => {
                let val_out = self.check_expr(caller, inner, env, MoveMode::Consume)?;
                if !val_out.diverges && val_out.ty != caller.return_type {
                    return Err(TypeError::TypeMismatch {
                        expected: caller.return_type.clone(),
                        found: val_out.ty,
                    });
                }
                Ok(ExprOutcome {
                    ty: caller.return_type.clone(),
                    diverges: true,
                })
            }
            Expr::Block(exprs) => {
                if exprs.is_empty() {
                    return Ok(ExprOutcome {
                        ty: TypeExpr::Unit,
                        diverges: false,
                    });
                }
                let saved_len = env.len();
                let mut any_diverged = false;
                let mut last_ty = TypeExpr::Unit;

                let result = (|| -> Result<ExprOutcome, TypeError> {
                    for item in exprs {
                        let out = self.check_expr(caller, item, env, MoveMode::Consume)?;
                        if out.diverges {
                            any_diverged = true;
                        }
                        last_ty = out.ty;
                    }
                    Ok(ExprOutcome {
                        ty: if any_diverged {
                            caller.return_type.clone()
                        } else {
                            last_ty
                        },
                        diverges: any_diverged,
                    })
                })();

                // Restore scope depth while preserving moved flags of outer bindings.
                env.truncate(saved_len);
                result
            }
        }
    }

    fn check_if(
        &self,
        caller: &FnDef,
        cond: &Expr,
        then_branch: &Expr,
        else_branch: &Expr,
        env: &mut Vec<Binding>,
    ) -> Result<ExprOutcome, TypeError> {
        let cond_out = self.check_expr(caller, cond, env, MoveMode::Consume)?;
        if !cond_out.diverges {
            if contains_secret(&cond_out.ty) {
                return Err(TypeError::SecretBranchForbidden);
            }
            if cond_out.ty != TypeExpr::Bool {
                return Err(TypeError::TypeMismatch {
                    expected: TypeExpr::Bool,
                    found: cond_out.ty,
                });
            }
        }

        let base_len = env.len();
        let mut then_env = env.clone();
        let then_out = self.check_expr(caller, then_branch, &mut then_env, MoveMode::Consume)?;

        let mut else_env = env.clone();
        let else_out = self.check_expr(caller, else_branch, &mut else_env, MoveMode::Consume)?;

        // Merge linear consumption state across branches back into `env`.
        for i in 0..base_len {
            env[i].moved = match (then_out.diverges, else_out.diverges) {
                (true, false) => else_env[i].moved,
                (false, true) => then_env[i].moved,
                _ => then_env[i].moved || else_env[i].moved,
            };
        }

        match (then_out.diverges, else_out.diverges) {
            (true, false) => Ok(ExprOutcome {
                ty: else_out.ty,
                diverges: cond_out.diverges,
            }),
            (false, true) => Ok(ExprOutcome {
                ty: then_out.ty,
                diverges: cond_out.diverges,
            }),
            (true, true) => Ok(ExprOutcome {
                ty: then_out.ty,
                diverges: true,
            }),
            (false, false) => {
                if then_out.ty != else_out.ty {
                    return Err(TypeError::TypeMismatch {
                        expected: then_out.ty,
                        found: else_out.ty,
                    });
                }
                Ok(ExprOutcome {
                    ty: then_out.ty,
                    diverges: cond_out.diverges,
                })
            }
        }
    }

    fn check_call(
        &self,
        caller: &FnDef,
        target_hash: NodeHash,
        args: &[Expr],
        env: &mut Vec<Binding>,
    ) -> Result<ExprOutcome, TypeError> {
        let callee = if let Some(found) = self.functions.get(&target_hash) {
            found
        } else if target_hash == caller.semantic_hash() {
            caller
        } else {
            return Err(TypeError::UnknownCallee(target_hash));
        };

        let missing = callee.capabilities.missing_from(caller.capabilities);
        if !missing.is_pure() {
            return Err(TypeError::CapabilityViolation {
                caller: caller.name.clone(),
                callee_hash: target_hash,
                missing,
            });
        }

        if args.len() != callee.params.len() {
            return Err(TypeError::ArityMismatch {
                expected: callee.params.len(),
                found: args.len(),
            });
        }

        let mut any_diverged = false;
        for (arg, param) in args.iter().zip(&callee.params) {
            let arg_mode = match param.ownership {
                Ownership::Ref | Ownership::RefMut => MoveMode::Borrow,
                Ownership::Own | Ownership::Shared => MoveMode::Consume,
            };
            let arg_out = self.check_expr(caller, arg, env, arg_mode)?;
            if arg_out.diverges {
                any_diverged = true;
            } else if arg_out.ty != param.ty {
                return Err(TypeError::TypeMismatch {
                    expected: param.ty.clone(),
                    found: arg_out.ty,
                });
            }
        }

        Ok(ExprOutcome {
            ty: callee.return_type.clone(),
            diverges: any_diverged,
        })
    }
}

fn require_capability(caller: &FnDef, required: CapabilityMask) -> Result<(), TypeError> {
    let missing = required.missing_from(caller.capabilities);
    if !missing.is_pure() {
        return Err(TypeError::CapabilityViolation {
            caller: caller.name.clone(),
            callee_hash: NodeHash::ZERO,
            missing,
        });
    }
    Ok(())
}

fn check_binop(op: BinOp, left: TypeExpr, right: TypeExpr) -> Result<TypeExpr, TypeError> {
    match op {
        BinOp::Add | BinOp::Sub => match (left, right) {
            (TypeExpr::Int64, TypeExpr::Int64) => Ok(TypeExpr::Int64),
            (TypeExpr::Float64, TypeExpr::Float64) => Ok(TypeExpr::Float64),
            (TypeExpr::Qty(s1, d1), TypeExpr::Qty(s2, d2)) => {
                validate_qty_scalars(&s1, &s2)?;
                if d1 != d2 {
                    return Err(TypeError::DimensionMismatch {
                        op,
                        left: d1,
                        right: d2,
                    });
                }
                Ok(TypeExpr::Qty(s1, d1))
            }
            (l @ (TypeExpr::Int64 | TypeExpr::Float64 | TypeExpr::Qty(..)), r) => {
                Err(TypeError::TypeMismatch {
                    expected: l,
                    found: r,
                })
            }
            (l, _) => Err(TypeError::TypeMismatch {
                expected: TypeExpr::Int64,
                found: l,
            }),
        },
        BinOp::Mul | BinOp::Div => match (left, right) {
            (TypeExpr::Int64, TypeExpr::Int64) => Ok(TypeExpr::Int64),
            (TypeExpr::Float64, TypeExpr::Float64) => Ok(TypeExpr::Float64),
            (TypeExpr::Qty(s1, d1), TypeExpr::Qty(s2, d2)) => {
                validate_qty_scalars(&s1, &s2)?;
                let dims = if op == BinOp::Mul {
                    d1.mul_dims(d2)
                } else {
                    d1.div_dims(d2)
                };
                Ok(TypeExpr::Qty(s1, dims))
            }
            // Allow scaling a dimensional quantity by a compatible dimensionless scalar.
            (TypeExpr::Qty(s1, d1), s2 @ (TypeExpr::Int64 | TypeExpr::Float64)) => {
                validate_qty_scalars(&s1, &s2)?;
                Ok(TypeExpr::Qty(s1, d1))
            }
            (s1 @ (TypeExpr::Int64 | TypeExpr::Float64), TypeExpr::Qty(s2, d2)) => {
                validate_qty_scalars(&s1, &s2)?;
                let dims = if op == BinOp::Mul {
                    d2
                } else {
                    DimVec::SCALAR.div_dims(d2)
                };
                Ok(TypeExpr::Qty(s2, dims))
            }
            (l @ (TypeExpr::Int64 | TypeExpr::Float64 | TypeExpr::Qty(..)), r) => {
                Err(TypeError::TypeMismatch {
                    expected: l,
                    found: r,
                })
            }
            (l, _) => Err(TypeError::TypeMismatch {
                expected: TypeExpr::Int64,
                found: l,
            }),
        },
        BinOp::Eq | BinOp::Lt | BinOp::Gt => match (left, right) {
            (TypeExpr::Int64, TypeExpr::Int64) | (TypeExpr::Float64, TypeExpr::Float64) => {
                Ok(TypeExpr::Bool)
            }
            (TypeExpr::Bool, TypeExpr::Bool) | (TypeExpr::Unit, TypeExpr::Unit)
                if op == BinOp::Eq =>
            {
                Ok(TypeExpr::Bool)
            }
            (TypeExpr::Qty(s1, d1), TypeExpr::Qty(s2, d2)) => {
                validate_qty_scalars(&s1, &s2)?;
                if d1 != d2 {
                    return Err(TypeError::DimensionMismatch {
                        op,
                        left: d1,
                        right: d2,
                    });
                }
                Ok(TypeExpr::Bool)
            }
            (TypeExpr::Secret(inner), _) => Err(TypeError::TypeMismatch {
                expected: (*inner).clone(),
                found: TypeExpr::Secret(inner),
            }),
            (l @ (TypeExpr::Int64 | TypeExpr::Float64 | TypeExpr::Qty(..)), r) => {
                Err(TypeError::TypeMismatch {
                    expected: l,
                    found: r,
                })
            }
            (TypeExpr::Bool, r) if op == BinOp::Eq => Err(TypeError::TypeMismatch {
                expected: TypeExpr::Bool,
                found: r,
            }),
            (l, _) => Err(TypeError::TypeMismatch {
                expected: TypeExpr::Int64,
                found: l,
            }),
        },
        BinOp::And | BinOp::Or => match (left, right) {
            (TypeExpr::Bool, TypeExpr::Bool) => Ok(TypeExpr::Bool),
            (TypeExpr::Bool, r) => Err(TypeError::TypeMismatch {
                expected: TypeExpr::Bool,
                found: r,
            }),
            (l, _) => Err(TypeError::TypeMismatch {
                expected: TypeExpr::Bool,
                found: l,
            }),
        },
    }
}

fn validate_qty_scalars(s1: &TypeExpr, s2: &TypeExpr) -> Result<(), TypeError> {
    if !is_numeric_scalar(s1) {
        return Err(TypeError::TypeMismatch {
            expected: TypeExpr::Float64,
            found: s1.clone(),
        });
    }
    if s1 != s2 {
        return Err(TypeError::TypeMismatch {
            expected: s1.clone(),
            found: s2.clone(),
        });
    }
    Ok(())
}

fn check_ct_eq(lhs: TypeExpr, rhs: TypeExpr) -> Result<TypeExpr, TypeError> {
    if contains_qubit(&lhs) {
        return Err(TypeError::TypeMismatch {
            expected: TypeExpr::Int64,
            found: lhs,
        });
    }
    if contains_qubit(&rhs) {
        return Err(TypeError::TypeMismatch {
            expected: TypeExpr::Int64,
            found: rhs,
        });
    }

    let compatible = match (lhs, rhs) {
        (TypeExpr::Secret(a), TypeExpr::Secret(b)) => {
            if a == b {
                Ok(())
            } else {
                Err(TypeError::TypeMismatch {
                    expected: *a,
                    found: *b,
                })
            }
        }
        (TypeExpr::Secret(a), b) => {
            if *a == b {
                Ok(())
            } else {
                Err(TypeError::TypeMismatch {
                    expected: *a,
                    found: b,
                })
            }
        }
        (a, TypeExpr::Secret(b)) => {
            if a == *b {
                Ok(())
            } else {
                Err(TypeError::TypeMismatch {
                    expected: a,
                    found: *b,
                })
            }
        }
        (a, b) => {
            if a == b {
                Ok(())
            } else {
                Err(TypeError::TypeMismatch {
                    expected: a,
                    found: b,
                })
            }
        }
    };

    compatible?;
    Ok(TypeExpr::Secret(Box::new(TypeExpr::Bool)))
}

fn is_numeric_scalar(ty: &TypeExpr) -> bool {
    matches!(ty, TypeExpr::Int64 | TypeExpr::Float64)
}

fn contains_qubit(ty: &TypeExpr) -> bool {
    match ty {
        TypeExpr::Qubit => true,
        TypeExpr::Qty(inner, _) | TypeExpr::Secret(inner) | TypeExpr::Result(inner, _) => {
            contains_qubit(inner)
        }
        TypeExpr::Int64 | TypeExpr::Float64 | TypeExpr::Bool | TypeExpr::Unit => false,
    }
}

fn contains_secret(ty: &TypeExpr) -> bool {
    match ty {
        TypeExpr::Secret(_) => true,
        TypeExpr::Qty(inner, _) | TypeExpr::Result(inner, _) => contains_secret(inner),
        TypeExpr::Int64 | TypeExpr::Float64 | TypeExpr::Bool | TypeExpr::Unit | TypeExpr::Qubit => {
            false
        }
    }
}
