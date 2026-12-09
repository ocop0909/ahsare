//! Static Type, Dimensional Unit, Secret-Taint, Capability, and Symbol Checker.

use crate::ast::*;
use crate::LangError;
use ahsare_ast::{CapabilityMask, DimVec};
use std::collections::HashMap;

/// Static type inferred or declared during checking.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StaticType {
    Int,
    Float,
    Bool,
    Str,
    Unit,
    Qty(DimVec),
    Secret(Box<StaticType>),
    Unknown,
}

impl StaticType {
    fn from_ann(ann: &TypeAnn) -> Self {
        match ann {
            TypeAnn::Int64 => StaticType::Int,
            TypeAnn::Float64 => StaticType::Float,
            TypeAnn::Bool => StaticType::Bool,
            TypeAnn::Str => StaticType::Str,
            TypeAnn::Unit => StaticType::Unit,
            TypeAnn::Qty(d) => StaticType::Qty(*d),
            TypeAnn::Secret(inner) => StaticType::Secret(Box::new(Self::from_ann(inner))),
        }
    }

    fn is_secret(&self) -> bool {
        matches!(self, StaticType::Secret(_))
    }

    fn dim(&self) -> Option<DimVec> {
        match self {
            StaticType::Int | StaticType::Float => Some(DimVec::SCALAR),
            StaticType::Qty(d) => Some(*d),
            StaticType::Secret(inner) => inner.dim(),
            _ => None,
        }
    }

    fn join(&self, other: &StaticType) -> StaticType {
        if self == other {
            return self.clone();
        }
        if self.is_secret() || other.is_secret() {
            let l = match self {
                StaticType::Secret(inner) => inner.as_ref(),
                other_t => other_t,
            };
            let r = match other {
                StaticType::Secret(inner) => inner.as_ref(),
                other_t => other_t,
            };
            return StaticType::Secret(Box::new(l.join(r)));
        }
        match (self, other) {
            (StaticType::Int, StaticType::Float) | (StaticType::Float, StaticType::Int) => {
                StaticType::Float
            }
            _ => StaticType::Unknown,
        }
    }
}

struct FnSig {
    arity: usize,
    return_type: StaticType,
    capabilities: CapabilityMask,
}

/// Validates symbols, capabilities, dimensional algebra, and secret non-leakage.
pub fn check_program(program: &Program) -> Result<(), LangError> {
    let mut fn_sigs: HashMap<String, FnSig> = HashMap::new();
    for f in &program.functions {
        let ret = f
            .return_type
            .as_ref()
            .map(StaticType::from_ann)
            .unwrap_or(StaticType::Unknown);
        fn_sigs.insert(
            f.name.clone(),
            FnSig {
                arity: f.params.len(),
                return_type: ret,
                capabilities: f.capabilities,
            },
        );
    }

    let mut globals: HashMap<String, StaticType> = HashMap::new();
    let mut init_checker = Checker {
        fn_sigs: &fn_sigs,
        globals: &mut globals,
        scopes: Vec::new(),
        caller_name: None,
        caller_caps: CapabilityMask(!0),
    };

    for g in &program.globals {
        let ty = init_checker.check_expr(&g.init)?;
        let final_ty = match &g.ty {
            Some(ann) => {
                let expected = StaticType::from_ann(ann);
                check_type_compat(&expected, &ty, "=")?;
                expected
            }
            None => ty,
        };
        init_checker.globals.insert(g.name.clone(), final_ty);
    }

    // Check functions
    for f in &program.functions {
        let mut checker = Checker {
            fn_sigs: &fn_sigs,
            globals: &mut globals,
            scopes: vec![HashMap::new()],
            caller_name: Some(f.name.clone()),
            caller_caps: f.capabilities,
        };
        for p in &f.params {
            let p_ty = p
                .ty
                .as_ref()
                .map(StaticType::from_ann)
                .unwrap_or(StaticType::Unknown);
            checker.scopes[0].insert(p.name.clone(), p_ty);
        }
        checker.check_stmts(&f.body)?;
    }

    // Check views (host-level UI capability context)
    for v in &program.views {
        let mut checker = Checker {
            fn_sigs: &fn_sigs,
            globals: &mut globals,
            scopes: vec![HashMap::new()],
            caller_name: None,
            caller_caps: CapabilityMask(!0),
        };
        checker.check_ui_stmts(&v.body)?;
    }

    // Check routes (host-level endpoint context)
    for r in &program.routes {
        let mut checker = Checker {
            fn_sigs: &fn_sigs,
            globals: &mut globals,
            scopes: vec![HashMap::new()],
            caller_name: None,
            caller_caps: CapabilityMask(!0),
        };
        let last_ty = checker.check_stmts(&r.body)?;
        if let Some(ty) = last_ty {
            if ty.is_secret() {
                return Err(LangError::SecretLeak(format!(
                    "Route `{} {}` cannot return a secret value",
                    r.method, r.path
                )));
            }
        }
    }

    Ok(())
}

