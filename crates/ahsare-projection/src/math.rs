//! Mathematical & dimensional notation projections for Ahsare AST functions.

use ahsare_ast::{BinOp, DimVec, Expr, FnDef, TypeExpr};
use std::fmt::Write;

/// Projects an Ahsare [`FnDef`] into clean mathematical & dimensional notation.
pub fn project_math_formula(func: &FnDef) -> String {
    let mut out = String::new();

    let params: Vec<String> = func
        .params
        .iter()
        .map(|p| {
            let ty = format_math_type(&p.ty);
            format!("{} : {}", p.name, ty)
        })
        .collect();

    let ret_ty = format_math_type(&func.return_type);
    let _ = writeln!(out, "{}({}) -> {}", func.name, params.join(", "), ret_ty);

    let mut env: Vec<String> = func.params.iter().rev().map(|p| p.name.clone()).collect();

    match &func.body {
        Expr::Block(exprs) => {
            render_math_block(exprs, 1, &mut env, &mut out);
        }
        other => {
            let rendered = render_math_expr(other, 1, &mut env);
            out.push_str("    ");
            out.push_str(&rendered);
            out.push('\n');
        }
    }

    out
}

fn format_math_type(ty: &TypeExpr) -> String {
    match ty {
        TypeExpr::Int64 => "ℤ".to_string(),
        TypeExpr::Float64 => "ℝ".to_string(),
        TypeExpr::Bool => "𝔹".to_string(),
        TypeExpr::Unit => "()".to_string(),
        TypeExpr::Qubit => "|ψ⟩".to_string(),
        TypeExpr::Qty(inner, dims) => {
            format!("qty<{}, {}>", format_math_type(inner), format_math_dim_vec(*dims))
        }
        TypeExpr::Secret(inner) => {
            format!("secret({})", format_math_type(inner))
        }
        TypeExpr::Result(ok_ty, err_name) => {
            format!("Result<{}, {err_name}>", format_math_type(ok_ty))
        }
    }
}

fn format_math_dim_vec(dims: DimVec) -> String {
    const UNIT_SYMBOLS: [&str; 7] = ["m", "kg", "s", "A", "K", "USD", "B"];
    let mut parts = Vec::new();
    for (exp, sym) in dims.0.iter().zip(UNIT_SYMBOLS) {
        match *exp {
            0 => {}
            1 => parts.push(sym.to_string()),
            -1 => {
                let superscript_minus_one = match sym {
                    "s" => "s⁻¹",
                    "m" => "m⁻¹",
                    "kg" => "kg⁻¹",
                    "A" => "A⁻¹",
                    "K" => "K⁻¹",
                    "USD" => "USD⁻¹",
                    "B" => "B⁻¹",
                    _ => &format!("{sym}⁻¹"),
                };
                parts.push(superscript_minus_one.to_string());
            }
            n if n < 0 => {
                let abs_n = -n;
                let sup = match abs_n {
                    2 => "⁻²",
                    3 => "⁻³",
                    _ => &format!("⁻{abs_n}"),
                };
                parts.push(format!("{sym}{sup}"));
            }
            n => {
                let sup = match n {
                    2 => "²",
                    3 => "³",
                    4 => "⁴",
                    _ => &format!("^{n}"),
                };
                parts.push(format!("{sym}{sup}"));
            }
        }
    }
    if parts.is_empty() {
        "scalar".to_string()
    } else {
        parts.join(" · ")
    }
}

fn bin_op_math_str(op: BinOp) -> &'static str {
    match op {
        BinOp::Add => "+",
        BinOp::Sub => "-",
        BinOp::Mul => "·",
        BinOp::Div => "÷",
        BinOp::Eq => "=",
        BinOp::Lt => "<",
        BinOp::Gt => ">",
        BinOp::And => "∧",
        BinOp::Or => "∨",
    }
}

