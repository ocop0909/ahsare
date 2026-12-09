//! LLVM IR (`.ll`) emission for Ahsare functions.

use crate::MlirError;
use ahsare_ast::{BinOp, Expr, FnDef, TypeExpr};
use std::collections::HashSet;

#[derive(Copy, Clone, Eq, PartialEq, Debug)]
enum LlvmTy {
    I64,
    I1,
    Void,
}

impl LlvmTy {
    fn as_str(self) -> &'static str {
        match self {
            LlvmTy::I64 => "i64",
            LlvmTy::I1 => "i1",
            LlvmTy::Void => "void",
        }
    }
}

#[derive(Clone, Debug)]
struct LlvmVal {
    ty: LlvmTy,
    repr: String,
}

impl LlvmVal {
    fn void() -> Self {
        Self {
            ty: LlvmTy::Void,
            repr: String::new(),
        }
    }
}

/// Emits valid LLVM IR (`.ll`) defining the given Ahsare function.
///
/// Supports `i64` arithmetic (`add`, `sub`, `mul`, `sdiv`), comparisons
/// (`icmp eq`, `icmp slt`, `icmp sgt`), `If` (`br i1 ..., label %then, label %else`),
/// `LocalVar`, `Let`, `Return`, and `Block`.
pub fn emit_llvm_ir(func: &FnDef) -> Result<String, MlirError> {
    let ret_ty = map_llvm_type(&func.return_type)?;
    let mut used_names = HashSet::new();
    let mut param_sigs = Vec::with_capacity(func.params.len());
    let mut bindings = Vec::with_capacity(func.params.len());

    for (idx, param) in func.params.iter().enumerate() {
        let ty = map_llvm_type(&param.ty)?;
        if ty == LlvmTy::Void {
            return Err(MlirError::UnsupportedExpr("void parameter in LLVM IR"));
        }
        let ssa_name = alloc_unique_name(&param.name, idx, &mut used_names);
        let repr = format!("%{ssa_name}");
        param_sigs.push(format!("{} {repr}", ty.as_str()));
        bindings.push((param.name.clone(), LlvmVal { ty, repr }));
    }

    let fn_sym = sanitize_llvm_ident(&func.name);
    let mut out = String::new();
    out.push_str("; Ahsare LLVM IR\n");
    out.push_str(&format!(
        "define {} @{fn_sym}({}) {{\n",
        ret_ty.as_str(),
        param_sigs.join(", ")
    ));
    out.push_str("entry:\n");

    let mut builder = LlvmBuilder {
        temp_counter: 0,
        label_counter: 0,
        current_block: "entry".to_string(),
        terminated: false,
        bindings,
        ret_ty,
        out: String::new(),
    };

    let body_val = builder.emit_expr(&func.body)?;
    if !builder.terminated {
        builder.emit_ret(&body_val)?;
    }

    out.push_str(&builder.out);
    out.push_str("}\n");
    Ok(out)
}

struct LlvmBuilder {
    temp_counter: usize,
    label_counter: usize,
    current_block: String,
    terminated: bool,
    bindings: Vec<(String, LlvmVal)>,
    ret_ty: LlvmTy,
    out: String,
}

impl LlvmBuilder {
    fn next_temp(&mut self) -> String {
        let id = self.temp_counter;
        self.temp_counter += 1;
        format!("%t{id}")
    }

    fn next_label(&mut self, prefix: &str) -> String {
        let id = self.label_counter;
        self.label_counter += 1;
        format!("{prefix}_{id}")
    }

    fn start_block(&mut self, label: &str) {
        self.out.push_str(&format!("{label}:\n"));
        self.current_block = label.to_string();
        self.terminated = false;
    }

