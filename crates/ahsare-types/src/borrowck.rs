//! Hybrid borrow checker enforcing non-escaping lexical borrows and acyclic
//! shared ownership graphs across struct definitions.

use ahsare_ast::{Expr, FnDef, Ownership};
use std::collections::HashMap;
use thiserror::Error;

/// Errors produced by the hybrid borrow and ownership graph checker.
#[derive(Debug, Clone, Eq, PartialEq, Error)]
pub enum BorrowError {
    /// A lexical borrow (`&T` / `&mut T`) attempted to escape its defining scope or struct.
    #[error("borrowed reference cannot escape `{fn_name}`: {detail}")]
    RefEscapeForbidden {
        /// Enclosing function or struct name where the escape occurred.
        fn_name: String,
        /// Human-readable description of the forbidden reference escape.
        detail: String,
    },

    /// A cycle of strong [`FieldRefKind::Shared`] edges exists in the struct graph.
    #[error("strong shared ownership cycle forbidden: {}", cycle.join(" -> "))]
    SharedCycleForbidden {
        /// Ordered sequence of struct names forming the cycle.
        cycle: Vec<String>,
    },
}

/// Ownership discipline for a struct field pointing to another struct.
#[derive(Copy, Clone, Eq, PartialEq, Ord, PartialOrd, Hash, Debug)]
pub enum FieldRefKind {
    /// Exclusive owned field (`own`).
    Own,
    /// Reference-counted strong shared ownership (`shared`).
    Shared,
    /// Non-owning weak reference breaking strong cycles (`weak`).
    Weak,
    /// Lexical borrow (`&T` / `&mut T`), forbidden inside heap/struct definitions.
    LexicalRef,
}

/// Node in a struct field ownership graph used for cycle and escape analysis.
#[derive(Clone, Eq, PartialEq, Debug)]
pub struct StructGraphNode {
    /// Struct type name.
    pub name: String,
    /// Directed field edges: `(field_name, ownership_kind, target_struct_name)`.
    pub fields: Vec<(String, FieldRefKind, String)>,
}

impl StructGraphNode {
    /// Convenience constructor for a [`StructGraphNode`].
    pub fn new(name: impl Into<String>, fields: Vec<(String, FieldRefKind, String)>) -> Self {
        Self {
            name: name.into(),
            fields,
        }
    }
}

/// Hybrid borrow checker enforcing:
/// 1. Function-level non-escape of [`Ownership::Ref`] / [`Ownership::RefMut`] parameters.
/// 2. Struct-graph rejection of [`FieldRefKind::LexicalRef`] fields and strong
///    [`FieldRefKind::Shared`] reference cycles (while allowing [`FieldRefKind::Weak`] back-edges).
#[derive(Copy, Clone, Debug, Default)]
pub struct BorrowChecker;

impl BorrowChecker {
    /// Verifies that `func` does not return a borrowed [`Ownership::Ref`] or
    /// [`Ownership::RefMut`] parameter directly via `Return(LocalVar)` or as a tail expression.
    pub fn check_fn_no_ref_escape(func: &FnDef) -> Result<(), BorrowError> {
        let mut env: Vec<Option<(String, Ownership)>> = Vec::with_capacity(func.params.len());
        // Push parameters in reverse so `params[0]` maps to De Bruijn index 0.
        for param in func.params.iter().rev() {
            let borrowed = match param.ownership {
                Ownership::Ref | Ownership::RefMut => Some((param.name.clone(), param.ownership)),
                Ownership::Own | Ownership::Shared => None,
            };
            env.push(borrowed);
        }

        check_expr_escape(&func.name, &func.body, &mut env, true)?;
        Ok(())
    }

    /// Validates a graph of struct definitions:
    /// - Rejects any [`FieldRefKind::LexicalRef`] field with [`BorrowError::RefEscapeForbidden`].
    /// - Detects cycles over [`FieldRefKind::Shared`] edges (ignoring [`FieldRefKind::Weak`] and
    ///   [`FieldRefKind::Own`] edges) via 3-color DFS, returning [`BorrowError::SharedCycleForbidden`].
    pub fn check_struct_graph(nodes: &[StructGraphNode]) -> Result<(), BorrowError> {
        // 1. Reject any lexical reference stored inside a struct.
        for node in nodes {
            for (field_name, kind, target) in &node.fields {
                if *kind == FieldRefKind::LexicalRef {
                    return Err(BorrowError::RefEscapeForbidden {
                        fn_name: node.name.clone(),
                        detail: format!(
                            "struct `{}` field `{}` cannot store a lexical reference to `{}`",
                            node.name, field_name, target
                        ),
                    });
                }
            }
        }

        // 2. Build adjacency list of `Shared` edges only.
        let mut index_by_name: HashMap<&str, usize> = HashMap::with_capacity(nodes.len());
        for (idx, node) in nodes.iter().enumerate() {
            index_by_name.insert(node.name.as_str(), idx);
        }

        let mut shared_adj: Vec<Vec<usize>> = vec![Vec::new(); nodes.len()];
        for (idx, node) in nodes.iter().enumerate() {
            for (_field_name, kind, target) in &node.fields {
                if *kind == FieldRefKind::Shared {
                    if let Some(&target_idx) = index_by_name.get(target.as_str()) {
                        shared_adj[idx].push(target_idx);
                    }
                }
            }
        }

        // 3. Three-color DFS (`0 = unvisited`, `1 = visiting`, `2 = done`) for cycle detection.
        let mut color = vec![0u8; nodes.len()];
        let mut stack: Vec<usize> = Vec::new();

        for start in 0..nodes.len() {
            if color[start] == 0 {
                dfs_shared_cycle(start, nodes, &shared_adj, &mut color, &mut stack)?;
            }
        }

        Ok(())
    }
}

