//! Exact comparison of a restricted pair of typed Boolean return expressions.
//! All atoms are constant on each cell of a finite input partition. Compile
//! every branch first, including branches that short-circuit at evaluation time.
pub mod never;
pub(super) mod regions;
use crate::ast::Program;
use crate::ast::{BinOp, Expr, FnDecl, Stmt, TypeAnn, UnaryOp};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// A single required return value at typed inputs. No source or executable text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Witness {
    pub inputs: BTreeMap<String, Input>,
    pub expected: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Input {
    Bool(bool),
    Int(i64),
}

#[derive(Debug)]
pub struct Rejection {
    pub message: String,
    pub caller: Option<String>,
    pub witness: Option<Witness>,
}

impl From<String> for Rejection {
    fn from(message: String) -> Self {
        Self {
            message,
            caller: None,
            witness: None,
        }
    }
}

impl From<&str> for Rejection {
    fn from(message: &str) -> Self {
        message.to_owned().into()
    }
}

const UNKNOWN: &str = "E_UNPROVEN expected pure Bool decision";
const INVALID: &str = "E_POLICY expected same or field=lo..hi,flag=true=>true";
const LIMIT: &str = "E_UNPROVEN partition limit";
const MAX_CELLS: usize = 4096;

struct Axis<'a> {
    name: &'a str,
    boolean: bool,
    starts: BTreeSet<i64>,
    required: Option<(i64, i64)>,
}

impl Axis<'_> {
    fn cut_after(&mut self, n: i64) {
        if let Some(next) = n.checked_add(1) {
            self.starts.insert(next);
        }
    }

    fn show(&self, n: i64) -> String {
        if self.boolean {
            (n != 0).to_string()
        } else {
            n.to_string()
        }
    }
}

enum Formula {
    Literal(bool),
    Flag(usize),
    Compare(usize, BinOp, i64),
    Not(Box<Self>),
    And(Box<Self>, Box<Self>),
    Or(Box<Self>, Box<Self>),
}

impl Formula {
    fn compile(e: &Expr, axes: &mut [Axis<'_>], fuel: &mut usize) -> Result<Self, String> {
        *fuel = fuel.checked_sub(1).ok_or(LIMIT)?;
        match e {
            Expr::BoolLit(b, _) => Ok(Self::Literal(*b)),
            Expr::Var(name, _) => {
                let i = axes
                    .iter()
                    .position(|a| a.boolean && a.name == name)
                    .ok_or(UNKNOWN)?;
                axes[i].starts.insert(1);
                Ok(Self::Flag(i))
            }
            Expr::Unary {
                op: UnaryOp::Not,
                expr,
                ..
            } => Ok(Self::Not(Box::new(Self::compile(expr, axes, fuel)?))),
            Expr::Binary {
                op, left, right, ..
            } => {
                if matches!(op, BinOp::And | BinOp::Or) {
                    let a = Box::new(Self::compile(left, axes, fuel)?);
                    let b = Box::new(Self::compile(right, axes, fuel)?);
                    return Ok(if *op == BinOp::And {
                        Self::And(a, b)
                    } else {
                        Self::Or(a, b)
                    });
                }
                let (Expr::Var(name, _), Expr::IntLit(n, _)) = (&**left, &**right) else {
                    return Err(UNKNOWN.into());
                };
                let i = axes
                    .iter()
                    .position(|a| !a.boolean && a.name == name)
                    .ok_or(UNKNOWN)?;
                match op {
                    BinOp::Ge | BinOp::Lt => {
                        axes[i].starts.insert(*n);
                    }
                    BinOp::Gt | BinOp::Le => axes[i].cut_after(*n),
                    BinOp::Eq | BinOp::Ne => {
                        axes[i].starts.insert(*n);
                        axes[i].cut_after(*n);
                    }
                    _ => return Err(UNKNOWN.into()),
                }
                Ok(Self::Compare(i, *op, *n))
            }
            _ => Err(UNKNOWN.into()),
        }
    }

    fn eval(&self, values: &[i64]) -> bool {
        match self {
            Self::Literal(b) => *b,
            Self::Flag(i) => values[*i] != 0,
            Self::Compare(i, op, n) => {
                crate::value::int_cmp(*op, values[*i], *n).expect("checked comparison")
            }
            Self::Not(a) => !a.eval(values),
            Self::And(a, b) => a.eval(values) && b.eval(values),
            Self::Or(a, b) => a.eval(values) || b.eval(values),
        }
    }
}

// None means no input may change. Otherwise every point in the box must
// change to the requested result, and every point outside must stay fixed.
fn policy(spec: &str, axes: &mut [Axis<'_>]) -> Result<Option<bool>, String> {
    if spec == "same" {
        return Ok(None);
    }
    let (conditions, result) = spec.split_once("=>").ok_or(INVALID)?;
    let result = result.parse::<bool>().map_err(|_| INVALID)?;
    for item in conditions.split(',') {
        let (key, value) = item.split_once('=').ok_or(INVALID)?;
        let axis = axes.iter_mut().find(|a| a.name == key).ok_or(INVALID)?;
        if axis.required.is_some() {
            return Err(INVALID.into());
        }
        let (lo, hi) = if axis.boolean {
            let b = i64::from(value.parse::<bool>().map_err(|_| INVALID)?);
            axis.starts.insert(1);
            (b, b)
        } else {
            let (lo, hi) = value.split_once("..").ok_or(INVALID)?;
            let lo = lo.parse::<i64>().map_err(|_| INVALID)?;
            let hi = hi.parse::<i64>().map_err(|_| INVALID)?;
            if hi < lo {
                return Err(INVALID.into());
            }
            axis.starts.insert(lo);
            axis.cut_after(hi);
            (lo, hi)
        };
        axis.required = Some((lo, hi));
    }
    Ok(Some(result))
}

fn body(f: &FnDecl) -> Result<&Expr, String> {
    match f.body.as_slice() {
        [Stmt::Return { value: Some(e), .. }] => Ok(e),
        _ => Err(UNKNOWN.into()),
    }
}

fn parameters(old: &FnDecl) -> Result<Vec<Axis<'_>>, String> {
    if old.return_type != Some(TypeAnn::Bool) {
        return Err(UNKNOWN.into());
    }
    inputs(old)
}

fn inputs(old: &FnDecl) -> Result<Vec<Axis<'_>>, String> {
    if old.params.len() > 32 {
        return Err(UNKNOWN.into());
    }
    let mut axes = Vec::new();
    for p in &old.params {
        let boolean = match p.ty {
            Some(TypeAnn::Bool) => true,
            Some(TypeAnn::Int64) => false,
            _ => return Err(UNKNOWN.into()),
        };
        axes.push(Axis {
            name: &p.name,
            boolean,
            starts: BTreeSet::from([if boolean { 0 } else { i64::MIN }]),
            required: None,
        });
    }
    Ok(axes)
}

