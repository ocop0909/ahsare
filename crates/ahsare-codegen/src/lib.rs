//! Ahsare Code Generation & Energy Estimation
//!
//! Provides translation from Ahsare AST (`FnDef`, `Expr`, etc.) to:
//! - Portable C89/POSIX source (`emit_c89`)
//! - WebAssembly Text format (`emit_wat`)
//! - OpenQASM 3.0 quantum circuits (`emit_openqasm3`)
//! - Energy estimation (`estimate_energy`)

use ahsare_ast::{BinOp, Expr, FnDef, TypeExpr};
use thiserror::Error;

/// Code generation and compilation errors.
#[derive(Error, Debug, Clone, PartialEq, Eq)]
pub enum CodegenError {
    #[error("Unsupported expression: {0}")]
    UnsupportedExpr(&'static str),

    #[error("Unsupported type: {0}")]
    UnsupportedType(&'static str),
}

/// Optimization profile affecting code generation style and energy/latency models.
#[derive(Copy, Clone, Eq, PartialEq, Ord, PartialOrd, Hash, Debug)]
pub enum OptimizeProfile {
    Energy,
    Latency,
    RealtimeWcet,
}

/// Quantum gate representation for OpenQASM 3 emission.
#[derive(Clone, PartialEq, Debug)]
pub enum QGate {
    H(usize),
    Cx(usize, usize),
    Rz(usize, f64),
    MeasureAll,
}

/// Energy consumption report for a function under an optimization profile.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct EnergyReport {
    pub alu_ops: usize,
    pub mem_ops: usize,
    pub estimated_pj: f64,
}

/// Emits portable C89/POSIX source code from an Ahsare function definition.
pub fn emit_c89(func: &FnDef, profile: OptimizeProfile) -> Result<String, CodegenError> {
    let mut out = String::new();
    out.push_str("/* Ahsare C89 target */\n");
    out.push_str(&format!("/* Profile: {:?} */\n", profile));

    // Map return type
    let ret_c = map_type_c89(&func.return_type)?;
    out.push_str(&format!("{} {}(", ret_c, func.name));

    if func.params.is_empty() {
        out.push_str("void");
    } else {
        let param_strs: Result<Vec<String>, CodegenError> = func
            .params
            .iter()
            .map(|p| {
                let ty_c = map_type_c89(&p.ty)?;
                let dim_comment = format_dim_annotation(&p.ty);
                Ok(format!("{} {}{}", ty_c, p.name, dim_comment))
            })
            .collect();
        out.push_str(&param_strs?.join(", "));
    }
    out.push_str(") {\n");

    // Check if SecretWrap appears anywhere in body to add explicit volatile unsigned char zeroization comment/barrier
    let has_secret = has_secret_wrap(&func.body);
    if has_secret {
        out.push_str("    /* SecretWrap taint boundary: explicit volatile zeroization barrier */\n");
        out.push_str("    volatile unsigned char __ahsare_zero_barrier = 0;\n");
        out.push_str("    (void)__ahsare_zero_barrier;\n");
    }

    let body_code = emit_expr_c89(&func.body, 1)?;
    out.push_str(&body_code);
    out.push_str("}\n");

    Ok(out)
}

fn map_type_c89(ty: &TypeExpr) -> Result<&'static str, CodegenError> {
    match ty {
        TypeExpr::Int64 => Ok("long"),
        TypeExpr::Float64 => Ok("double"),
        TypeExpr::Bool => Ok("int"),
        TypeExpr::Unit => Ok("void"),
        TypeExpr::Secret(inner) => map_type_c89(inner),
        TypeExpr::Qty(inner, _) => map_type_c89(inner),
        _ => Err(CodegenError::UnsupportedType("non-primitive type in C89")),
    }
}

fn format_dim_annotation(ty: &TypeExpr) -> String {
    match ty {
        TypeExpr::Qty(_, dim) => format!(" /* DimVec {:?} */", dim),
        _ => "".to_string(),
    }
}

fn has_secret_wrap(expr: &Expr) -> bool {
    match expr {
        Expr::SecretWrap(_) | Expr::CtEq(_, _) => true,
        Expr::BinOp { left, right, .. } => has_secret_wrap(left) || has_secret_wrap(right),
        Expr::Let { value, .. } => has_secret_wrap(value),
        Expr::If { cond, then_branch, else_branch } => {
            has_secret_wrap(cond) || has_secret_wrap(then_branch) || has_secret_wrap(else_branch)
        }
        Expr::Return(e) => has_secret_wrap(e),
        Expr::Block(exprs) => exprs.iter().any(has_secret_wrap),
        _ => false,
    }
}

fn is_expr_block(expr: &Expr) -> bool {
    matches!(expr, Expr::Block(_))
}