struct Checker<'a> {
    fn_sigs: &'a HashMap<String, FnSig>,
    globals: &'a mut HashMap<String, StaticType>,
    scopes: Vec<HashMap<String, StaticType>>,
    caller_name: Option<String>,
    caller_caps: CapabilityMask,
}

impl<'a> Checker<'a> {
    fn lookup_var(&self, name: &str) -> Option<StaticType> {
        for scope in self.scopes.iter().rev() {
            if let Some(ty) = scope.get(name) {
                return Some(ty.clone());
            }
        }
        self.globals.get(name).cloned()
    }

    fn set_var_type(&mut self, name: &str, ty: StaticType) -> Result<(), LangError> {
        for scope in self.scopes.iter_mut().rev() {
            if let Some(existing) = scope.get_mut(name) {
                *existing = ty;
                return Ok(());
            }
        }
        if let Some(existing) = self.globals.get_mut(name) {
            *existing = ty;
            return Ok(());
        }
        Err(LangError::UnknownSymbol(name.to_string()))
    }

    fn check_stmts(&mut self, stmts: &[Stmt]) -> Result<Option<StaticType>, LangError> {
        let mut last_expr_ty = None;
        for stmt in stmts {
            last_expr_ty = self.check_stmt(stmt)?;
        }
        Ok(last_expr_ty)
    }

