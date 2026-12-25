//! Typed goal lowering. The caller still reparses the entire edited project.
use super::{
    decision, replace, Decision, Edit, FnDecl, Node, ProjectModule, Sources, Stmt, TypeAnn,
};
use crate::ast::{BinOp, Expr};
use crate::context::resolve_id;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

const BAD: &str = "E_GOAL expected the same field and operator with a new nonnegative cutoff";

pub(super) fn lower(m: &ProjectModule<'_>, name: &str, desired: &str) -> Result<String, String> {
    let d = Decision::read(&m.program, m.own(name)?).ok_or(BAD)?;
    for op in [">=", "<=", ">", "<"] {
        let prefix = format!("{}{op}", d.field);
        let Some(old) = d.comparison.strip_prefix(&prefix) else {
            continue;
        };
        let number = |s: &str| s.parse::<i64>().ok().filter(|x| *x >= 0).ok_or(BAD);
        let a = number(old)?;
        let b = number(desired.strip_prefix(&prefix).ok_or(BAD)?)?;
        if a == b {
            return Err("E_UNCHANGED".into());
        }
        let (lo, hi) = if matches!(op, ">" | "<=") {
            (a.min(b) + 1, a.max(b))
        } else {
            (a.min(b), a.max(b) - 1)
        };
        let rises = matches!(op, ">" | ">=") == (b < a);
        let guard = d
            .guard
            .map(|(flag, active)| format!("{flag}={active},"))
            .unwrap_or_default();
        return Ok(format!("{guard}{}={lo}..{hi}=>{rises}", d.field));
    }
    Err(BAD.into())
}

pub(super) fn render(
    m: &ProjectModule<'_>,
    node: &Node,
    id: &str,
    expression: &str,
    kind: &'static str,
) -> Result<Edit, String> {
    let (path, name) = node;
    let f = &m.program.functions[m.own(name)?];
    let [Stmt::Return { line, .. }] = f.body.as_slice() else {
        return Err("E_RETURN".into());
    };
    let (owner, line) = m.bundle.locate(*line);
    if owner != path || line == 0 {
        return Err("E_RETURN".into());
    }
    let old = m.files[path].lines().nth(line - 1).ok_or("E_RETURN")?;
    let code = old.split('#').next().unwrap_or("").trim_end();
    let expr = code
        .trim_start()
        .strip_prefix("return ")
        .ok_or("E_RETURN")?
        .trim_start();
    if expr.is_empty() || expr == expression {
        return Err("E_UNCHANGED".into());
    }
    let new = format!(
        "{}{}{}",
        &code[..code.len() - expr.len()],
        expression,
        &old[code.len()..]
    );
    Ok(Edit {
        id: id.into(),
        path: path.clone(),
        line,
        kind,
        old: old.into(),
        new,
    })
}