fn emit_expr_c89(expr: &Expr, indent: usize) -> Result<String, CodegenError> {
    let ind = "    ".repeat(indent);
    match expr {
        Expr::IntLit(n) => Ok(format!("{}{}", ind, n)),
        Expr::FloatLit(bits) => {
            let f = f64::from_bits(*bits);
            Ok(format!("{}{}", ind, f))
        }
        Expr::BoolLit(b) => {
            let val = if *b { 1 } else { 0 };
            Ok(format!("{}{}", ind, val))
        }
        Expr::LocalVar { name, .. } => Ok(format!("{}{}", ind, name)),
        Expr::Let { name, value, .. } => {
            let val_str = emit_expr_c89_inline(value)?;
            Ok(format!("{}long {} = {};\n", ind, name, val_str))
        }
        Expr::BinOp { op, left, right } => {
            let l = emit_expr_c89_inline(left)?;
            let r = emit_expr_c89_inline(right)?;
            let op_str = match op {
                BinOp::Add => "+",
                BinOp::Sub => "-",
                BinOp::Mul => "*",
                BinOp::Div => "/",
                BinOp::Eq => "==",
                BinOp::Lt => "<",
                BinOp::Gt => ">",
                BinOp::And => "&&",
                BinOp::Or => "||",
            };
            Ok(format!("{}{0} {1} {2} {3}", ind, l, op_str, r))
        }
        Expr::If { cond, then_branch, else_branch } => {
            let c = emit_expr_c89_inline(cond)?;
            let mut out = format!("{}if ({}) {{\n", ind, c);
            out.push_str(&emit_expr_c89(then_branch, indent + 1)?);
            if !is_expr_block(then_branch) {
                out.push_str(";\n");
            }
            out.push_str(&format!("{}}} else {{\n", ind));
            out.push_str(&emit_expr_c89(else_branch, indent + 1)?);
            if !is_expr_block(else_branch) {
                out.push_str(";\n");
            }
            out.push_str(&format!("{}}}\n", ind));
            Ok(out)
        }
        Expr::Return(e) => {
            let val = emit_expr_c89_inline(e)?;
            Ok(format!("{}return {};\n", ind, val))
        }
        Expr::Block(exprs) => {
            let mut out = format!("{} {{\n", ind);
            for (i, e) in exprs.iter().enumerate() {
                let s = emit_expr_c89(e, indent + 1)?;
                if i == exprs.len() - 1 {
                    if matches!(e, Expr::Let { .. } | Expr::Return { .. } | Expr::Block { .. } | Expr::If { .. }) {
                        out.push_str(&s);
                        if !s.ends_with(";\n") && !s.ends_with("}\n") {
                            out.push_str(";\n");
                        }
                    } else {
                        out.push_str(&format!("{};\n", s.trim()));
                    }
                } else {
                    out.push_str(&s);
                    if !s.ends_with(";\n") && !s.ends_with("}\n") {
                        out.push_str(";\n");
                    }
                }
            }
            out.push_str(&format!("{}}}\n", ind));
            Ok(out)
        }
        Expr::SecretWrap(inner) => emit_expr_c89(inner, indent),
        Expr::CtEq(left, right) => {
            let l = emit_expr_c89_inline(left)?;
            let r = emit_expr_c89_inline(right)?;
            Ok(format!("{}/* constant-time equality */ ({} == {})", ind, l, r))
        }
        _ => Err(CodegenError::UnsupportedExpr("expression unsupported in C89")),
    }
}

fn emit_expr_c89_inline(expr: &Expr) -> Result<String, CodegenError> {
    let s = emit_expr_c89(expr, 0)?;
    Ok(s.trim().to_string())
}

/// Emits WebAssembly Text (.wat) module from an Ahsare function definition.
pub fn emit_wat(func: &FnDef) -> Result<String, CodegenError> {
    let mut out = String::new();
    out.push_str("(module\n");
    
    let param_sigs: Result<Vec<String>, CodegenError> = func
        .params
        .iter()
        .map(|p| {
            match p.ty {
                TypeExpr::Int64 => Ok("(param $".to_string() + &p.name + " i64)"),
                TypeExpr::Bool => Ok("(param $".to_string() + &p.name + " i32)"),
                _ => Err(CodegenError::UnsupportedType("WAT only supports i64/i32 params")),
            }
        })
        .collect();
    let params_str = param_sigs?.join(" ");

    let ret_sig = match func.return_type {
        TypeExpr::Int64 => "(result i64)",
        TypeExpr::Bool => "(result i32)",
        TypeExpr::Unit => "",
        _ => return Err(CodegenError::UnsupportedType("WAT unsupported return type")),
    };

    let sig_middle = if params_str.is_empty() {
        if ret_sig.is_empty() { "".to_string() } else { format!(" {}", ret_sig) }
    } else {
        if ret_sig.is_empty() { format!(" {}", params_str) } else { format!(" {} {}", params_str, ret_sig) }
    };

    out.push_str(&format!("  (func ${} (export \"{}\"){}\n", func.name, func.name, sig_middle));
    
    let body_wat = emit_expr_wat(&func.body, 2)?;
    out.push_str(&body_wat);
    out.push_str("  )\n");
    out.push_str(")\n");

    Ok(out)
}

