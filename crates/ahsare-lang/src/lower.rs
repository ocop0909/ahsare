//! Lowering of surface Ahsare AST into content-addressed `ahsare_ast::AstModule`.

use crate::ast as surf;
use ahsare_ast::{AstModule, BinOp as AstBinOp, Expr as AstExpr, FnDef, NodeHash, Ownership, Param, TypeExpr};
use std::collections::{HashMap, HashSet};

/// Lowers a parsed [`surf::Program`] into an [`AstModule`] suitable for `.ahsr` encoding.
pub fn lower_to_binary_ast(program: &surf::Program, module_name: &str) -> AstModule {
    let mut globals: HashSet<String> = program.globals.iter().map(|g| g.name.clone()).collect();
    for v in &program.views {
        collect_view_globals(&v.body, &mut globals);
    }
    let mut fn_hashes: HashMap<String, NodeHash> = HashMap::new();
    let mut functions = Vec::with_capacity(program.functions.len());

    // Pre-seed with name hashes for forward/recursive calls, then refine sequentially.
    for f in &program.functions {
        fn_hashes.insert(f.name.clone(), NodeHash::from_blake3(f.name.as_bytes()));
    }

    for f in &program.functions {
        let fn_def = lower_fn(f, &globals, &fn_hashes);
        let h = fn_def.semantic_hash();
        fn_hashes.insert(f.name.clone(), h);
        functions.push(fn_def);
    }

    AstModule {
        name: module_name.to_string(),
        functions,
    }
}

/// Computes an aggregate semantic [`NodeHash`] for the entire [`surf::Program`].
pub fn program_semantic_hash(program: &surf::Program) -> NodeHash {
    let module = lower_to_binary_ast(program, "module");
    let mut buf = Vec::new();
    buf.extend_from_slice(b"ahsare.lang.Program.v1");

    buf.extend_from_slice(&(module.functions.len() as u64).to_le_bytes());
    for f in &module.functions {
        buf.extend_from_slice(f.semantic_hash().as_bytes());
    }

    buf.extend_from_slice(&(program.models.len() as u64).to_le_bytes());
    for m in &program.models {
        let model_dbg = format!("{m:?}");
        buf.extend_from_slice(&(model_dbg.len() as u64).to_le_bytes());
        buf.extend_from_slice(model_dbg.as_bytes());
    }

    buf.extend_from_slice(&(program.globals.len() as u64).to_le_bytes());
    for g in &program.globals {
        buf.push(u8::from(g.is_sync));
        buf.extend_from_slice(&(g.name.len() as u64).to_le_bytes());
        buf.extend_from_slice(g.name.as_bytes());
        let init_dbg = format!("{:?}", g.init);
        buf.extend_from_slice(&(init_dbg.len() as u64).to_le_bytes());
        buf.extend_from_slice(init_dbg.as_bytes());
    }

    buf.extend_from_slice(&(program.views.len() as u64).to_le_bytes());
    for v in &program.views {
        let view_dbg = format!("{v:?}");
        buf.extend_from_slice(&(view_dbg.len() as u64).to_le_bytes());
        buf.extend_from_slice(view_dbg.as_bytes());
    }

    buf.extend_from_slice(&(program.routes.len() as u64).to_le_bytes());
    for r in &program.routes {
        let route_dbg = format!("{r:?}");
        buf.extend_from_slice(&(route_dbg.len() as u64).to_le_bytes());
        buf.extend_from_slice(route_dbg.as_bytes());
    }

    if !program.top_stmts.is_empty() {
        buf.extend_from_slice(&(program.top_stmts.len() as u64).to_le_bytes());
        for s in &program.top_stmts {
            let stmt_dbg = format!("{s:?}");
            buf.extend_from_slice(&(stmt_dbg.len() as u64).to_le_bytes());
            buf.extend_from_slice(stmt_dbg.as_bytes());
        }
    }

    NodeHash::from_blake3(&buf)
}

