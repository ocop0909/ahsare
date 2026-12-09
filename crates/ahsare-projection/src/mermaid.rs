//! Mermaid `flowchart TD` graph projection for Ahsare AST functions.

use crate::clean::{bin_op_str, format_type, Lang};
use ahsare_ast::{Expr, FnDef};
use std::fmt::Write;

/// Projects an Ahsare [`FnDef`] into a Mermaid `flowchart TD` diagram showing
/// AST nodes along with their control-flow and data-dependency edges.
pub fn project_mermaid_graph(func: &FnDef) -> String {
    let mut ctx = MermaidBuilder {
        out: String::from("flowchart TD\n"),
        next_id: 0,
    };

    let param_list: Vec<String> = func
        .params
        .iter()
        .map(|p| format!("{}: {}", p.name, format_type(&p.ty, Lang::En)))
        .collect();
    let cap_suffix = if func.capabilities.is_pure() {
        String::new()
    } else {
        format!(" [{}]", func.capabilities)
    };
    let root_label = format!(
        "fn {}({}) -> {}{cap_suffix}",
        func.name,
        param_list.join(", "),
        format_type(&func.return_type, Lang::En)
    );
    let root_id = ctx.emit_node(&root_label);
    let body_id = ctx.emit_expr(&func.body);
    ctx.emit_edge(root_id, "body", body_id);

    ctx.out
}

struct MermaidBuilder {
    out: String,
    next_id: usize,
}

impl MermaidBuilder {
    fn alloc_id(&mut self) -> usize {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    fn emit_node(&mut self, label: &str) -> usize {
        let id = self.alloc_id();
        let sanitized = sanitize_label(label);
        let _ = writeln!(self.out, "    n{id}[\"{sanitized}\"]");
        id
    }

    fn emit_edge(&mut self, from: usize, edge_label: &str, to: usize) {
        let sanitized = sanitize_label(edge_label);
        let _ = writeln!(self.out, "    n{from} -->|{sanitized}| n{to}");
    }

    fn emit_expr(&mut self, expr: &Expr) -> usize {
        match expr {
            Expr::IntLit(v) => self.emit_node(&format!("IntLit: {v}")),
            Expr::FloatLit(bits) => {
                self.emit_node(&format!("FloatLit: {:?}", f64::from_bits(*bits)))
            }
            Expr::BoolLit(b) => self.emit_node(&format!("BoolLit: {b}")),
            Expr::LocalVar { name, debruijn_idx } => {
                self.emit_node(&format!("Var: {name} (#{debruijn_idx})"))
            }
            Expr::Let { name, ty, value } => {
                let label = match ty {
                    Some(t) => format!("Let: {name}: {}", format_type(t, Lang::En)),
                    None => format!("Let: {name}"),
                };
                let id = self.emit_node(&label);
                let val_id = self.emit_expr(value);
                self.emit_edge(id, "init", val_id);
                id
            }
            Expr::BinOp { op, left, right } => {
                let id = self.emit_node(&format!("BinOp: {}", bin_op_str(*op)));
                let lhs_id = self.emit_expr(left);
                let rhs_id = self.emit_expr(right);
                self.emit_edge(id, "left", lhs_id);
                self.emit_edge(id, "right", rhs_id);
                id
            }
            Expr::If {
                cond,
                then_branch,
                else_branch,
            } => {
                let id = self.emit_node("If");
                let cond_id = self.emit_expr(cond);
                let then_id = self.emit_expr(then_branch);
                let else_id = self.emit_expr(else_branch);
                self.emit_edge(id, "cond", cond_id);
                self.emit_edge(id, "then", then_id);
                self.emit_edge(id, "else", else_id);
                id
            }
            Expr::Call { target_hash, args } => {
                let short = &target_hash.to_hex()[..8];
                let id = self.emit_node(&format!("Call: #{short}"));
                for (i, arg) in args.iter().enumerate() {
                    let arg_id = self.emit_expr(arg);
                    self.emit_edge(id, &format!("arg {i}"), arg_id);
                }
                id
            }
            Expr::SecretWrap(inner) => {
                let id = self.emit_node("SecretWrap");
                let inner_id = self.emit_expr(inner);
                self.emit_edge(id, "value", inner_id);
                id
            }
            Expr::CtEq(lhs, rhs) => {
                let id = self.emit_node("CtEq");
                let lhs_id = self.emit_expr(lhs);
                let rhs_id = self.emit_expr(rhs);
                self.emit_edge(id, "lhs", lhs_id);
                self.emit_edge(id, "rhs", rhs_id);
                id
            }
            Expr::Log(inner) => {
                let id = self.emit_node("Log");
                let inner_id = self.emit_expr(inner);
                self.emit_edge(id, "value", inner_id);
                id
            }
            Expr::QubitNew => self.emit_node("QubitNew"),
            Expr::QubitMeasure(inner) => {
                let id = self.emit_node("QubitMeasure");
                let inner_id = self.emit_expr(inner);
                self.emit_edge(id, "qubit", inner_id);
                id
            }
            Expr::SyncRead { key } => self.emit_node(&format!("SyncRead: {key}")),
            Expr::SyncWrite { key, value } => {
                let id = self.emit_node(&format!("SyncWrite: {key}"));
                let val_id = self.emit_expr(value);
                self.emit_edge(id, "value", val_id);
                id
            }
            Expr::Return(inner) => {
                let id = self.emit_node("Return");
                let val_id = self.emit_expr(inner);
                self.emit_edge(id, "value", val_id);
                id
            }
            Expr::Block(exprs) => {
                let id = self.emit_node("Block");
                let mut prev_stmt: Option<usize> = None;
                for (i, stmt) in exprs.iter().enumerate() {
                    let stmt_id = self.emit_expr(stmt);
                    self.emit_edge(id, &format!("stmt {i}"), stmt_id);
                    if let Some(prev) = prev_stmt {
                        self.emit_edge(prev, "next", stmt_id);
                    }
                    prev_stmt = Some(stmt_id);
                }
                id
            }
        }
    }
}

fn sanitize_label(input: &str) -> String {
    input
        .replace('"', "'")
        .replace('|', "/")
        .replace('\n', " ")
}