    fn coerce(&mut self, val: LlvmVal, target: LlvmTy) -> Result<LlvmVal, MlirError> {
        if val.ty == target {
            return Ok(val);
        }
        match (val.ty, target) {
            (LlvmTy::I1, LlvmTy::I64) => {
                let tmp = self.next_temp();
                self.out
                    .push_str(&format!("  {tmp} = zext i1 {} to i64\n", val.repr));
                Ok(LlvmVal {
                    ty: LlvmTy::I64,
                    repr: tmp,
                })
            }
            (LlvmTy::I64, LlvmTy::I1) => {
                let tmp = self.next_temp();
                self.out
                    .push_str(&format!("  {tmp} = icmp ne i64 {}, 0\n", val.repr));
                Ok(LlvmVal {
                    ty: LlvmTy::I1,
                    repr: tmp,
                })
            }
            _ => Err(MlirError::UnsupportedExpr(
                "incompatible LLVM IR type conversion",
            )),
        }
    }

    fn emit_ret(&mut self, val: &LlvmVal) -> Result<(), MlirError> {
        if self.ret_ty == LlvmTy::Void {
            self.out.push_str("  ret void\n");
        } else {
            let coerced = self.coerce(val.clone(), self.ret_ty)?;
            self.out
                .push_str(&format!("  ret {} {}\n", self.ret_ty.as_str(), coerced.repr));
        }
        self.terminated = true;
        Ok(())
    }

    fn lookup_var(&self, name: &str, debruijn_idx: u32) -> Result<LlvmVal, MlirError> {
        if let Some((_, val)) = self.bindings.iter().rev().find(|(n, _)| n == name) {
            return Ok(val.clone());
        }
        if let Some(pos) = self.bindings.len().checked_sub(1 + debruijn_idx as usize) {
            return Ok(self.bindings[pos].1.clone());
        }
        Err(MlirError::UnsupportedExpr(
            "unbound local variable in LLVM IR emission",
        ))
    }

    fn emit_expr(&mut self, expr: &Expr) -> Result<LlvmVal, MlirError> {
        match expr {
            Expr::IntLit(n) => Ok(LlvmVal {
                ty: LlvmTy::I64,
                repr: n.to_string(),
            }),
            Expr::BoolLit(b) => Ok(LlvmVal {
                ty: LlvmTy::I1,
                repr: if *b { "true" } else { "false" }.to_string(),
            }),
            Expr::FloatLit(_) => Err(MlirError::UnsupportedExpr("float literal in i64 LLVM IR")),
            Expr::LocalVar { name, debruijn_idx } => self.lookup_var(name, *debruijn_idx),
            Expr::Let { name, ty, value } => {
                let mut val = self.emit_expr(value)?;
                if let Some(expected_ty) = ty {
                    let mapped = map_llvm_type(expected_ty)?;
                    if mapped != LlvmTy::Void {
                        val = self.coerce(val, mapped)?;
                    }
                }
                self.bindings.push((name.clone(), val.clone()));
                Ok(val)
            }
            Expr::BinOp { op, left, right } => self.emit_binop(*op, left, right),
            Expr::If {
                cond,
                then_branch,
                else_branch,
            } => self.emit_if(cond, then_branch, else_branch),
            Expr::Return(inner) => {
                let val = self.emit_expr(inner)?;
                if !self.terminated {
                    self.emit_ret(&val)?;
                }
                Ok(val)
            }
            Expr::Block(exprs) => {
                let saved_len = self.bindings.len();
                let mut last = LlvmVal::void();
                for e in exprs {
                    if self.terminated {
                        break;
                    }
                    last = self.emit_expr(e)?;
                }
                self.bindings.truncate(saved_len);
                Ok(last)
            }
            Expr::SecretWrap(inner) => {
                self.out.push_str("  ; secret_wrap\n");
                self.emit_expr(inner)
            }
            Expr::CtEq(lhs, rhs) => {
                self.out.push_str("  ; constant-time ct_eq\n");
                self.emit_binop(BinOp::Eq, lhs, rhs)
            }
            Expr::Call { .. }
            | Expr::Log(_)
            | Expr::QubitNew
            | Expr::QubitMeasure(_)
            | Expr::SyncRead { .. }
            | Expr::SyncWrite { .. } => {
                Err(MlirError::UnsupportedExpr("unsupported expression in LLVM IR"))
            }
        }
    }

