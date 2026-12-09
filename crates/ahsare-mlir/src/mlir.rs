//! Multi-dialect MLIR emission (`ahsare.core`, `ahsare.secret`, `ahsare.tensor`, `ahsare.quantum`).

use ahsare_ast::{BinOp, CapabilityMask, Expr, FnDef, TypeExpr};

/// Emits structured MLIR module text covering `ahsare.core`, `ahsare.secret`
/// (when `SecretWrap`/`CtEq` or `TypeExpr::Secret` is present), `ahsare.tensor`
/// (tensor dialect declarations/ops), and `ahsare.quantum` (when `QubitNew`/
/// `QubitMeasure`, `TypeExpr::Qubit`, or `CapabilityMask::QUANTUM` is present).
pub fn emit_mlir_dialects(func: &FnDef) -> String {
    let flags = inspect_dialects(func);

    let mut dialects = vec!["\"ahsare.core\"", "\"ahsare.tensor\""];
    if flags.has_secret {
        dialects.push("\"ahsare.secret\"");
    }
    if flags.has_quantum {
        dialects.push("\"ahsare.quantum\"");
    }

    let mut out = String::new();
    out.push_str(&format!(
        "module attributes {{\n  ahsare.dialects = [{}],\n  ahsare.capabilities = \"{}\"\n}} {{\n",
        dialects.join(", "),
        func.capabilities
    ));

    out.push_str(
        "  // ahsare.tensor dialect ops: ahsare.tensor.matmul, ahsare.tensor.relu, ahsare.tensor.mse_grad\n",
    );

    let mut param_sigs = Vec::with_capacity(func.params.len());
    let mut bb0_args = Vec::with_capacity(func.params.len());
    let mut bindings: Vec<(String, String, String)> = Vec::with_capacity(func.params.len());

    for (idx, param) in func.params.iter().enumerate() {
        let ssa = format!("%arg{idx}");
        let ty = mlir_type(&param.ty);
        param_sigs.push(format!(
            "{ssa}: {ty} {{ahsare.name = \"{}\", ahsare.ownership = \"{:?}\"}}",
            escape_mlir_str(&param.name),
            param.ownership
        ));
        bb0_args.push(format!("{ssa}: {ty}"));
        bindings.push((param.name.clone(), ssa, ty));
    }

    let ret_ty = mlir_type(&func.return_type);
    let sem_hash = func.semantic_hash().to_hex();

    out.push_str(&format!(
        "  ahsare.core.func @{}({}) -> {} attributes {{ahsare.capabilities = \"{}\", ahsare.semantic_hash = \"{}\"}} {{\n",
        sanitize_mlir_sym(&func.name),
        param_sigs.join(", "),
        ret_ty,
        func.capabilities,
        sem_hash
    ));

    out.push_str(&format!("  ^bb0({}):\n", bb0_args.join(", ")));

    let mut emitter = MlirBodyEmitter {
        counter: 0,
        bindings,
        out: String::new(),
        terminated: false,
    };
    let (res_ssa, res_ty) = emitter.emit_expr(&func.body, 2);
    out.push_str(&emitter.out);

    if !emitter.terminated {
        if matches!(func.return_type, TypeExpr::Unit) {
            out.push_str("    ahsare.core.return\n");
        } else {
            out.push_str(&format!("    ahsare.core.return {res_ssa} : {res_ty}\n"));
        }
    }

    out.push_str("  }\n");
    out.push_str("}\n");
    out
}

struct DialectFlags {
    has_secret: bool,
    has_quantum: bool,
}

fn inspect_dialects(func: &FnDef) -> DialectFlags {
    let mut has_secret = contains_secret_type(&func.return_type)
        || func.params.iter().any(|p| contains_secret_type(&p.ty))
        || func.capabilities.contains(CapabilityMask::ENCLAVE);

    let mut has_quantum = contains_qubit_type(&func.return_type)
        || func.params.iter().any(|p| contains_qubit_type(&p.ty))
        || func.capabilities.contains(CapabilityMask::QUANTUM);

    scan_expr_dialects(&func.body, &mut has_secret, &mut has_quantum);
    DialectFlags {
        has_secret,
        has_quantum,
    }
}

fn contains_secret_type(ty: &TypeExpr) -> bool {
    match ty {
        TypeExpr::Secret(_) => true,
        TypeExpr::Qty(inner, _) | TypeExpr::Result(inner, _) => contains_secret_type(inner),
        _ => false,
    }
}

