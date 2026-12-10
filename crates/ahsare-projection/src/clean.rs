//! Clean English and Turkish source-code projections for Ahsare functions.

use ahsare_ast::{BinOp, DimVec, Expr, FnDef, Ownership, TypeExpr};
use std::fmt::Write;

/// Target natural language for projected Ahsare syntax.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug)]
pub enum Lang {
    /// English keywords (`fn`, `let`, `if`, `else`, `return`, `uses`, `secret<...>`, `qty<...>`).
    En,
    /// Turkish keywords (`işlev`, `tanım`, `eğer`, `değilse`, `döndür`, `yetki`, `gizli<...>`, `birim<...>`).
    Tr,
}

/// Projects an Ahsare [`FnDef`] into clean, indented source code in the requested [`Lang`].
pub fn project_clean_code(func: &FnDef, lang: Lang) -> String {
    let mut out = String::new();
    let fn_kw = match lang {
        Lang::En => "fn",
        Lang::Tr => "işlev",
    };

    let params: Vec<String> = func
        .params
        .iter()
        .map(|p| {
            let own = format_ownership(p.ownership, lang);
            let ty = format_type(&p.ty, lang);
            if own.is_empty() {
                format!("{}: {ty}", p.name)
            } else {
                format!("{own} {}: {ty}", p.name)
            }
        })
        .collect();

    let ret_ty = format_type(&func.return_type, lang);
    let caps = if func.capabilities.is_pure() {
        String::new()
    } else {
        let cap_kw = match lang {
            Lang::En => "uses",
            Lang::Tr => "yetki",
        };
        format!(" {cap_kw} {}", func.capabilities)
    };

    let _ = writeln!(
        out,
        "{fn_kw} {}({}) -> {ret_ty}{caps} {{",
        func.name,
        params.join(", ")
    );

    // Push parameter names in reverse order so param[0] sits at De Bruijn index 0.
    let mut env: Vec<String> = func.params.iter().rev().map(|p| p.name.clone()).collect();

    match &func.body {
        Expr::Block(exprs) => {
            render_block_items(exprs, lang, 1, &mut env, &mut out);
        }
        other => {
            let rendered = render_expr(other, lang, 1, &mut env);
            push_indent(&mut out, 1);
            out.push_str(&rendered);
            out.push('\n');
        }
    }

    out.push('}');
    out
}

fn format_ownership(ownership: Ownership, lang: Lang) -> &'static str {
    match (ownership, lang) {
        (Ownership::Own, _) => "",
        (Ownership::Ref, Lang::En) => "ref",
        (Ownership::RefMut, Lang::En) => "ref mut",
        (Ownership::Shared, Lang::En) => "shared",
        (Ownership::Ref, Lang::Tr) => "başvuru",
        (Ownership::RefMut, Lang::Tr) => "değişir başvuru",
        (Ownership::Shared, Lang::Tr) => "paylaşımlı",
    }
}

pub(crate) fn format_type(ty: &TypeExpr, lang: Lang) -> String {
    match ty {
        TypeExpr::Int64 => "i64".to_string(),
        TypeExpr::Float64 => "f64".to_string(),
        TypeExpr::Bool => "bool".to_string(),
        TypeExpr::Unit => "()".to_string(),
        TypeExpr::Qubit => match lang {
            Lang::En => "qubit".to_string(),
            Lang::Tr => "kübit".to_string(),
        },
        TypeExpr::Qty(inner, dims) => {
            let kw = match lang {
                Lang::En => "qty",
                Lang::Tr => "birim",
            };
            format!("{kw}<{}, {}>", format_type(inner, lang), format_dim_vec(*dims, lang))
        }
        TypeExpr::Secret(inner) => {
            let kw = match lang {
                Lang::En => "secret",
                Lang::Tr => "gizli",
            };
            format!("{kw}<{}>", format_type(inner, lang))
        }
        TypeExpr::Result(ok_ty, err_name) => {
            let kw = match lang {
                Lang::En => "Result",
                Lang::Tr => "Sonuç",
            };
            format!("{kw}<{}, {err_name}>", format_type(ok_ty, lang))
        }
    }
}

fn format_dim_vec(dims: DimVec, lang: Lang) -> String {
    const UNIT_SYMBOLS: [&str; 7] = ["m", "kg", "s", "A", "K", "USD", "B"];
    let mut parts = Vec::new();
    for (exp, sym) in dims.0.iter().zip(UNIT_SYMBOLS) {
        match *exp {
            0 => {}
            1 => parts.push(sym.to_string()),
            n => parts.push(format!("{sym}^{n}")),
        }
    }
    if parts.is_empty() {
        match lang {
            Lang::En => "scalar".to_string(),
            Lang::Tr => "skaler".to_string(),
        }
    } else {
        parts.join("*")
    }
}

pub(crate) fn bin_op_str(op: BinOp) -> &'static str {
    match op {
        BinOp::Add => "+",
        BinOp::Sub => "-",
        BinOp::Mul => "*",
        BinOp::Div => "/",
        BinOp::Eq => "==",
        BinOp::Lt => "<",
        BinOp::Gt => ">",
        BinOp::And => "&&",
        BinOp::Or => "||",
    }
}

fn push_indent(out: &mut String, indent: usize) {
    for _ in 0..indent {
        out.push_str("    ");
    }
}

pub(crate) fn resolve_var_name(env: &[String], fallback: &str, debruijn_idx: u32) -> String {
    let idx = debruijn_idx as usize;
    if let Some(bound) = env.len().checked_sub(1 + idx).and_then(|pos| env.get(pos)) {
        if !bound.is_empty() {
            return bound.clone();
        }
    }
    if fallback.is_empty() {
        format!("_{debruijn_idx}")
    } else {
        fallback.to_string()
    }
}