    fn emit_binop(&mut self, op: BinOp, left: &Expr, right: &Expr) -> Result<LlvmVal, MlirError> {
        let l_raw = self.emit_expr(left)?;
        let r_raw = self.emit_expr(right)?;

        match op {
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div => {
                let l = self.coerce(l_raw, LlvmTy::I64)?;
                let r = self.coerce(r_raw, LlvmTy::I64)?;
                let inst = match op {
                    BinOp::Add => "add",
                    BinOp::Sub => "sub",
                    BinOp::Mul => "mul",
                    BinOp::Div => "sdiv",
                    _ => unreachable!(),
                };
                let tmp = self.next_temp();
                self.out
                    .push_str(&format!("  {tmp} = {inst} i64 {}, {}\n", l.repr, r.repr));
                Ok(LlvmVal {
                    ty: LlvmTy::I64,
                    repr: tmp,
                })
            }
            BinOp::Eq | BinOp::Lt | BinOp::Gt => {
                let (cmp_ty, l, r) = if l_raw.ty == LlvmTy::I1 && r_raw.ty == LlvmTy::I1 && op == BinOp::Eq {
                    (LlvmTy::I1, l_raw, r_raw)
                } else {
                    (
                        LlvmTy::I64,
                        self.coerce(l_raw, LlvmTy::I64)?,
                        self.coerce(r_raw, LlvmTy::I64)?,
                    )
                };
                let pred = match op {
                    BinOp::Eq => "eq",
                    BinOp::Lt => "slt",
                    BinOp::Gt => "sgt",
                    _ => unreachable!(),
                };
                let tmp = self.next_temp();
                self.out.push_str(&format!(
                    "  {tmp} = icmp {pred} {} {}, {}\n",
                    cmp_ty.as_str(),
                    l.repr,
                    r.repr
                ));
                Ok(LlvmVal {
                    ty: LlvmTy::I1,
                    repr: tmp,
                })
            }
            BinOp::And | BinOp::Or => {
                let l = self.coerce(l_raw, LlvmTy::I1)?;
                let r = self.coerce(r_raw, LlvmTy::I1)?;
                let inst = if op == BinOp::And { "and" } else { "or" };
                let tmp = self.next_temp();
                self.out
                    .push_str(&format!("  {tmp} = {inst} i1 {}, {}\n", l.repr, r.repr));
                Ok(LlvmVal {
                    ty: LlvmTy::I1,
                    repr: tmp,
                })
            }
        }
    }

