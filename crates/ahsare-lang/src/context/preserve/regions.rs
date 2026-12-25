//! Exact partition checks for a union of disjoint boxes and typed constant
//! leaves. A scalar branch has no calls, arithmetic or executable effects.
use super::{
    body, inputs, never, Axis, Expr, FnDecl, Formula, TypeAnn, UnaryOp, LIMIT, MAX_CELLS, UNKNOWN,
};

enum Tree {
    Constant(String),
    Condition(Formula, Box<Tree>, Box<Tree>),
    Boolean(Formula),
}

impl Tree {
    fn build(
        e: &Expr,
        ty: &TypeAnn,
        axes: &mut [Axis<'_>],
        fuel: &mut usize,
    ) -> Result<Self, String> {
        *fuel = fuel.checked_sub(1).ok_or(LIMIT)?;
        if *ty == TypeAnn::Bool {
            return Ok(Self::Boolean(Formula::compile(e, axes, fuel)?));
        }
        let value = match (ty, e) {
            (
                _,
                Expr::Cond {
                    cond,
                    then_expr,
                    else_expr,
                    ..
                },
            ) => {
                let mut test = (**cond).clone();
                normalize(&mut test, fuel)?;
                return Ok(Self::Condition(
                    Formula::compile(&test, axes, fuel)?,
                    Box::new(Self::build(then_expr, ty, axes, fuel)?),
                    Box::new(Self::build(else_expr, ty, axes, fuel)?),
                ));
            }
            (TypeAnn::Int64, Expr::IntLit(n, _)) => n.to_string(),
            (
                TypeAnn::Int64,
                Expr::Unary {
                    op: UnaryOp::Neg,
                    expr,
                    ..
                },
            ) => match **expr {
                Expr::IntLit(n, _) => n.checked_neg().ok_or(UNKNOWN)?.to_string(),
                _ => return Err(UNKNOWN.into()),
            },
            (TypeAnn::Str, Expr::StrLit(s, _)) => serde_json::json!(s).to_string(),
            _ => return Err("E_UNPROVEN expected constant Int or Str leaves".into()),
        };
        Ok(Self::Constant(value))
    }
    fn eval<'a>(&'a self, point: &[i64]) -> &'a str {
        match self {
            Self::Constant(s) => s,
            Self::Boolean(f) => {
                if f.eval(point) {
                    "true"
                } else {
                    "false"
                }
            }
            Self::Condition(f, a, b) => {
                if f.eval(point) {
                    a.eval(point)
                } else {
                    b.eval(point)
                }
            }
        }
    }
}

fn normalize(expr: &mut Expr, fuel: &mut usize) -> Result<(), String> {
    *fuel = fuel.checked_sub(1).ok_or(LIMIT)?;
    match expr {
        Expr::Unary {
            op: UnaryOp::Neg,
            expr: inner,
            line,
        } => {
            let Expr::IntLit(n, _) = **inner else {
                return Err(UNKNOWN.into());
            };
            *expr = Expr::IntLit(n.checked_neg().ok_or(UNKNOWN)?, *line);
        }
        Expr::Unary { expr: inner, .. } => normalize(inner, fuel)?,
        Expr::Binary { left, right, .. } => {
            normalize(left, fuel)?;
            normalize(right, fuel)?;
        }
        _ => {}
    }
    Ok(())
}

pub(in crate::context) fn literal(f: &FnDecl, value: &str) -> Result<String, String> {
    let bad = match f.return_type {
        Some(TypeAnn::Bool) => "E_REGION expected=Bool",
        Some(TypeAnn::Int64) => "E_REGION expected=Int",
        Some(TypeAnn::Str) => "E_REGION expected=StrLabel",
        _ => return Err(UNKNOWN.into()),
    };
    match f.return_type {
        Some(TypeAnn::Bool) => Ok(value.parse::<bool>().map_err(|_| bad)?.to_string()),
        Some(TypeAnn::Int64) => Ok(value.parse::<i64>().map_err(|_| bad)?.to_string()),
        Some(TypeAnn::Str) => {
            let text: String = serde_json::from_str(value).map_err(|_| bad)?;
            if text.len() > 256
                || text
                    .chars()
                    .any(|c| !c.is_alphanumeric() && !matches!(c, '-' | '_' | '.'))
            {
                return Err(bad.into());
            }
            Ok(serde_json::json!(text).to_string())
        }
        _ => Err(UNKNOWN.into()),
    }
}