fn render_block_items(
    exprs: &[Expr],
    lang: Lang,
    indent: usize,
    env: &mut Vec<String>,
    out: &mut String,
) {
    let saved_len = env.len();
    for expr in exprs {
        let rendered = render_expr(expr, lang, indent, env);
        push_indent(out, indent);
        out.push_str(&rendered);
        out.push('\n');
    }
    env.truncate(saved_len);
}

fn render_branch_body(
    expr: &Expr,
    lang: Lang,
    indent: usize,
    env: &mut Vec<String>,
    out: &mut String,
) {
    let saved_len = env.len();
    match expr {
        Expr::Block(exprs) => render_block_items(exprs, lang, indent, env, out),
        other => {
            let rendered = render_expr(other, lang, indent, env);
            push_indent(out, indent);
            out.push_str(&rendered);
            out.push('\n');
        }
    }
    env.truncate(saved_len);
}

fn render_expr(expr: &Expr, lang: Lang, indent: usize, env: &mut Vec<String>) -> String {
    match expr {
        Expr::IntLit(v) => v.to_string(),
        Expr::FloatLit(bits) => format!("{:?}", f64::from_bits(*bits)),
        Expr::BoolLit(b) => match (b, lang) {
            (true, Lang::En) => "true".to_string(),
            (false, Lang::En) => "false".to_string(),
            (true, Lang::Tr) => "doğru".to_string(),
            (false, Lang::Tr) => "yanlış".to_string(),
        },
        Expr::LocalVar { name, debruijn_idx } => resolve_var_name(env, name, *debruijn_idx),
        Expr::Let { name, ty, value } => {
            let val_str = render_expr(value, lang, indent, env);
            let let_kw = match lang {
                Lang::En => "let",
                Lang::Tr => "tanım",
            };
            env.push(name.clone());
            match ty {
                Some(t) => format!("{let_kw} {name}: {} = {val_str};", format_type(t, lang)),
                None => format!("{let_kw} {name} = {val_str};"),
            }
        }
        Expr::BinOp { op, left, right } => {
            let lhs = render_bin_operand(left, lang, indent, env);
            let rhs = render_bin_operand(right, lang, indent, env);
            format!("{lhs} {} {rhs}", bin_op_str(*op))
        }
        Expr::If {
            cond,
            then_branch,
            else_branch,
        } => {
            let cond_str = render_expr(cond, lang, indent, env);
            let (if_kw, else_kw) = match lang {
                Lang::En => ("if", "else"),
                Lang::Tr => ("eğer", "değilse"),
            };
            let mut buf = String::new();
            let _ = writeln!(buf, "{if_kw} {cond_str} {{");
            render_branch_body(then_branch, lang, indent + 1, env, &mut buf);
            push_indent(&mut buf, indent);
            let _ = writeln!(buf, "}} {else_kw} {{");
            render_branch_body(else_branch, lang, indent + 1, env, &mut buf);
            push_indent(&mut buf, indent);
            buf.push('}');
            buf
        }
        Expr::Call { target_hash, args } => {
            let kw = match lang {
                Lang::En => "call",
                Lang::Tr => "çağrı",
            };
            let short = &target_hash.to_hex()[..8];
            let rendered_args: Vec<String> = args
                .iter()
                .map(|a| render_expr(a, lang, indent, env))
                .collect();
            format!("{kw}#{short}({})", rendered_args.join(", "))
        }
        Expr::SecretWrap(inner) => {
            let kw = match lang {
                Lang::En => "secret",
                Lang::Tr => "gizli",
            };
            format!("{kw}({})", render_expr(inner, lang, indent, env))
        }
        Expr::CtEq(lhs, rhs) => {
            let kw = match lang {
                Lang::En => "ct_eq",
                Lang::Tr => "sz_eşit",
            };
            format!(
                "{kw}({}, {})",
                render_expr(lhs, lang, indent, env),
                render_expr(rhs, lang, indent, env)
            )
        }
        Expr::Log(inner) => {
            let kw = match lang {
                Lang::En => "log",
                Lang::Tr => "günlük",
            };
            format!("{kw}({})", render_expr(inner, lang, indent, env))
        }
        Expr::QubitNew => match lang {
            Lang::En => "qubit_new()".to_string(),
            Lang::Tr => "kübit_yeni()".to_string(),
        },
        Expr::QubitMeasure(inner) => {
            let kw = match lang {
                Lang::En => "qubit_measure",
                Lang::Tr => "kübit_ölç",
            };
            format!("{kw}({})", render_expr(inner, lang, indent, env))
        }
        Expr::SyncRead { key } => {
            let kw = match lang {
                Lang::En => "sync_read",
                Lang::Tr => "eşitle_oku",
            };
            format!("{kw}({key:?})")
        }
        Expr::SyncWrite { key, value } => {
            let kw = match lang {
                Lang::En => "sync_write",
                Lang::Tr => "eşitle_yaz",
            };
            format!("{kw}({key:?}, {})", render_expr(value, lang, indent, env))
        }
        Expr::Return(inner) => {
            let kw = match lang {
                Lang::En => "return",
                Lang::Tr => "döndür",
            };
            format!("{kw} {};", render_expr(inner, lang, indent, env))
        }
        Expr::Block(exprs) => {
            let mut buf = String::from("{\n");
            render_block_items(exprs, lang, indent + 1, env, &mut buf);
            push_indent(&mut buf, indent);
            buf.push('}');
            buf
        }
    }
}

fn render_bin_operand(expr: &Expr, lang: Lang, indent: usize, env: &mut Vec<String>) -> String {
    let rendered = render_expr(expr, lang, indent, env);
    if matches!(expr, Expr::BinOp { .. }) {
        format!("({rendered})")
    } else {
        rendered
    }
}