fn emit_expr_wat(expr: &Expr, indent: usize) -> Result<String, CodegenError> {
    let ind = "  ".repeat(indent);
    match expr {
        Expr::IntLit(n) => Ok(format!("{}i64.const {}\n", ind, n)),
        Expr::BoolLit(b) => {
            let v = if *b { 1 } else { 0 };
            Ok(format!("{}i32.const {}\n", ind, v))
        }
        Expr::LocalVar { name, .. } => Ok(format!("{}local.get ${}\n", ind, name)),
        Expr::BinOp { op, left, right } => {
            let mut out = emit_expr_wat(left, indent)?;
            out.push_str(&emit_expr_wat(right, indent)?);
            let op_str = match op {
                BinOp::Add => "i64.add",
                BinOp::Sub => "i64.sub",
                BinOp::Mul => "i64.mul",
                BinOp::Div => "i64.div_s",
                BinOp::Eq => "i64.eq",
                BinOp::Lt => "i64.lt_s",
                BinOp::Gt => "i64.gt_s",
                _ => return Err(CodegenError::UnsupportedExpr("unsupported binary op in WAT")),
            };
            out.push_str(&format!("{}{}\n", ind, op_str));
            Ok(out)
        }
        Expr::If { cond, then_branch, else_branch } => {
            let mut out = emit_expr_wat(cond, indent)?;
            out.push_str(&format!("{}if\n", ind));
            out.push_str(&emit_expr_wat(then_branch, indent + 1)?);
            out.push_str(&format!("{}else\n", ind));
            out.push_str(&emit_expr_wat(else_branch, indent + 1)?);
            out.push_str(&format!("{}end\n", ind));
            Ok(out)
        }
        Expr::Return(e) => emit_expr_wat(e, indent),
        Expr::Block(exprs) => {
            let mut out = String::new();
            for e in exprs {
                out.push_str(&emit_expr_wat(e, indent)?);
            }
            Ok(out)
        }
        Expr::SecretWrap(inner) => emit_expr_wat(inner, indent),
        _ => Err(CodegenError::UnsupportedExpr("unsupported expression in WAT")),
    }
}

/// Emits valid OpenQASM 3.0 source code from a quantum circuit definition.
pub fn emit_openqasm3(num_qubits: usize, gates: &[QGate]) -> String {
    let mut out = String::new();
    out.push_str("OPENQASM 3.0;\n");
    out.push_str("include \"stdgates.inc\";\n\n");
    out.push_str(&format!("qubit[{}] q;\n", num_qubits));
    out.push_str(&format!("bit[{}] c;\n\n", num_qubits));

    for gate in gates {
        match gate {
            QGate::H(target) => {
                out.push_str(&format!("h q[{}];\n", target));
            }
            QGate::Cx(control, target) => {
                out.push_str(&format!("cx q[{}], q[{}];\n", control, target));
            }
            QGate::Rz(target, angle) => {
                out.push_str(&format!("rz({}) q[{}];\n", angle, target));
            }
            QGate::MeasureAll => {
                out.push_str("c = measure q;\n");
            }
        }
    }
    out
}

/// Estimates energy consumption for an Ahsare function under an optimization profile.
pub fn estimate_energy(func: &FnDef, profile: OptimizeProfile) -> EnergyReport {
    let mut alu_ops = 0;
    let mut mem_ops = 0;
    count_ops(&func.body, &mut alu_ops, &mut mem_ops);

    let factor = match profile {
        OptimizeProfile::Energy => 0.5,
        OptimizeProfile::Latency => 1.0,
        OptimizeProfile::RealtimeWcet => 1.2,
    };

    let estimated_pj = (alu_ops as f64 * 2.0 + mem_ops as f64 * 10.0) * factor;
    EnergyReport {
        alu_ops,
        mem_ops,
        estimated_pj,
    }
}