pub(super) fn inherit(
    m: &ProjectModule<'_>,
    node: &Node,
    id: &str,
    spec: &str,
) -> Result<Edit, String> {
    let parent = spec.strip_prefix("@id:").ok_or("E_PARENT")?;
    let (file, name) = resolve_id(m.files, parent)?;
    if file != node.0 || name == node.1 {
        return Err("E_PARENT expected another local ID".into());
    }
    let a = decision(m, &node.1)?;
    let b = decision(m, &name)?;
    if a.return_type != Some(TypeAnn::Bool)
        || a.params != b.params
        || a.return_type != b.return_type
    {
        return Err("E_PARENT signature".into());
    }
    let params = a
        .params
        .iter()
        .map(|p| p.name.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    render(m, node, id, &format!("{name}({params})"), "inherit")
}

const FORM: &str = "E_FORMULA expected one Int parameter and x*scale+offset";
pub(super) fn coefficients(f: &FnDecl) -> Result<(i64, i64), String> {
    let [p] = f.params.as_slice() else {
        return Err(FORM.into());
    };
    if p.ty != Some(TypeAnn::Int64) || f.return_type != Some(TypeAnn::Int64) {
        return Err(FORM.into());
    }
    let [Stmt::Return {
        value: Some(expr), ..
    }] = f.body.as_slice()
    else {
        return Err(FORM.into());
    };
    let (mul, offset) = match expr {
        Expr::Binary {
            left,
            op: BinOp::Add,
            right,
            ..
        } => match **right {
            Expr::IntLit(n, _) => (left.as_ref(), n),
            _ => return Err(FORM.into()),
        },
        e => (e, 0),
    };
    let (x, scale) = match mul {
        Expr::Binary {
            left,
            op: BinOp::Mul,
            right,
            ..
        } => match **right {
            Expr::IntLit(n, _) => (left.as_ref(), n),
            _ => return Err(FORM.into()),
        },
        e => (e, 1),
    };
    if !matches!(x,Expr::Var(id,_) if *id==p.name) {
        return Err(FORM.into());
    }
    Ok((scale, offset))
}

pub(super) fn formula(
    m: &ProjectModule<'_>,
    node: &Node,
    id: &str,
    spec: &str,
) -> Result<Edit, String> {
    let name = &node.1;
    let f = &m.program.functions[m.own(name)?];
    if m.program.contracts.iter().any(|c| c.fn_name == *name) {
        return Err("E_UNPROVEN contracts".into());
    }
    let old = coefficients(f)?;
    let (spec, bounds) = match spec.split_once('@') {
        Some((expr, domain)) => (expr, Some(domain)),
        None => (spec, None),
    };
    let (scale, offset) = spec.split_once(',').ok_or(FORM)?;
    let number = |s: &str| s.parse::<i64>().ok().filter(|n| *n >= 0).ok_or(FORM);
    let next = (number(scale)?, number(offset)?);
    if let Some(domain) = bounds {
        let (lo, hi) = domain.split_once("..").ok_or(FORM)?;
        let lo = lo.parse::<i64>().map_err(|_| FORM)?;
        let hi = hi.parse::<i64>().map_err(|_| FORM)?;
        if lo > hi {
            return Err(FORM.into());
        }
        // Both primitive operations are monotone on this inclusive domain.
        for x in [lo, hi] {
            x.checked_mul(next.0)
                .and_then(|n| n.checked_add(next.1))
                .ok_or_else(|| format!("E_OVERFLOW {}={x}", f.params[0].name))?;
        }
    }
    if next == old {
        return Err("E_UNCHANGED".into());
    }
    let expression = format!("{} * {} + {}", f.params[0].name, next.0, next.1);
    let edit = render(
        m,
        node,
        id,
        &expression,
        if bounds.is_some() {
            "bounded_formula"
        } else {
            "formula"
        },
    )?;
    let mut after = m.files.clone();
    replace(after.get_mut(&node.0).ok_or(FORM)?, &edit)?;
    let candidate = ProjectModule::load(&node.0, &after, &mut (64 << 20))?;
    if coefficients(&candidate.program.functions[candidate.own(name)?])? != next {
        return Err(FORM.into());
    }
    Ok(edit)
}

pub(super) fn id_of(m: &ProjectModule<'_>, node: &Node) -> Result<String, String> {
    let f = &m.program.functions[m.own(&node.1)?];
    let line = m.bundle.locate(f.line).1;
    let id = line
        .checked_sub(2)
        .and_then(|i| m.files[&node.0].lines().nth(i))
        .and_then(|row| row.strip_prefix("# @id "))
        .map(str::trim)
        .ok_or("E_REPAIR caller needs @id")?;
    if resolve_id(m.files, id)? != *node {
        return Err("E_ID".into());
    }
    Ok(id.into())
}

/// Shortest static call path, including aliases across admitted files.
pub fn origin(files: &Sources, from: &str, to: &str) -> Result<Vec<String>, String> {
    let start = resolve_id(files, from)?;
    let end = resolve_id(files, to)?;
    let mut seen = BTreeSet::from([start.clone()]);
    let mut todo = VecDeque::from([start.clone()]);
    let mut previous = BTreeMap::new();
    let mut graphs = BTreeMap::new();
    let mut remaining = 256 << 20;
    while let Some(node) = todo.pop_front() {
        if node == end {
            let mut cursor = &node;
            let mut path = Vec::new();
            loop {
                path.push(format!("{}:{}", cursor.0, cursor.1));
                if cursor == &start {
                    break;
                }
                cursor = &previous[cursor];
            }
            path.reverse();
            return Ok(path);
        }
        if !graphs.contains_key(&node.0) {
            graphs.insert(
                node.0.clone(),
                ProjectModule::load(&node.0, files, &mut remaining)?.graph(),
            );
        }
        for dest in graphs[&node.0].calls.get(&node.1).into_iter().flatten() {
            if seen.insert(dest.clone()) {
                previous.insert(dest.clone(), node.clone());
                todo.push_back(dest.clone());
            }
        }
    }
    Err("E_UNRELATED".into())
}