fn lower_fn(
    f: &surf::FnDecl,
    globals: &HashSet<String>,
    fn_hashes: &HashMap<String, NodeHash>,
) -> FnDef {
    let params: Vec<Param> = f
        .params
        .iter()
        .map(|p| Param {
            name: p.name.clone(),
            ownership: Ownership::Own,
            ty: p
                .ty
                .as_ref()
                .map(lower_type_ann)
                .unwrap_or(TypeExpr::Int64),
        })
        .collect();

    let return_type = f
        .return_type
        .as_ref()
        .map(lower_type_ann)
        .unwrap_or(TypeExpr::Int64);

    let mut env: Vec<String> = f.params.iter().map(|p| p.name.clone()).collect();
    let body = lower_stmts(&f.body, &mut env, globals, fn_hashes);

    FnDef {
        name: f.name.clone(),
        params,
        return_type,
        capabilities: f.capabilities,
        body,
    }
}

fn lower_type_ann(ann: &surf::TypeAnn) -> TypeExpr {
    match ann {
        surf::TypeAnn::Int64 => TypeExpr::Int64,
        surf::TypeAnn::Float64 => TypeExpr::Float64,
        surf::TypeAnn::Bool => TypeExpr::Bool,
        surf::TypeAnn::Str => TypeExpr::Unit,
        surf::TypeAnn::Unit => TypeExpr::Unit,
        surf::TypeAnn::List | surf::TypeAnn::Map | surf::TypeAnn::Model(_) => TypeExpr::Unit,
        surf::TypeAnn::Qty(dim) => TypeExpr::Qty(Box::new(TypeExpr::Float64), *dim),
        surf::TypeAnn::Secret(inner) => TypeExpr::Secret(Box::new(lower_type_ann(inner))),
    }
}