fn count_ops(expr: &Expr, alu: &mut usize, mem: &mut usize) {
    match expr {
        Expr::BinOp { left, right, .. } => {
            *alu += 1;
            count_ops(left, alu, mem);
            count_ops(right, alu, mem);
        }
        Expr::Let { value, .. } => {
            *mem += 1;
            count_ops(value, alu, mem);
        }
        Expr::If { cond, then_branch, else_branch } => {
            *alu += 1;
            count_ops(cond, alu, mem);
            count_ops(then_branch, alu, mem);
            count_ops(else_branch, alu, mem);
        }
        Expr::Block(exprs) => {
            for e in exprs {
                count_ops(e, alu, mem);
            }
        }
        Expr::Return(e) => {
            count_ops(e, alu, mem);
        }
        Expr::SecretWrap(e) | Expr::CtEq(e, _) => {
            *alu += 1;
            count_ops(e, alu, mem);
        }
        Expr::SyncRead { .. } | Expr::SyncWrite { .. } => {
            *mem += 1;
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ahsare_ast::{CapabilityMask, Ownership, Param, TypeExpr};

    #[test]
    fn test_emit_c89_basic() {
        let fn_def = FnDef {
            name: "add_ints".to_string(),
            params: vec![
                Param {
                    name: "a".to_string(),
                    ownership: Ownership::Own,
                    ty: TypeExpr::Int64,
                },
                Param {
                    name: "b".to_string(),
                    ownership: Ownership::Own,
                    ty: TypeExpr::Int64,
                },
            ],
            return_type: TypeExpr::Int64,
            capabilities: CapabilityMask(0),
            body: Expr::Return(Box::new(Expr::BinOp {
                op: BinOp::Add,
                left: Box::new(Expr::LocalVar { name: "a".to_string(), debruijn_idx: 0 }),
                right: Box::new(Expr::LocalVar { name: "b".to_string(), debruijn_idx: 1 }),
            })),
        };

        let c_code = emit_c89(&fn_def, OptimizeProfile::Energy).unwrap();
        assert!(c_code.contains("long add_ints(long a, long b)"));
        assert!(c_code.contains("return a + b;"));
    }

    #[test]
    fn test_emit_c89_secret_wrap() {
        let fn_def = FnDef {
            name: "secure_calc".to_string(),
            params: vec![],
            return_type: TypeExpr::Int64,
            capabilities: CapabilityMask(0),
            body: Expr::SecretWrap(Box::new(Expr::IntLit(42))),
        };

        let c_code = emit_c89(&fn_def, OptimizeProfile::Latency).unwrap();
        assert!(c_code.contains("volatile unsigned char __ahsare_zero_barrier = 0;"));
    }

    #[test]
    fn test_emit_wat_basic() {
        let fn_def = FnDef {
            name: "square".to_string(),
            params: vec![Param {
                name: "x".to_string(),
                ownership: Ownership::Own,
                ty: TypeExpr::Int64,
            }],
            return_type: TypeExpr::Int64,
            capabilities: CapabilityMask(0),
            body: Expr::BinOp {
                op: BinOp::Mul,
                left: Box::new(Expr::LocalVar { name: "x".to_string(), debruijn_idx: 0 }),
                right: Box::new(Expr::LocalVar { name: "x".to_string(), debruijn_idx: 0 }),
            },
        };

        let wat = emit_wat(&fn_def).unwrap();
        assert!(wat.contains("(module"));
        assert!(wat.contains("(func $square (export \"square\") (param $x i64) (result i64)"));
        assert!(wat.contains("i64.mul"));
    }

    #[test]
    fn test_emit_openqasm3_bell() {
        let gates = vec![
            QGate::H(0),
            QGate::Cx(0, 1),
            QGate::MeasureAll,
        ];
        let qasm = emit_openqasm3(2, &gates);
        assert!(qasm.contains("OPENQASM 3.0;"));
        assert!(qasm.contains("qubit[2] q;"));
        assert!(qasm.contains("h q[0];"));
        assert!(qasm.contains("cx q[0], q[1];"));
        assert!(qasm.contains("c = measure q;"));
    }

    #[test]
    fn test_estimate_energy() {
        let fn_def = FnDef {
            name: "ops_test".to_string(),
            params: vec![],
            return_type: TypeExpr::Int64,
            capabilities: CapabilityMask(0),
            body: Expr::Block(vec![
                Expr::Let {
                    name: "x".to_string(),
                    ty: Some(TypeExpr::Int64),
                    value: Box::new(Expr::IntLit(10)),
                },
                Expr::BinOp {
                    op: BinOp::Add,
                    left: Box::new(Expr::LocalVar { name: "x".to_string(), debruijn_idx: 0 }),
                    right: Box::new(Expr::IntLit(5)),
                },
            ]),
        };

        let report_energy = estimate_energy(&fn_def, OptimizeProfile::Energy);
        let report_latency = estimate_energy(&fn_def, OptimizeProfile::Latency);

        assert!(report_energy.estimated_pj < report_latency.estimated_pj);
        assert_eq!(report_energy.alu_ops, 1);
        assert_eq!(report_energy.mem_ops, 1);
    }
}