    fn check_stmt(&mut self, stmt: &Stmt) -> Result<Option<StaticType>, LangError> {
        match stmt {
            Stmt::Let {
                name, ty, value, ..
            } => {
                let val_ty = self.check_expr(value)?;
                let final_ty = match ty {
                    Some(ann) => {
                        let expected = StaticType::from_ann(ann);
                        check_type_compat(&expected, &val_ty, "=")?;
                        expected
                    }
                    None => val_ty,
                };
                if let Some(scope) = self.scopes.last_mut() {
                    scope.insert(name.clone(), final_ty);
                } else {
                    self.globals.insert(name.clone(), final_ty);
                }
                Ok(None)
            }
            Stmt::Assign { name, value, .. } => {
                if self.lookup_var(name).is_none() {
                    return Err(LangError::UnknownSymbol(name.clone()));
                }
                let val_ty = self.check_expr(value)?;
                self.set_var_type(name, val_ty)?;
                Ok(None)
            }
            Stmt::CompoundAssign {
                name, op, value, ..
            } => {
                let lhs_ty = self
                    .lookup_var(name)
                    .ok_or_else(|| LangError::UnknownSymbol(name.clone()))?;
                let rhs_ty = self.check_expr(value)?;
                let op_str = match op {
                    CompoundOp::AddAssign => "+",
                    CompoundOp::SubAssign => "-",
                };
                let result_ty = check_binop_types(op_str, &lhs_ty, &rhs_ty)?;
                self.set_var_type(name, result_ty)?;
                Ok(None)
            }
            Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                let cond_ty = self.check_expr(cond)?;
                if cond_ty.is_secret() {
                    return Err(LangError::SecretLeak(
                        "Cannot branch `if` on a secret value".into(),
                    ));
                }
                self.scopes.push(HashMap::new());
                let _ = self.check_stmts(then_body)?;
                self.scopes.pop();
                if !else_body.is_empty() {
                    self.scopes.push(HashMap::new());
                    let _ = self.check_stmts(else_body)?;
                    self.scopes.pop();
                }
                Ok(None)
            }
            Stmt::While { cond, body, .. } => {
                let cond_ty = self.check_expr(cond)?;
                if cond_ty.is_secret() {
                    return Err(LangError::SecretLeak(
                        "Cannot branch `while` on a secret value".into(),
                    ));
                }
                self.scopes.push(HashMap::new());
                let _ = self.check_stmts(body)?;
                self.scopes.pop();
                Ok(None)
            }
            Stmt::Return { value, .. } => {
                if let Some(expr) = value {
                    let ty = self.check_expr(expr)?;
                    if self.caller_name.is_none() && ty.is_secret() {
                        return Err(LangError::SecretLeak(
                            "Route cannot return a secret value".into(),
                        ));
                    }
                    Ok(Some(ty))
                } else {
                    Ok(Some(StaticType::Unit))
                }
            }
            Stmt::Expr { expr, .. } => {
                let ty = self.check_expr(expr)?;
                Ok(Some(ty))
            }
        }
    }

    fn check_ui_stmts(&mut self, stmts: &[UiStmt]) -> Result<(), LangError> {
        for stmt in stmts {
            match stmt {
                UiStmt::Title { expr, .. }
                | UiStmt::Text { expr, .. }
                | UiStmt::Badge { expr, .. } => {
                    let ty = self.check_expr(expr)?;
                    if ty.is_secret() {
                        return Err(LangError::SecretLeak(
                            "Cannot display secret value in UI node".into(),
                        ));
                    }
                }
                UiStmt::Button { label, action, .. } => {
                    let ty = self.check_expr(label)?;
                    if ty.is_secret() {
                        return Err(LangError::SecretLeak(
                            "Cannot display secret value in Button label".into(),
                        ));
                    }
                    let ButtonAction::Stmts(stmts) = action;
                    self.scopes.push(HashMap::new());
                    let _ = self.check_stmts(stmts)?;
                    self.scopes.pop();
                }
                UiStmt::Slider {
                    label,
                    var_name,
                    min,
                    max,
                    ..
                } => {
                    let lty = self.check_expr(label)?;
                    if lty.is_secret() {
                        return Err(LangError::SecretLeak(
                            "Cannot display secret value in Slider label".into(),
                        ));
                    }
                    let vty = self
                        .lookup_var(var_name)
                        .ok_or_else(|| LangError::UnknownSymbol(var_name.clone()))?;
                    if vty.is_secret() {
                        return Err(LangError::SecretLeak(
                            "Cannot bind Slider to a secret variable".into(),
                        ));
                    }
                    let min_ty = self.check_expr(min)?;
                    let max_ty = self.check_expr(max)?;
                    if min_ty.is_secret() || max_ty.is_secret() {
                        return Err(LangError::SecretLeak(
                            "Cannot use secret value in Slider bounds".into(),
                        ));
                    }
                }
                UiStmt::Progress {
                    label, value, max, ..
                } => {
                    let lty = self.check_expr(label)?;
                    let vty = self.check_expr(value)?;
                    let mty = self.check_expr(max)?;
                    if lty.is_secret() || vty.is_secret() || mty.is_secret() {
                        return Err(LangError::SecretLeak(
                            "Cannot expose secret value in Progress bar".into(),
                        ));
                    }
                }
                UiStmt::Container { children, .. } => {
                    self.check_ui_stmts(children)?;
                }
                UiStmt::If {
                    cond,
                    then_body,
                    else_body,
                    ..
                } => {
                    let cty = self.check_expr(cond)?;
                    if cty.is_secret() {
                        return Err(LangError::SecretLeak(
                            "Cannot branch UI `if` on secret value".into(),
                        ));
                    }
                    self.check_ui_stmts(then_body)?;
                    self.check_ui_stmts(else_body)?;
                }
                UiStmt::Stmt(stmt) => {
                    let _ = self.check_stmt(stmt)?;
                }
            }
        }
        Ok(())
    }

    fn check_expr(&mut self, expr: &Expr) -> Result<StaticType, LangError> {
        match expr {
            Expr::IntLit(_, _) => Ok(StaticType::Int),
            Expr::FloatLit(_, _) => Ok(StaticType::Float),
            Expr::BoolLit(_, _) => Ok(StaticType::Bool),
            Expr::StrLit(_, _) => Ok(StaticType::Str),
            Expr::UnitLit(_) => Ok(StaticType::Unit),
            Expr::QtyLit { dim, .. } => Ok(StaticType::Qty(*dim)),
            Expr::StrInterp(parts, _) => {
                for part in parts {
                    if let InterpPart::Expr(inner) = part {
                        let ty = self.check_expr(inner)?;
                        if ty.is_secret() {
                            return Err(LangError::SecretLeak(
                                "Cannot interpolate secret value into string".into(),
                            ));
                        }
                    }
                }
                Ok(StaticType::Str)
            }
            Expr::Var(name, _) => self
                .lookup_var(name)
                .ok_or_else(|| LangError::UnknownSymbol(name.clone())),
            Expr::Unary { op, expr, .. } => {
                let inner = self.check_expr(expr)?;
                match op {
                    UnaryOp::Neg | UnaryOp::Not => Ok(inner),
                }
            }
            Expr::Binary {
                op, left, right, ..
            } => {
                let lt = self.check_expr(left)?;
                let rt = self.check_expr(right)?;
                check_binop_types(op.as_str(), &lt, &rt)
            }
            Expr::Secret { expr, .. } => {
                let inner = self.check_expr(expr)?;
                if inner.is_secret() {
                    Ok(inner)
                } else {
                    Ok(StaticType::Secret(Box::new(inner)))
                }
            }
            Expr::Print { args, .. } => {
                for arg in args {
                    let ty = self.check_expr(arg)?;
                    if ty.is_secret() {
                        return Err(LangError::SecretLeak(
                            "Cannot pass secret value to `print` / `yaz`".into(),
                        ));
                    }
                }
                Ok(StaticType::Unit)
            }
            Expr::Call { name, args, .. } => {
                let sig = self
                    .fn_sigs
                    .get(name)
                    .ok_or_else(|| LangError::UnknownSymbol(name.clone()))?;
                if args.len() != sig.arity {
                    return Err(LangError::RuntimeError(format!(
                        "Function `{name}` expects {} argument(s), got {}",
                        sig.arity,
                        args.len()
                    )));
                }
                if let Some(caller_name) = &self.caller_name {
                    let missing = sig.capabilities.missing_from(self.caller_caps);
                    if !missing.is_pure() {
                        return Err(LangError::CapabilityViolation {
                            fn_name: caller_name.clone(),
                            missing: missing.to_string(),
                        });
                    }
                }
                let ret_ty = sig.return_type.clone();
                for arg in args {
                    let _ = self.check_expr(arg)?;
                }
                Ok(ret_ty)
            }
        }
    }
}