fn lower_stmts(
    stmts: &[surf::Stmt],
    env: &mut Vec<String>,
    globals: &HashSet<String>,
    fn_hashes: &HashMap<String, NodeHash>,
) -> AstExpr {
    let saved_len = env.len();
    let mut lowered = Vec::with_capacity(stmts.len());

    for stmt in stmts {
        match stmt {
            surf::Stmt::Let {
                name, ty, value, ..
            } => {
                let val_expr = lower_expr(value, env, globals, fn_hashes);
                lowered.push(AstExpr::Let {
                    name: name.clone(),
                    ty: ty.as_ref().map(lower_type_ann),
                    value: Box::new(val_expr),
                });
                env.push(name.clone());
            }
            surf::Stmt::Assign { name, value, .. } => {
                let val_expr = lower_expr(value, env, globals, fn_hashes);
                if lookup_debruijn(env, name).is_some() {
                    lowered.push(AstExpr::Let {
                        name: name.clone(),
                        ty: None,
                        value: Box::new(val_expr),
                    });
                    env.push(name.clone());
                } else {
                    lowered.push(AstExpr::SyncWrite {
                        key: name.clone(),
                        value: Box::new(val_expr),
                    });
                }
            }
            surf::Stmt::CompoundAssign {
                name, op, value, ..
            } => {
                let rhs = lower_expr(value, env, globals, fn_hashes);
                let lhs = if let Some(idx) = lookup_debruijn(env, name) {
                    AstExpr::LocalVar {
                        name: name.clone(),
                        debruijn_idx: idx,
                    }
                } else {
                    AstExpr::SyncRead { key: name.clone() }
                };
                let ast_op = match op {
                    surf::CompoundOp::AddAssign => AstBinOp::Add,
                    surf::CompoundOp::SubAssign => AstBinOp::Sub,
                };
                let combined = AstExpr::BinOp {
                    op: ast_op,
                    left: Box::new(lhs),
                    right: Box::new(rhs),
                };
                if lookup_debruijn(env, name).is_some() {
                    lowered.push(AstExpr::Let {
                        name: name.clone(),
                        ty: None,
                        value: Box::new(combined),
                    });
                    env.push(name.clone());
                } else {
                    lowered.push(AstExpr::SyncWrite {
                        key: name.clone(),
                        value: Box::new(combined),
                    });
                }
            }
            surf::Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                let c = lower_expr(cond, env, globals, fn_hashes);
                let t = lower_stmts(then_body, env, globals, fn_hashes);
                let e = lower_stmts(else_body, env, globals, fn_hashes);
                lowered.push(AstExpr::If {
                    cond: Box::new(c),
                    then_branch: Box::new(t),
                    else_branch: Box::new(e),
                });
            }
            surf::Stmt::While { cond, body, .. } => {
                let c = lower_expr(cond, env, globals, fn_hashes);
                let b = lower_stmts(body, env, globals, fn_hashes);
                lowered.push(AstExpr::If {
                    cond: Box::new(c),
                    then_branch: Box::new(b),
                    else_branch: Box::new(AstExpr::Block(Vec::new())),
                });
            }
            surf::Stmt::For { var, iter, body, .. } => {
                let it = lower_expr(iter, env, globals, fn_hashes);
                let saved = env.len();
                env.push(var.clone());
                let b = lower_stmts(body, env, globals, fn_hashes);
                env.truncate(saved);
                lowered.push(AstExpr::Block(vec![it, b]));
            }
            surf::Stmt::IndexAssign {
                target,
                index,
                value,
                ..
            } => {
                let t = lower_expr(target, env, globals, fn_hashes);
                let i = lower_expr(index, env, globals, fn_hashes);
                let v = lower_expr(value, env, globals, fn_hashes);
                lowered.push(AstExpr::Block(vec![t, i, v]));
            }
            surf::Stmt::FieldAssign {
                target,
                field,
                value,
                ..
            } => {
                let t = lower_expr(target, env, globals, fn_hashes);
                let v = lower_expr(value, env, globals, fn_hashes);
                lowered.push(AstExpr::Block(vec![
                    t,
                    AstExpr::IntLit(field.len() as i64),
                    v,
                ]));
            }
            surf::Stmt::Return { value, .. } => {
                let inner = match value {
                    Some(expr) => lower_expr(expr, env, globals, fn_hashes),
                    None => AstExpr::Block(Vec::new()),
                };
                lowered.push(AstExpr::Return(Box::new(inner)));
            }
            surf::Stmt::Expr { expr, .. } => {
                lowered.push(lower_expr(expr, env, globals, fn_hashes));
            }
        }
    }

    env.truncate(saved_len);
    AstExpr::Block(lowered)
}