pub(super) fn replay(f: &FnDecl, case: &Witness) -> Result<(), String> {
    let mut axes = parameters(f)?;
    let formula = Formula::compile(body(f)?, &mut axes, &mut 256)?;
    let mut values = Vec::new();
    if axes.len() != case.inputs.len() {
        return Err("E_CASE signature".into());
    }
    for axis in axes {
        values.push(match (axis.boolean, case.inputs.get(axis.name)) {
            (true, Some(Input::Bool(v))) => i64::from(*v),
            (false, Some(Input::Int(v))) => *v,
            _ => return Err("E_CASE signature".into()),
        });
    }
    let got = formula.eval(&values);
    if got != case.expected {
        return Err(format!("E_REGRESSION expected={} got={got}", case.expected));
    }
    Ok(())
}

/// The caller checks both ASTs and excludes contracts. For a caller proof
/// the bodies have already been expanded against their own module versions.
pub(super) fn prove(old: &FnDecl, new: &FnDecl, spec: &str) -> Result<String, Rejection> {
    if old.params != new.params || old.return_type != new.return_type {
        return Err(UNKNOWN.into());
    }
    let mut axes = parameters(old)?;
    let mut fuel = 256;
    let before = Formula::compile(body(old)?, &mut axes, &mut fuel)?;
    let after = Formula::compile(body(new)?, &mut axes, &mut fuel)?;
    let goal = policy(spec, &mut axes)?;
    let mut cells = 1;
    let mut samples = Vec::new();
    for axis in &axes {
        cells *= axis.starts.len();
        if cells > MAX_CELLS {
            return Err(LIMIT.into());
        }
        // Prefer a small counterexample when an interval contains zero.
        let mut points: Vec<_> = axis.starts.iter().copied().collect();
        if !axis.boolean {
            let zero = points.partition_point(|&x| x <= 0) - 1;
            points[zero] = 0;
        }
        samples.push(points);
    }
    let mut values = vec![0; axes.len()];
    for index in 0..cells {
        let mut cursor = index;
        for (x, points) in values.iter_mut().zip(&samples) {
            *x = points[cursor % points.len()];
            cursor /= points.len();
        }
        let inside = axes
            .iter()
            .zip(&values)
            .all(|(a, x)| a.required.is_none_or(|(lo, hi)| (lo..=hi).contains(x)));
        let (a, b) = (before.eval(&values), after.eval(&values));
        let want = goal.filter(|_| inside);
        if want.map_or(a != b, |result| a == b || b != result) {
            let args = axes
                .iter()
                .zip(&values)
                .map(|(axis, &x)| format!("{}={}", axis.name, axis.show(x)))
                .collect::<Vec<_>>()
                .join(",");
            let expected = match want {
                None => "same",
                Some(true) => "false->true",
                Some(false) => "true->false",
            };
            let inputs = axes
                .iter()
                .zip(&values)
                .map(|(axis, &n)| {
                    let v = if axis.boolean {
                        Input::Bool(n != 0)
                    } else {
                        Input::Int(n)
                    };
                    (axis.name.to_owned(), v)
                })
                .collect();
            return Err(Rejection {
                message: format!("E_PRESERVE {args} expected={expected} got={a}->{b}"),
                caller: None,
                witness: Some(Witness {
                    inputs,
                    expected: want.unwrap_or(a),
                }),
            });
        }
    }
    Ok(format!("preserve=proved scope=return cells={cells}"))
}