pub(in crate::context) fn verify(old: &FnDecl, new: &FnDecl, spec: &str) -> Result<(), String> {
    if old.params != new.params || old.return_type != new.return_type {
        return Err(UNKNOWN.into());
    }
    let ty = old.return_type.as_ref().ok_or(UNKNOWN)?;
    let mut axes = inputs(old)?;
    let mut fuel = 512;
    let a = Tree::build(body(old)?, ty, &mut axes, &mut fuel)?;
    let b = Tree::build(body(new)?, ty, &mut axes, &mut fuel)?;
    let mut boxes = Vec::new();
    if spec != "same" {
        for item in spec.split('|') {
            let (region, result) = item.split_once("=>").ok_or("E_REGION")?;
            let mut limits = vec![None; axes.len()];
            for (name, _, lo, hi) in never::region(old, region)? {
                let i = axes.iter().position(|a| a.name == name).ok_or("E_REGION")?;
                let axis = &mut axes[i];
                if axis.boolean {
                    axis.starts.insert(1);
                } else {
                    axis.starts.insert(lo);
                    axis.cut_after(hi);
                }
                limits[i] = Some((lo, hi));
            }
            boxes.push((limits, literal(old, result)?));
        }
    }
    let mut cells = 1;
    let mut samples = Vec::new();
    for axis in &axes {
        cells *= axis.starts.len();
        if cells > MAX_CELLS {
            return Err(LIMIT.into());
        }
        let mut cuts: Vec<_> = axis.starts.iter().copied().collect();
        if !axis.boolean {
            let i = cuts.partition_point(|&x| x <= 0) - 1;
            cuts[i] = 0;
        }
        samples.push(cuts);
    }
    let mut point = vec![0; axes.len()];
    let mut mismatch = None;
    for mut cell in 0..cells {
        for (x, cuts) in point.iter_mut().zip(&samples) {
            *x = cuts[cell % cuts.len()];
            cell /= cuts.len();
        }
        let show = || {
            axes.iter()
                .zip(&point)
                .map(|(a, &v)| format!("{}={}", a.name, a.show(v)))
                .collect::<Vec<_>>()
                .join(",")
        };
        let mut want = None;
        for (bounds, result) in &boxes {
            if bounds
                .iter()
                .zip(&point)
                .all(|(range, x)| range.is_none_or(|(lo, hi)| (lo..=hi).contains(x)))
                && want.replace(result.as_str()).is_some()
            {
                return Err(format!("E_OVERLAP {}", show()));
            }
        }
        let (before, after) = (a.eval(&point), b.eval(&point));
        if mismatch.is_none() && want.map_or(before != after, |v| v == before || v != after) {
            mismatch = Some(format!(
                "E_PRESERVE {} expected={} got={before}->{after}",
                show(),
                want.unwrap_or("same")
            ));
        }
    }
    mismatch.map_or(Ok(()), Err)
}

/// Derive a canonical interval cover from the truth table, then let the
/// ordinary preservation proof independently verify the emitted expression.
pub(in crate::context) fn simplify(f: &FnDecl) -> Result<String, String> {
    let mut axes = super::parameters(f)?;
    let test = Formula::compile(body(f)?, &mut axes, &mut 256)?;
    let mut number = None;
    let mut flag = None;
    for (i, axis) in axes.iter().enumerate() {
        let slot = if axis.boolean { &mut flag } else { &mut number };
        if slot.replace(i).is_some() {
            return Err("E_UNPROVEN simplify axes".into());
        }
    }
    let at = |bit: i64| {
        let mut point = vec![0; axes.len()];
        if let Some(i) = flag {
            point[i] = bit;
        }
        let Some(i) = number else {
            return test.eval(&point).to_string();
        };
        let name = axes[i].name;
        let mut start = None;
        let mut terms = Vec::new();
        for &lo in &axes[i].starts {
            point[i] = lo;
            if test.eval(&point) {
                start.get_or_insert(lo);
            } else if let Some(x) = start.take() {
                terms.push(if x == i64::MIN {
                    format!("{name} < {lo}")
                } else if x + 1 == lo {
                    format!("{name} == {x}")
                } else {
                    format!("{name} >= {x} and {name} < {lo}")
                });
            }
        }
        if let Some(x) = start {
            terms.push(if x == i64::MIN {
                "true".into()
            } else {
                format!("{name} >= {x}")
            });
        }
        if terms.is_empty() {
            "false".into()
        } else {
            terms.join(" or ")
        }
    };
    let (a, b) = (at(0), at(1));
    if a == b {
        return Ok(a);
    }
    let p = axes[flag.ok_or(UNKNOWN)?].name;
    Ok(match (a.as_str(), b.as_str()) {
        ("false", "true") => p.into(),
        ("true", "false") => format!("not {p}"),
        ("false", _) => format!("{p} and ({b})"),
        (_, "false") => format!("not {p} and ({a})"),
        ("true", _) => format!("not {p} or ({b})"),
        (_, "true") => format!("{p} or ({a})"),
        _ => format!("(not {p} and ({a})) or ({p} and ({b}))"),
    })
}