fn check_type_compat(expected: &StaticType, actual: &StaticType, op: &str) -> Result<(), LangError> {
    if matches!(expected, StaticType::Unknown) || matches!(actual, StaticType::Unknown) {
        return Ok(());
    }
    if let (Some(ld), Some(rd)) = (expected.dim(), actual.dim()) {
        if ld != rd {
            return Err(LangError::DimensionMismatch {
                left: ld,
                right: rd,
                op: op.to_string(),
            });
        }
    }
    Ok(())
}

fn check_binop_types(
    op: &str,
    left: &StaticType,
    right: &StaticType,
) -> Result<StaticType, LangError> {
    if left.is_secret() || right.is_secret() {
        let l = match left {
            StaticType::Secret(inner) => inner.as_ref(),
            other => other,
        };
        let r = match right {
            StaticType::Secret(inner) => inner.as_ref(),
            other => other,
        };
        let inner_res = check_binop_types(op, l, r)?;
        return match op {
            "==" | "!=" => Ok(StaticType::Bool),
            "<" | "<=" | ">" | ">=" => Err(LangError::SecretLeak(format!(
                "Ordering comparison `{op}` is disallowed on secret values"
            ))),
            _ => Ok(StaticType::Secret(Box::new(inner_res))),
        };
    }

    if matches!(left, StaticType::Unknown) || matches!(right, StaticType::Unknown) {
        return match op {
            "==" | "!=" | "<" | "<=" | ">" | ">=" | "and" | "or" => Ok(StaticType::Bool),
            _ => Ok(StaticType::Unknown),
        };
    }

    match op {
        "+" | "-" => {
            if let (Some(ld), Some(rd)) = (left.dim(), right.dim()) {
                if ld != rd {
                    return Err(LangError::DimensionMismatch {
                        left: ld,
                        right: rd,
                        op: op.to_string(),
                    });
                }
                if ld.is_scalar() {
                    Ok(left.join(right))
                } else {
                    Ok(StaticType::Qty(ld))
                }
            } else {
                Ok(left.join(right))
            }
        }
        "*" => match (left.dim(), right.dim()) {
            (Some(ld), Some(rd)) => {
                let d = ld.mul_dims(rd);
                if d.is_scalar() {
                    Ok(left.join(right))
                } else {
                    Ok(StaticType::Qty(d))
                }
            }
            _ => Ok(StaticType::Unknown),
        },
        "/" => match (left.dim(), right.dim()) {
            (Some(ld), Some(rd)) => {
                let d = ld.div_dims(rd);
                if d.is_scalar() {
                    if matches!(left, StaticType::Int) && matches!(right, StaticType::Int) {
                        Ok(StaticType::Int)
                    } else {
                        Ok(StaticType::Float)
                    }
                } else {
                    Ok(StaticType::Qty(d))
                }
            }
            _ => Ok(StaticType::Unknown),
        },
        "%" => Ok(left.join(right)),
        "==" | "!=" | "<" | "<=" | ">" | ">=" => {
            if let (Some(ld), Some(rd)) = (left.dim(), right.dim()) {
                if ld != rd {
                    return Err(LangError::DimensionMismatch {
                        left: ld,
                        right: rd,
                        op: op.to_string(),
                    });
                }
            }
            Ok(StaticType::Bool)
        }
        "and" | "or" => Ok(StaticType::Bool),
        _ => Ok(StaticType::Unknown),
    }
}