/// Substitute only typed parameter references and literals. Do not copy
/// arbitrary argument trees, evaluate code, or erase unused argument effects.
struct Expansion<'a> {
    program: &'a Program,
    required: Option<&'a str>,
    reached: bool,
    remaining: usize,
    stack: Vec<usize>,
}

impl Expansion<'_> {
    fn enter(&mut self, at: usize, args: &[Expr]) -> Result<Expr, String> {
        if self.stack.len() >= 16 || self.stack.contains(&at) {
            return Err("E_UNPROVEN recursive or deep call".into());
        }
        let f = &self.program.functions[at];
        if f.params.len() != args.len()
            || f.params.len() > 32
            || f.return_type != Some(TypeAnn::Bool)
            || self.program.contracts.iter().any(|c| c.fn_name == f.name)
        {
            return Err(UNKNOWN.into());
        }
        if self.required == Some(&f.name) {
            self.reached = true;
        }
        self.stack.push(at);
        let expr = self.expression(body(f)?, f, args)?;
        self.stack.pop();
        Ok(expr)
    }

    fn expression(&mut self, e: &Expr, f: &FnDecl, args: &[Expr]) -> Result<Expr, String> {
        self.remaining = self.remaining.checked_sub(1).ok_or(LIMIT)?;
        match e {
            Expr::IntLit(..) | Expr::BoolLit(..) => Ok(e.clone()),
            Expr::Var(name, _) => {
                let i = f
                    .params
                    .iter()
                    .position(|p| &p.name == name)
                    .ok_or(UNKNOWN)?;
                Ok(args[i].clone())
            }
            Expr::Call {
                name,
                args: supplied,
                ..
            } => {
                let at = super::target(self.program, name).map_err(|_| UNKNOWN)?;
                let dest = &self.program.functions[at];
                if dest.params.len() != supplied.len() || supplied.len() > 32 {
                    return Err(UNKNOWN.into());
                }
                let mut bound = Vec::new();
                for (value, param) in supplied.iter().zip(&dest.params) {
                    let ty = match value {
                        Expr::BoolLit(..) => TypeAnn::Bool,
                        Expr::IntLit(..) => TypeAnn::Int64,
                        Expr::Var(id, _) => f
                            .params
                            .iter()
                            .find(|p| &p.name == id)
                            .and_then(|p| p.ty.clone())
                            .ok_or(UNKNOWN)?,
                        _ => return Err(UNKNOWN.into()),
                    };
                    if !matches!(ty, TypeAnn::Bool | TypeAnn::Int64)
                        || param.ty.as_ref() != Some(&ty)
                    {
                        return Err(UNKNOWN.into());
                    }
                    bound.push(self.expression(value, f, args)?);
                }
                self.enter(at, &bound)
            }
            Expr::Unary { op: UnaryOp::Neg, expr, line } => {
                let Expr::IntLit(n, _) = **expr else {
                    return Err(UNKNOWN.into());
                };
                Ok(Expr::IntLit(n.checked_neg().ok_or(UNKNOWN)?, *line))
            }
            Expr::Unary {
                op: UnaryOp::Not,
                expr,
                line,
            } => Ok(Expr::Unary {
                op: UnaryOp::Not,
                expr: Box::new(self.expression(expr, f, args)?),
                line: *line,
            }),
            Expr::Binary {
                op,
                left,
                right,
                line,
            } => {
                let a = self.expression(left, f, args)?;
                let b = self.expression(right, f, args)?;
                if let (Expr::IntLit(x, _), Expr::IntLit(y, _)) = (&a, &b) {
                    let value = crate::value::int_cmp(*op, *x, *y).ok_or(UNKNOWN)?;
                    return Ok(Expr::BoolLit(value, *line));
                }
                Ok(Expr::Binary {
                    op: *op,
                    left: Box::new(a),
                    right: Box::new(b),
                    line: *line,
                })
            }
            _ => Err(UNKNOWN.into()),
        }
    }
}