fn contains_qubit_type(ty: &TypeExpr) -> bool {
    match ty {
        TypeExpr::Qubit => true,
        TypeExpr::Qty(inner, _)
        | TypeExpr::Secret(inner)
        | TypeExpr::Result(inner, _) => contains_qubit_type(inner),
        _ => false,
    }
}

fn scan_expr_dialects(expr: &Expr, has_secret: &mut bool, has_quantum: &mut bool) {
    match expr {
        Expr::SecretWrap(inner) => {
            *has_secret = true;
            scan_expr_dialects(inner, has_secret, has_quantum);
        }
        Expr::CtEq(lhs, rhs) => {
            *has_secret = true;
            scan_expr_dialects(lhs, has_secret, has_quantum);
            scan_expr_dialects(rhs, has_secret, has_quantum);
        }
        Expr::QubitNew => {
            *has_quantum = true;
        }
        Expr::QubitMeasure(inner) => {
            *has_quantum = true;
            scan_expr_dialects(inner, has_secret, has_quantum);
        }
        Expr::Let { ty, value, .. } => {
            if let Some(t) = ty {
                if contains_secret_type(t) {
                    *has_secret = true;
                }
                if contains_qubit_type(t) {
                    *has_quantum = true;
                }
            }
            scan_expr_dialects(value, has_secret, has_quantum);
        }
        Expr::BinOp { left, right, .. } => {
            scan_expr_dialects(left, has_secret, has_quantum);
            scan_expr_dialects(right, has_secret, has_quantum);
        }
        Expr::If {
            cond,
            then_branch,
            else_branch,
        } => {
            scan_expr_dialects(cond, has_secret, has_quantum);
            scan_expr_dialects(then_branch, has_secret, has_quantum);
            scan_expr_dialects(else_branch, has_secret, has_quantum);
        }
        Expr::Call { args, .. } => {
            for arg in args {
                scan_expr_dialects(arg, has_secret, has_quantum);
            }
        }
        Expr::Log(inner) | Expr::Return(inner) | Expr::SyncWrite { value: inner, .. } => {
            scan_expr_dialects(inner, has_secret, has_quantum);
        }
        Expr::Block(exprs) => {
            for e in exprs {
                scan_expr_dialects(e, has_secret, has_quantum);
            }
        }
        Expr::IntLit(_)
        | Expr::FloatLit(_)
        | Expr::BoolLit(_)
        | Expr::LocalVar { .. }
        | Expr::SyncRead { .. } => {}
    }
}

struct MlirBodyEmitter {
    counter: usize,
    bindings: Vec<(String, String, String)>,
    out: String,
    terminated: bool,
}

impl MlirBodyEmitter {
    fn next_ssa(&mut self) -> String {
        let id = self.counter;
        self.counter += 1;
        format!("%v{id}")
    }

    fn lookup_var(&self, name: &str, debruijn_idx: u32) -> (String, String) {
        if let Some((_, ssa, ty)) = self.bindings.iter().rev().find(|(n, _, _)| n == name) {
            return (ssa.clone(), ty.clone());
        }
        if let Some(pos) = self.bindings.len().checked_sub(1 + debruijn_idx as usize) {
            let (_, ssa, ty) = &self.bindings[pos];
            return (ssa.clone(), ty.clone());
        }
        (format!("%{}", sanitize_mlir_sym(name)), "i64".to_string())
    }