/// Portable decision table. Columns are checked input axes and rows are
/// values on their Cartesian product, with the first column varying fastest.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Table {
    pub axes: Vec<(String, bool, Vec<i64>)>,
    pub values: Vec<String>,
    pub result: String,
}

impl Table {
    fn validate(&self) -> Result<(), String> {
        if self.axes.len() > 32 {
            return Err(LIMIT.into());
        }
        let mut size = 1;
        for (_, flag, cuts) in &self.axes {
            if cuts.first() != Some(if *flag { &0 } else { &i64::MIN })
                || (*flag && cuts.iter().any(|n| *n > 1))
                || cuts.windows(2).any(|p| p[0] >= p[1])
            {
                return Err("E_TABLE".into());
            }
            size *= cuts.len();
            if size > MAX_CELLS {
                return Err(LIMIT.into());
            }
        }
        if self.values.len() != size {
            return Err("E_TABLE".into());
        }
        Ok(())
    }

    fn at(&self, point: &[i64]) -> &str {
        let mut index = 0;
        for ((_, _, cuts), x) in self.axes.iter().zip(point).rev() {
            index = index * cuts.len() + cuts.partition_point(|c| c <= x) - 1;
        }
        &self.values[index]
    }

    pub fn compare(&self, other: &Self, edges: bool) -> Result<Vec<serde_json::Value>, String> {
        self.validate()?;
        other.validate()?;
        if self.result != other.result || self.axes.len() != other.axes.len() {
            return Err("E_SIGNATURE".into());
        }
        let mut cells = 1;
        let mut columns = Vec::new();
        for ((name, flag, left), (id, b, right)) in self.axes.iter().zip(&other.axes) {
            if name != id || flag != b {
                return Err("E_SIGNATURE".into());
            }
            let mut cuts: std::collections::BTreeSet<i64> =
                left.iter().chain(right).copied().collect();
            if edges {
                if *flag {
                    cuts.insert(1);
                } else {
                    for &n in left.iter().chain(right) {
                        if let Some(low) = n.checked_sub(1) {
                            cuts.insert(low);
                        }
                        if let Some(high) = n.checked_add(1) {
                            cuts.insert(high);
                        }
                    }
                    cuts.extend([0, i64::MAX]);
                }
            }
            cells *= cuts.len();
            if cells > MAX_CELLS {
                return Err(LIMIT.into());
            }
            columns.push(cuts.into_iter().collect::<Vec<_>>());
        }
        let mut rows = Vec::new();
        let mut remaining = 4usize << 20;
        let mut point = vec![0; columns.len()];
        for mut i in 0..cells {
            for (p, cuts) in point.iter_mut().zip(&columns) {
                *p = cuts[i % cuts.len()];
                i /= cuts.len();
            }
            let a = self.at(&point);
            let b = other.at(&point);
            if edges || a != b {
                let args = self
                    .axes
                    .iter()
                    .zip(&point)
                    .map(|((name, flag, _), x)| {
                        let v = if *flag {
                            (*x != 0).to_string()
                        } else {
                            x.to_string()
                        };
                        format!("{name}={v}")
                    })
                    .collect::<Vec<_>>()
                    .join(",");
                remaining = remaining
                    .checked_sub(args.len() + a.len() + b.len() + 64)
                    .ok_or(LIMIT)?;
                rows.push(serde_json::json!({"input":args,"before":a,"after":b}));
            }
        }
        Ok(rows)
    }
}

pub(in crate::context) fn table(f: &FnDecl) -> Result<Table, String> {
    let mut axes = inputs(f)?;
    let ty = f.return_type.as_ref().ok_or(UNKNOWN)?;
    let tree = Tree::build(body(f)?, ty, &mut axes, &mut 512)?;
    let columns: Vec<_> = axes
        .into_iter()
        .map(|a| {
            (
                a.name.to_owned(),
                a.boolean,
                a.starts.into_iter().collect::<Vec<_>>(),
            )
        })
        .collect();
    let mut size = 1;
    for (_, _, cuts) in &columns {
        size *= cuts.len();
        if size > MAX_CELLS {
            return Err(LIMIT.into());
        }
    }
    let mut values = Vec::new();
    let mut point = vec![0; columns.len()];
    let mut remaining = 4usize << 20;
    for mut i in 0..size {
        for (x, (_, _, cuts)) in point.iter_mut().zip(&columns) {
            *x = cuts[i % cuts.len()];
            i /= cuts.len();
        }
        let value = tree.eval(&point);
        remaining = remaining.checked_sub(value.len()).ok_or(LIMIT)?;
        values.push(value.to_owned());
    }
    Ok(Table {
        axes: columns,
        values,
        result: crate::check_report::type_name(ty),
    })
}