pub(super) fn expand(p: &Program, at: usize, required: Option<&str>) -> Result<FnDecl, String> {
    let mut f = p.functions[at].clone();
    let mut exp = Expansion {
        program: p,
        required,
        reached: false,
        remaining: 256,
        stack: Vec::new(),
    };
    let args = f
        .params
        .iter()
        .map(|p| Expr::Var(p.name.clone(), f.line))
        .collect::<Vec<_>>();
    let value = exp.enter(at, &args)?;
    if required.is_some() && !exp.reached {
        return Err("E_CALLER unrelated".into());
    }
    f.body = vec![Stmt::Return {
        value: Some(value),
        line: f.line,
    }];
    Ok(f)
}

#[cfg(test)]
mod tests {
    use crate::context::delta_with_policy;

    fn run(expr: &str, key: &str, new: i64, policy: &str) -> Result<String, String> {
        let source = format!("fn free(premium: Bool, blocked: Bool, amount: Int, qty: Int) -> Bool:\n    return {expr}\n");
        delta_with_policy(&source, "free", key, new, Some(policy)).map(|d| d.report)
    }

    #[test]
    fn exact_region_includes_every_point_and_excludes_all_others() {
        let expr = "premium and amount >= 500";
        let policy = "premium=true,amount=300..499=>true";
        let report = run(expr, "amount>=500", 300, policy).unwrap();
        assert!(report.contains("scope=return cells=6"), "{report}");
        for bad in [
            "premium=true,amount=300..498=>true",
            "premium=true,amount=300..500=>true",
            "premium=false,amount=300..499=>true",
            "premium=true,amount=300..499=>false",
            "amount=300..499=>true",
            "same",
        ] {
            let error = run(expr, "amount>=500", 300, bad).unwrap_err();
            assert!(error.starts_with("E_PRESERVE "), "{error}");
        }
    }

    #[test]
    fn nested_guards_mask_some_inputs_and_other_axes_partition_independently() {
        let expr = "(premium and not blocked) and (amount >= 500 and qty > 2)";
        let policy = "premium=true,blocked=false,amount=300..499,qty=3..9223372036854775807=>true";
        assert!(run(expr, "amount>=500", 300, policy).is_ok());
        let bad = "premium=true,amount=300..499=>true";
        assert!(run(expr, "amount>=500", 300, bad)
            .unwrap_err()
            .starts_with("E_PRESERVE"));
        let hole = "premium and amount >= 500 and amount != 401";
        assert!(run(hole, "amount>=500", 300, bad)
            .unwrap_err()
            .contains("amount=401"));
        assert!(run("amount >= 500 and amount < 200", "amount>=500", 300, "same").is_ok());
    }

    #[test]
    fn inclusive_and_strict_integer_edges_in_both_directions() {
        for (expr, key, new, policy) in [
            ("amount > 500", "amount>500", 300, "amount=301..500=>true"),
            ("amount < 500", "amount<500", 300, "amount=300..499=>false"),
            ("amount <= 300", "amount<=300", 500, "amount=301..500=>true"),
            (
                "amount >= 300",
                "amount>=300",
                500,
                "amount=300..499=>false",
            ),
            (
                "premium or amount >= 500",
                "amount>=500",
                300,
                "premium=false,amount=300..499=>true",
            ),
            (
                "amount > 9223372036854775806",
                "amount>9223372036854775806",
                i64::MAX,
                "amount=9223372036854775807..9223372036854775807=>false",
            ),
        ] {
            run(expr, key, new, policy).unwrap();
        }
    }

    #[test]
    fn fail_closed_on_unsupported_code_invalid_policies_and_large_partitions() {
        for bad in [
            "",
            "amount=300..299=>true",
            "flag=true=>true",
            "amount=300..499,amount=300..499=>true",
            "amount=true=>true",
            "premium=1=>true",
            "amount=0..9223372036854775808=>true",
        ] {
            assert!(run("amount >= 500", "amount>=500", 300, bad)
                .unwrap_err()
                .starts_with("E_POLICY"));
        }
        let src = "fn f(x: Int) -> Bool:\n    print(x)\n    return x >= 5\n";
        let err = delta_with_policy(src, "f", "x>=5", 3, Some("same"))
            .err()
            .unwrap();
        assert!(err.starts_with("E_UNPROVEN"));
        let flags = (0..12).map(|i| format!("p{i}")).collect::<Vec<_>>();
        let decls = flags
            .iter()
            .map(|n| format!("{n}: Bool"))
            .collect::<Vec<_>>()
            .join(", ");
        let src = format!(
            "fn f(x: Int, {decls}) -> Bool:\n    return x >= 5 and {}\n",
            flags.join(" and ")
        );
        let err = delta_with_policy(&src, "f", "x>=5", 3, Some("same"))
            .err()
            .unwrap();
        assert!(err.contains("partition limit"), "{err}");
    }
}