    fn emit_if(
        &mut self,
        cond: &Expr,
        then_branch: &Expr,
        else_branch: &Expr,
    ) -> Result<LlvmVal, MlirError> {
        let cond_raw = self.emit_expr(cond)?;
        if self.terminated {
            return Ok(LlvmVal::void());
        }
        let cond_i1 = self.coerce(cond_raw, LlvmTy::I1)?;

        let then_lbl = self.next_label("then");
        let else_lbl = self.next_label("else");
        let merge_lbl = self.next_label("merge");

        self.out.push_str(&format!(
            "  br i1 {}, label %{then_lbl}, label %{else_lbl}\n",
            cond_i1.repr
        ));

        let saved_out = std::mem::take(&mut self.out);

        // Emit `then` branch into a temporary buffer so we can unify types before `br`.
        self.start_block(&then_lbl);
        let then_val = self.emit_expr(then_branch)?;
        let then_term = self.terminated;
        let then_end_blk = self.current_block.clone();
        let mut then_buf = std::mem::take(&mut self.out);

        // Emit `else` branch into a temporary buffer.
        self.start_block(&else_lbl);
        let else_val = self.emit_expr(else_branch)?;
        let else_term = self.terminated;
        let else_end_blk = self.current_block.clone();
        let mut else_buf = std::mem::take(&mut self.out);

        self.out = saved_out;

        // If both branches return/terminate, no merge block is reachable.
        if then_term && else_term {
            self.out.push_str(&then_buf);
            self.out.push_str(&else_buf);
            self.terminated = true;
            return Ok(LlvmVal::void());
        }

        // Unify branch values if both reach the merge block and differ in width.
        let mut unified_then = then_val.clone();
        let mut unified_else = else_val.clone();
        if !then_term && !else_term && then_val.ty != else_val.ty {
            let target = match (then_val.ty, else_val.ty) {
                (LlvmTy::I64, LlvmTy::I1) | (LlvmTy::I1, LlvmTy::I64) => LlvmTy::I64,
                _ => {
                    return Err(MlirError::UnsupportedExpr(
                        "incompatible branch types in LLVM IR If",
                    ))
                }
            };
            if unified_then.ty != target {
                let prev_out = std::mem::replace(&mut self.out, then_buf);
                unified_then = self.coerce(unified_then, target)?;
                then_buf = std::mem::replace(&mut self.out, prev_out);
            }
            if unified_else.ty != target {
                let prev_out = std::mem::replace(&mut self.out, else_buf);
                unified_else = self.coerce(unified_else, target)?;
                else_buf = std::mem::replace(&mut self.out, prev_out);
            }
        }

        self.out.push_str(&then_buf);
        if !then_term {
            self.out.push_str(&format!("  br label %{merge_lbl}\n"));
        }

        self.out.push_str(&else_buf);
        if !else_term {
            self.out.push_str(&format!("  br label %{merge_lbl}\n"));
        }

        self.start_block(&merge_lbl);
        match (then_term, else_term) {
            (false, true) => Ok(unified_then),
            (true, false) => Ok(unified_else),
            (false, false) => {
                if unified_then.ty == LlvmTy::Void {
                    Ok(LlvmVal::void())
                } else {
                    let phi = self.next_temp();
                    let ty_str = unified_then.ty.as_str();
                    self.out.push_str(&format!(
                        "  {phi} = phi {ty_str} [ {}, %{then_end_blk} ], [ {}, %{else_end_blk} ]\n",
                        unified_then.repr, unified_else.repr
                    ));
                    Ok(LlvmVal {
                        ty: unified_then.ty,
                        repr: phi,
                    })
                }
            }
            (true, true) => unreachable!(),
        }
    }
}

fn map_llvm_type(ty: &TypeExpr) -> Result<LlvmTy, MlirError> {
    match ty {
        TypeExpr::Int64 => Ok(LlvmTy::I64),
        TypeExpr::Bool => Ok(LlvmTy::I1),
        TypeExpr::Unit => Ok(LlvmTy::Void),
        TypeExpr::Secret(inner) | TypeExpr::Qty(inner, _) => map_llvm_type(inner),
        _ => Err(MlirError::UnsupportedExpr("unsupported type in LLVM IR")),
    }
}

fn sanitize_llvm_ident(s: &str) -> String {
    let cleaned: String = s
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' })
        .collect();
    if cleaned.is_empty() {
        "fn".to_string()
    } else {
        cleaned
    }
}

fn alloc_unique_name(raw: &str, idx: usize, used: &mut HashSet<String>) -> String {
    let base = sanitize_llvm_ident(raw);
    // Avoid colliding with generated temporary names `%t0`, `%t1`, ...
    let candidate = if base.starts_with('t') && base[1..].chars().all(|c| c.is_ascii_digit()) {
        format!("p_{idx}_{base}")
    } else {
        base
    };
    if used.insert(candidate.clone()) {
        candidate
    } else {
        let fallback = format!("p_{idx}_{candidate}");
        used.insert(fallback.clone());
        fallback
    }
}