fn render_math_block(
    exprs: &[Expr],
    indent: usize,
    env: &mut Vec<String>,
    out: &mut String,
) {
    let saved_len = env.len();
    for expr in exprs {
        let rendered = render_math_expr(expr, indent, env);
        for _ in 0..indent {
            out.push_str("    ");
        }
        out.push_str(&rendered);
        out.push('\n');
    }
    env.truncate(saved_len);
}

fn render_math_expr(expr: &Expr, indent: usize, env: &mut Vec<String>) -> String {
    match expr {
        Expr::IntLit(v) => v.to_string(),
        Expr::FloatLit(bits) => format!("{:?}", f64::from_bits(*bits)),
        Expr::BoolLit(b) => if *b { "true".to_string() } else { "false".to_string() },
        Expr::LocalVar { name, debruijn_idx } => {
            crate::clean::resolve_var_name(env, name, *debruijn_idx)
        }
        Expr::Let { name, ty, value } => {
            let val_str = render_math_expr(value, indent, env);
            env.push(name.clone());
            match ty {
                Some(t) => format!("tanım {name} : {} = {val_str};", format_math_type(t)),
                None => format!("tanım {name} = {val_str};"),
            }
        }
        Expr::BinOp { op, left, right } => {
            let lhs = render_math_bin_operand(left, indent, env);
            let rhs = render_math_bin_operand(right, indent, env);
            format!("{} {} {}", lhs, bin_op_math_str(*op), rhs)
        }
        Expr::If {
            cond,
            then_branch,
            else_branch,
        } => {
            let cond_str = render_math_expr(cond, indent, env);
            let then_str = render_math_branch_single(then_branch, indent, env);
            let else_str = render_math_branch_single(else_branch, indent, env);
            format!("{{ {then_str}, if {cond_str}; else, {else_str} }}")
        }
        Expr::Call { target_hash, args } => {
            let short = &target_hash.to_hex()[..8];
            let rendered_args: Vec<String> = args
                .iter()
                .map(|a| render_math_expr(a, indent, env))
                .collect();
            format!("call#{short}({})", rendered_args.join(", "))
        }
        Expr::SecretWrap(inner) => {
            format!("secret({})", render_math_expr(inner, indent, env))
        }
        Expr::CtEq(lhs, rhs) => {
            format!(
                "ct_eq({}, {})",
                render_math_expr(lhs, indent, env),
                render_math_expr(rhs, indent, env)
            )
        }
        Expr::Log(inner) => {
            format!("log({})", render_math_expr(inner, indent, env))
        }
        Expr::QubitNew => "|ψ⟩_new()".to_string(),
        Expr::QubitMeasure(inner) => {
            format!("measure({})", render_math_expr(inner, indent, env))
        }
        Expr::SyncRead { key } => {
            format!("sync_read({key:?})")
        }
        Expr::SyncWrite { key, value } => {
            format!("sync_write({key:?}, {})", render_math_expr(value, indent, env))
        }
        Expr::Return(inner) => {
            format!("döndür {};", render_math_expr(inner, indent, env))
        }
        Expr::Block(exprs) => {
            let mut buf = String::from("{\n");
            render_math_block(exprs, indent + 1, env, &mut buf);
            for _ in 0..indent {
                buf.push_str("    ");
            }
            buf.push('}');
            buf
        }
    }
}

fn render_math_branch_single(expr: &Expr, indent: usize, env: &mut Vec<String>) -> String {
    match expr {
        Expr::Return(inner) => render_math_expr(inner, indent, env),
        Expr::Block(exprs) if exprs.len() == 1 => render_math_branch_single(&exprs[0], indent, env),
        other => render_math_expr(other, indent, env),
    }
}

fn render_math_bin_operand(expr: &Expr, indent: usize, env: &mut Vec<String>) -> String {
    let rendered = render_math_expr(expr, indent, env);
    if matches!(expr, Expr::BinOp { .. }) {
        format!("({rendered})")
    } else {
        rendered
    }
}