fn dfs_shared_cycle(
    node_idx: usize,
    nodes: &[StructGraphNode],
    adj: &[Vec<usize>],
    color: &mut [u8],
    stack: &mut Vec<usize>,
) -> Result<(), BorrowError> {
    color[node_idx] = 1;
    stack.push(node_idx);

    for &next_idx in &adj[node_idx] {
        match color[next_idx] {
            1 => {
                let start_pos = stack
                    .iter()
                    .position(|&idx| idx == next_idx)
                    .unwrap_or(0);
                let mut cycle: Vec<String> = stack[start_pos..]
                    .iter()
                    .map(|&idx| nodes[idx].name.clone())
                    .collect();
                cycle.push(nodes[next_idx].name.clone());
                return Err(BorrowError::SharedCycleForbidden { cycle });
            }
            0 => {
                dfs_shared_cycle(next_idx, nodes, adj, color, stack)?;
            }
            _ => {}
        }
    }

    stack.pop();
    color[node_idx] = 2;
    Ok(())
}

fn check_expr_escape(
    fn_name: &str,
    expr: &Expr,
    env: &mut Vec<Option<(String, Ownership)>>,
    in_return_pos: bool,
) -> Result<Option<(String, Ownership)>, BorrowError> {
    match expr {
        Expr::LocalVar { name, debruijn_idx } => {
            let idx = *debruijn_idx as usize;
            let Some(slot) = env.len().checked_sub(1 + idx) else {
                return Ok(None);
            };
            if let Some((origin_name, ownership)) = &env[slot] {
                if in_return_pos {
                    let display_name = if name.is_empty() {
                        origin_name.as_str()
                    } else {
                        name.as_str()
                    };
                    return Err(BorrowError::RefEscapeForbidden {
                        fn_name: fn_name.to_string(),
                        detail: format!(
                            "cannot return {ownership:?} parameter `{display_name}` (debruijn {debruijn_idx})"
                        ),
                    });
                }
                return Ok(Some((origin_name.clone(), *ownership)));
            }
            Ok(None)
        }
        Expr::Return(inner) => {
            check_expr_escape(fn_name, inner, env, true)?;
            Ok(None)
        }
        Expr::Block(exprs) => {
            if exprs.is_empty() {
                return Ok(None);
            }
            let saved_len = env.len();
            let mut result = Ok(None);
            for (i, item) in exprs.iter().enumerate() {
                let is_tail = i + 1 == exprs.len();
                match check_expr_escape(fn_name, item, env, in_return_pos && is_tail) {
                    Ok(val) => {
                        if is_tail {
                            result = Ok(val);
                        }
                    }
                    Err(err) => {
                        result = Err(err);
                        break;
                    }
                }
            }
            env.truncate(saved_len);
            result
        }
        Expr::Let { value, .. } => {
            let origin = check_expr_escape(fn_name, value, env, false)?;
            env.push(origin);
            Ok(None)
        }
        Expr::If {
            cond,
            then_branch,
            else_branch,
        } => {
            check_expr_escape(fn_name, cond, env, false)?;
            let mut then_env = env.clone();
            let then_origin = check_expr_escape(fn_name, then_branch, &mut then_env, in_return_pos)?;
            let mut else_env = env.clone();
            let else_origin = check_expr_escape(fn_name, else_branch, &mut else_env, in_return_pos)?;
            Ok(then_origin.or(else_origin))
        }
        Expr::BinOp { left, right, .. } | Expr::CtEq(left, right) => {
            check_expr_escape(fn_name, left, env, false)?;
            check_expr_escape(fn_name, right, env, false)?;
            Ok(None)
        }
        Expr::Call { args, .. } => {
            for arg in args {
                check_expr_escape(fn_name, arg, env, false)?;
            }
            Ok(None)
        }
        Expr::SecretWrap(inner)
        | Expr::Log(inner)
        | Expr::QubitMeasure(inner)
        | Expr::SyncWrite { value: inner, .. } => {
            check_expr_escape(fn_name, inner, env, false)?;
            Ok(None)
        }
        Expr::IntLit(_)
        | Expr::FloatLit(_)
        | Expr::BoolLit(_)
        | Expr::QubitNew
        | Expr::SyncRead { .. } => Ok(None),
    }
}