fn lower_expr(
    expr: &surf::Expr,
    env: &[String],
    globals: &HashSet<String>,
    fn_hashes: &HashMap<String, NodeHash>,
) -> AstExpr {
    match expr {
        surf::Expr::IntLit(n, _) => AstExpr::IntLit(*n),
        surf::Expr::FloatLit(f, _) => AstExpr::float(*f),
        surf::Expr::BoolLit(b, _) => AstExpr::BoolLit(*b),
        surf::Expr::StrLit(s, _) => AstExpr::IntLit(s.len() as i64),
        surf::Expr::StrInterp(parts, _) => {
            let mut items = Vec::new();
            for p in parts {
                if let surf::InterpPart::Expr(e) = p {
                    items.push(lower_expr(e, env, globals, fn_hashes));
                }
            }
            AstExpr::Block(items)
        }
        surf::Expr::UnitLit(_) => AstExpr::Block(Vec::new()),
        surf::Expr::QtyLit { raw, .. } => AstExpr::float(*raw),
        surf::Expr::Var(name, _) => {
            if let Some(idx) = lookup_debruijn(env, name) {
                AstExpr::LocalVar {
                    name: name.clone(),
                    debruijn_idx: idx,
                }
            } else if globals.contains(name) {
                AstExpr::SyncRead { key: name.clone() }
            } else {
                AstExpr::LocalVar {
                    name: name.clone(),
                    debruijn_idx: 0,
                }
            }
        }
        surf::Expr::Unary { op, expr, .. } => {
            let inner = lower_expr(expr, env, globals, fn_hashes);
            match op {
                surf::UnaryOp::Neg => AstExpr::BinOp {
                    op: AstBinOp::Sub,
                    left: Box::new(AstExpr::IntLit(0)),
                    right: Box::new(inner),
                },
                surf::UnaryOp::Not => AstExpr::If {
                    cond: Box::new(inner),
                    then_branch: Box::new(AstExpr::BoolLit(false)),
                    else_branch: Box::new(AstExpr::BoolLit(true)),
                },
            }
        }
        surf::Expr::Binary {
            op, left, right, ..
        } => {
            let l = lower_expr(left, env, globals, fn_hashes);
            let r = lower_expr(right, env, globals, fn_hashes);
            match op {
                surf::BinOp::Add => AstExpr::BinOp {
                    op: AstBinOp::Add,
                    left: Box::new(l),
                    right: Box::new(r),
                },
                surf::BinOp::Sub => AstExpr::BinOp {
                    op: AstBinOp::Sub,
                    left: Box::new(l),
                    right: Box::new(r),
                },
                surf::BinOp::Mul => AstExpr::BinOp {
                    op: AstBinOp::Mul,
                    left: Box::new(l),
                    right: Box::new(r),
                },
                surf::BinOp::Div => AstExpr::BinOp {
                    op: AstBinOp::Div,
                    left: Box::new(l),
                    right: Box::new(r),
                },
                surf::BinOp::Rem => {
                    let q = AstExpr::BinOp {
                        op: AstBinOp::Div,
                        left: Box::new(l.clone()),
                        right: Box::new(r.clone()),
                    };
                    let prod = AstExpr::BinOp {
                        op: AstBinOp::Mul,
                        left: Box::new(q),
                        right: Box::new(r),
                    };
                    AstExpr::BinOp {
                        op: AstBinOp::Sub,
                        left: Box::new(l),
                        right: Box::new(prod),
                    }
                }
                surf::BinOp::Eq => AstExpr::BinOp {
                    op: AstBinOp::Eq,
                    left: Box::new(l),
                    right: Box::new(r),
                },
                surf::BinOp::Ne => AstExpr::If {
                    cond: Box::new(AstExpr::BinOp {
                        op: AstBinOp::Eq,
                        left: Box::new(l),
                        right: Box::new(r),
                    }),
                    then_branch: Box::new(AstExpr::BoolLit(false)),
                    else_branch: Box::new(AstExpr::BoolLit(true)),
                },
                surf::BinOp::Lt => AstExpr::BinOp {
                    op: AstBinOp::Lt,
                    left: Box::new(l),
                    right: Box::new(r),
                },
                surf::BinOp::Le => AstExpr::BinOp {
                    op: AstBinOp::Or,
                    left: Box::new(AstExpr::BinOp {
                        op: AstBinOp::Lt,
                        left: Box::new(l.clone()),
                        right: Box::new(r.clone()),
                    }),
                    right: Box::new(AstExpr::BinOp {
                        op: AstBinOp::Eq,
                        left: Box::new(l),
                        right: Box::new(r),
                    }),
                },
                surf::BinOp::Gt => AstExpr::BinOp {
                    op: AstBinOp::Gt,
                    left: Box::new(l),
                    right: Box::new(r),
                },
                surf::BinOp::Ge => AstExpr::BinOp {
                    op: AstBinOp::Or,
                    left: Box::new(AstExpr::BinOp {
                        op: AstBinOp::Gt,
                        left: Box::new(l.clone()),
                        right: Box::new(r.clone()),
                    }),
                    right: Box::new(AstExpr::BinOp {
                        op: AstBinOp::Eq,
                        left: Box::new(l),
                        right: Box::new(r),
                    }),
                },
                surf::BinOp::And => AstExpr::BinOp {
                    op: AstBinOp::And,
                    left: Box::new(l),
                    right: Box::new(r),
                },
                surf::BinOp::Or => AstExpr::BinOp {
                    op: AstBinOp::Or,
                    left: Box::new(l),
                    right: Box::new(r),
                },
            }
        }
        surf::Expr::Call { name, args, .. } => {
            let target_hash = fn_hashes
                .get(name)
                .copied()
                .unwrap_or_else(|| NodeHash::from_blake3(name.as_bytes()));
            let lowered_args = args
                .iter()
                .map(|a| lower_expr(a, env, globals, fn_hashes))
                .collect();
            AstExpr::Call {
                target_hash,
                args: lowered_args,
            }
        }
        surf::Expr::Secret { expr, .. } => {
            AstExpr::SecretWrap(Box::new(lower_expr(expr, env, globals, fn_hashes)))
        }
        surf::Expr::Print { args, .. } => {
            if args.len() == 1 {
                AstExpr::Log(Box::new(lower_expr(&args[0], env, globals, fn_hashes)))
            } else {
                AstExpr::Block(
                    args.iter()
                        .map(|a| AstExpr::Log(Box::new(lower_expr(a, env, globals, fn_hashes))))
                        .collect(),
                )
            }
        }
        surf::Expr::ListLit(items, _) => AstExpr::Block(
            items
                .iter()
                .map(|item| lower_expr(item, env, globals, fn_hashes))
                .collect(),
        ),
        surf::Expr::MapLit(entries, _) => {
            let mut items = Vec::with_capacity(entries.len() * 2);
            for (k, v) in entries {
                items.push(lower_expr(k, env, globals, fn_hashes));
                items.push(lower_expr(v, env, globals, fn_hashes));
            }
            AstExpr::Block(items)
        }
        surf::Expr::Range { start, end, .. } => AstExpr::Block(vec![
            lower_expr(start, env, globals, fn_hashes),
            lower_expr(end, env, globals, fn_hashes),
        ]),
        surf::Expr::Index { target, index, .. } => AstExpr::Block(vec![
            lower_expr(target, env, globals, fn_hashes),
            lower_expr(index, env, globals, fn_hashes),
        ]),
        surf::Expr::FieldAccess { target, field, .. } => AstExpr::Block(vec![
            lower_expr(target, env, globals, fn_hashes),
            AstExpr::IntLit(field.len() as i64),
        ]),
        surf::Expr::MethodCall {
            target,
            method,
            args,
            ..
        } => {
            let mut lowered_args = Vec::with_capacity(args.len() + 1);
            lowered_args.push(lower_expr(target, env, globals, fn_hashes));
            for a in args {
                lowered_args.push(lower_expr(a, env, globals, fn_hashes));
            }
            AstExpr::Call {
                target_hash: NodeHash::from_blake3(method.as_bytes()),
                args: lowered_args,
            }
        }
        surf::Expr::ModelInit { name, fields, .. } => {
            let lowered_args = fields
                .iter()
                .map(|(_, v)| lower_expr(v, env, globals, fn_hashes))
                .collect();
            AstExpr::Call {
                target_hash: NodeHash::from_blake3(name.as_bytes()),
                args: lowered_args,
            }
        }
    }
}

fn collect_view_globals(stmts: &[surf::UiStmt], globals: &mut HashSet<String>) {
    for stmt in stmts {
        match stmt {
            surf::UiStmt::Stmt(surf::Stmt::Assign { name, .. }) => {
                globals.insert(name.clone());
            }
            surf::UiStmt::Container { children, .. } => {
                collect_view_globals(children, globals);
            }
            surf::UiStmt::If {
                then_body,
                else_body,
                ..
            } => {
                collect_view_globals(then_body, globals);
                collect_view_globals(else_body, globals);
            }
            _ => {}
        }
    }
}

fn lookup_debruijn(env: &[String], name: &str) -> Option<u32> {
    env.iter()
        .rev()
        .position(|n| n == name)
        .map(|pos| pos as u32)
}