    fn emit_expr(&mut self, expr: &Expr, indent: usize) -> (String, String) {
        let ind = "  ".repeat(indent);
        match expr {
            Expr::IntLit(n) => {
                let ssa = self.next_ssa();
                self.out
                    .push_str(&format!("{ind}{ssa} = ahsare.core.constant {n} : i64\n"));
                (ssa, "i64".to_string())
            }
            Expr::FloatLit(bits) => {
                let ssa = self.next_ssa();
                let val = f64::from_bits(*bits);
                self.out
                    .push_str(&format!("{ind}{ssa} = ahsare.core.constant {val:?} : f64\n"));
                (ssa, "f64".to_string())
            }
            Expr::BoolLit(b) => {
                let ssa = self.next_ssa();
                self.out
                    .push_str(&format!("{ind}{ssa} = ahsare.core.constant {b} : i1\n"));
                (ssa, "i1".to_string())
            }
            Expr::LocalVar { name, debruijn_idx } => self.lookup_var(name, *debruijn_idx),
            Expr::Let { name, ty, value } => {
                let (val_ssa, val_ty) = self.emit_expr(value, indent);
                let bound_ty = ty.as_ref().map(mlir_type).unwrap_or(val_ty);
                let ssa = self.next_ssa();
                self.out.push_str(&format!(
                    "{ind}{ssa} = ahsare.core.let {val_ssa} {{ahsare.name = \"{}\"}} : {bound_ty}\n",
                    escape_mlir_str(name)
                ));
                self.bindings
                    .push((name.clone(), ssa.clone(), bound_ty.clone()));
                (ssa, bound_ty)
            }
            Expr::BinOp { op, left, right } => {
                let (l_ssa, l_ty) = self.emit_expr(left, indent);
                let (r_ssa, _r_ty) = self.emit_expr(right, indent);
                let ssa = self.next_ssa();
                let (op_name, res_ty) = match op {
                    BinOp::Add => ("ahsare.core.add", l_ty.clone()),
                    BinOp::Sub => ("ahsare.core.sub", l_ty.clone()),
                    BinOp::Mul => ("ahsare.core.mul", l_ty.clone()),
                    BinOp::Div => ("ahsare.core.div", l_ty.clone()),
                    BinOp::Eq => ("ahsare.core.cmp_eq", "i1".to_string()),
                    BinOp::Lt => ("ahsare.core.cmp_slt", "i1".to_string()),
                    BinOp::Gt => ("ahsare.core.cmp_sgt", "i1".to_string()),
                    BinOp::And => ("ahsare.core.and", "i1".to_string()),
                    BinOp::Or => ("ahsare.core.or", "i1".to_string()),
                };
                self.out.push_str(&format!(
                    "{ind}{ssa} = {op_name} {l_ssa}, {r_ssa} : ({l_ty}, {l_ty}) -> {res_ty}\n"
                ));
                (ssa, res_ty)
            }
            Expr::If {
                cond,
                then_branch,
                else_branch,
            } => {
                let (cond_ssa, _) = self.emit_expr(cond, indent);
                let res_ssa = self.next_ssa();
                let saved_out = std::mem::take(&mut self.out);
                let saved_term = self.terminated;

                self.terminated = false;
                let (then_ssa, then_ty) = self.emit_expr(then_branch, indent + 1);
                let then_term = self.terminated;
                let then_body = std::mem::take(&mut self.out);

                self.terminated = false;
                let (else_ssa, _else_ty) = self.emit_expr(else_branch, indent + 1);
                let else_term = self.terminated;
                let else_body = std::mem::take(&mut self.out);

                self.out = saved_out;
                self.terminated = saved_term && then_term && else_term;

                self.out.push_str(&format!(
                    "{ind}{res_ssa} = ahsare.core.if {cond_ssa} -> ({then_ty}) {{\n"
                ));
                self.out.push_str(&then_body);
                if !then_term {
                    self.out
                        .push_str(&format!("{ind}  ahsare.core.yield {then_ssa} : {then_ty}\n"));
                }
                self.out.push_str(&format!("{ind}}} else {{\n"));
                self.out.push_str(&else_body);
                if !else_term {
                    self.out
                        .push_str(&format!("{ind}  ahsare.core.yield {else_ssa} : {then_ty}\n"));
                }
                self.out.push_str(&format!("{ind}}}\n"));
                (res_ssa, then_ty)
            }
            Expr::Call { target_hash, args } => {
                let mut arg_ssas = Vec::with_capacity(args.len());
                let mut arg_tys = Vec::with_capacity(args.len());
                for arg in args {
                    let (a_ssa, a_ty) = self.emit_expr(arg, indent);
                    arg_ssas.push(a_ssa);
                    arg_tys.push(a_ty);
                }
                let ssa = self.next_ssa();
                let short_hash = &target_hash.to_hex()[..12];
                self.out.push_str(&format!(
                    "{ind}{ssa} = ahsare.core.call @fn_{short_hash}({}) : ({}) -> i64\n",
                    arg_ssas.join(", "),
                    arg_tys.join(", ")
                ));
                (ssa, "i64".to_string())
            }
            Expr::SecretWrap(inner) => {
                let (val_ssa, val_ty) = self.emit_expr(inner, indent);
                let ssa = self.next_ssa();
                let sec_ty = format!("!ahsare.secret<{val_ty}>");
                self.out.push_str(&format!(
                    "{ind}{ssa} = ahsare.secret.wrap {val_ssa} : ({val_ty}) -> {sec_ty}\n"
                ));
                (ssa, sec_ty)
            }
            Expr::CtEq(lhs, rhs) => {
                let (l_ssa, l_ty) = self.emit_expr(lhs, indent);
                let (r_ssa, r_ty) = self.emit_expr(rhs, indent);
                let ssa = self.next_ssa();
                self.out.push_str(&format!(
                    "{ind}{ssa} = ahsare.secret.ct_eq {l_ssa}, {r_ssa} : ({l_ty}, {r_ty}) -> i1\n"
                ));
                (ssa, "i1".to_string())
            }
            Expr::Log(inner) => {
                let (val_ssa, val_ty) = self.emit_expr(inner, indent);
                self.out
                    .push_str(&format!("{ind}ahsare.core.log {val_ssa} : {val_ty}\n"));
                ("%unit".to_string(), "none".to_string())
            }
            Expr::QubitNew => {
                let ssa = self.next_ssa();
                self.out.push_str(&format!(
                    "{ind}{ssa} = ahsare.quantum.alloc : !ahsare.quantum.qubit\n"
                ));
                (ssa, "!ahsare.quantum.qubit".to_string())
            }
            Expr::QubitMeasure(qubit) => {
                let (q_ssa, q_ty) = self.emit_expr(qubit, indent);
                let ssa = self.next_ssa();
                self.out.push_str(&format!(
                    "{ind}{ssa} = ahsare.quantum.measure {q_ssa} : ({q_ty}) -> i1\n"
                ));
                (ssa, "i1".to_string())
            }
            Expr::SyncRead { key } => {
                let ssa = self.next_ssa();
                self.out.push_str(&format!(
                    "{ind}{ssa} = ahsare.core.sync_read {{key = \"{}\"}} : i64\n",
                    escape_mlir_str(key)
                ));
                (ssa, "i64".to_string())
            }
            Expr::SyncWrite { key, value } => {
                let (val_ssa, val_ty) = self.emit_expr(value, indent);
                self.out.push_str(&format!(
                    "{ind}ahsare.core.sync_write {val_ssa} {{key = \"{}\"}} : {val_ty}\n",
                    escape_mlir_str(key)
                ));
                ("%unit".to_string(), "none".to_string())
            }
            Expr::Return(inner) => {
                let (val_ssa, val_ty) = self.emit_expr(inner, indent);
                self.out
                    .push_str(&format!("{ind}ahsare.core.return {val_ssa} : {val_ty}\n"));
                self.terminated = true;
                (val_ssa, val_ty)
            }
            Expr::Block(exprs) => {
                let saved_len = self.bindings.len();
                let mut last = ("%unit".to_string(), "none".to_string());
                for e in exprs {
                    if self.terminated {
                        break;
                    }
                    last = self.emit_expr(e, indent);
                }
                self.bindings.truncate(saved_len);
                last
            }
        }
    }
}

fn mlir_type(ty: &TypeExpr) -> String {
    match ty {
        TypeExpr::Int64 => "i64".to_string(),
        TypeExpr::Float64 => "f64".to_string(),
        TypeExpr::Bool => "i1".to_string(),
        TypeExpr::Unit => "none".to_string(),
        TypeExpr::Qubit => "!ahsare.quantum.qubit".to_string(),
        TypeExpr::Qty(inner, dim) => format!("!ahsare.qty<{}, {:?}>", mlir_type(inner), dim.0),
        TypeExpr::Secret(inner) => format!("!ahsare.secret<{}>", mlir_type(inner)),
        TypeExpr::Result(ok_ty, err_name) => {
            format!(
                "!ahsare.result<{}, \"{}\">",
                mlir_type(ok_ty),
                escape_mlir_str(err_name)
            )
        }
    }
}

fn sanitize_mlir_sym(s: &str) -> String {
    let sanitized: String = s
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' })
        .collect();
    if sanitized.is_empty() {
        "anon".to_string()
    } else {
        sanitized
    }
}

fn escape_mlir_str(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}
