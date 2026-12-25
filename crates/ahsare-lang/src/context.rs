//! Compact, static answers and revision-bound changes for a single Ahsare source.
//! Standalone operations do not open imports. Project queries resolve imports
//! only from an explicitly supplied source map. Neither runs user code.
mod preserve;
pub use preserve::never;
pub use preserve::{Rejection, Witness};
mod project;
pub use project::intent;
use crate::ast::{BinOp, Expr, FnDecl, Program, TypeAnn};
use crate::{check_report, checker, desugar, effects, lexer, parser, LangError};
pub use project::{
    case_table, choices, compare, draft, impact, infer_rule, plan_fill, project_choices,
    project_draft, project_infer_rule, resolve_id, review, transfer, valid_id, CallGraph,
    DraftMode, Fill, ProjectModule, Reverse,
};
use std::collections::BTreeSet;

fn diagnostic(e: LangError) -> String {
    let (kind, _, line) = check_report::classify(&e);
    format!(
        "E_CHECK {kind} L{}",
        line.unwrap_or_else(checker::last_checked_line)
    )
}

fn checked(source: &str) -> Result<Program, String> {
    let p = lexer::lex(source)
        .and_then(|t| parser::parse(&t))
        .map_err(diagnostic)?;
    checker::check_program(&p).map_err(diagnostic)?;
    Ok(p)
}

/// Direct calls between named functions of a checked standalone module.
/// A failure means callers are unknown, never that the module has no calls.
pub fn local_calls(
    source: &str,
) -> Result<std::collections::BTreeMap<String, BTreeSet<String>>, String> {
    let mut p = checked(source)?;
    let names: BTreeSet<_> = p
        .functions
        .iter()
        .filter(|f| !desugar::generated_fn(&f.name))
        .map(|f| f.name.clone())
        .collect();
    let mut graph = std::collections::BTreeMap::new();
    for f in &mut p.functions {
        if names.contains(&f.name) {
            let mut calls = BTreeSet::new();
            desugar::walk_stmts(&mut f.body, &mut |e| {
                if let Expr::Call { name, .. } = e {
                    if names.contains(name.as_str()) {
                        calls.insert(name.clone());
                    }
                }
            });
            graph.insert(f.name.clone(), calls);
        }
    }
    Ok(graph)
}

fn target(p: &Program, name: &str) -> Result<usize, String> {
    let mut found = p
        .functions
        .iter()
        .enumerate()
        .filter(|(_, f)| f.name == name && !desugar::generated_fn(name));
    let (i, _) = found.next().ok_or("E_NAME")?;
    if found.next().is_some() {
        return Err("E_AMBIGUOUS".into());
    }
    Ok(i)
}

fn revision(source: &str) -> String {
    blake3::hash(source.as_bytes()).to_hex()[..16].to_string()
}

// Match just a comparison with an integer literal on its right. In particular,
// a constant in arithmetic or a string is never an addressable threshold.
fn threshold(e: &mut Expr) -> Option<(String, &mut i64, usize, BinOp)> {
    let Expr::Binary {
        left, op, right, ..
    } = e
    else {
        return None;
    };
    if !matches!(op, BinOp::Ge | BinOp::Gt | BinOp::Le | BinOp::Lt) {
        return None;
    }
    let (Expr::Var(id, _), Expr::IntLit(n, line)) = (&**left, &mut **right) else {
        return None;
    };
    Some((format!("{id}{}{n}", op.as_str()), n, *line, *op))
}

/// A whole decision that can be compared exactly over its typed inputs.
/// A guard is true for AND, false for OR. In the other branch the result
/// is independent of the comparison. Reject side effects and extra logic.
struct Decision {
    guard: Option<(String, bool)>,
    field: String,
    comparison: String,
}

impl Decision {
    fn read(p: &Program, at: usize) -> Option<Self> {
        let f = &p.functions[at];
        if f.return_type != Some(TypeAnn::Bool)
            || p.contracts.iter().any(|c| c.fn_name == f.name)
        {
            return None;
        }
        let [crate::ast::Stmt::Return { value: Some(expr), .. }] = f.body.as_slice() else {
            return None;
        };
        let typed = |id: &str, ty: TypeAnn| {
            f.params.iter().any(|a| a.name == id && a.ty.as_ref() == Some(&ty))
        };
        let (guard, test) = match expr {
            Expr::Binary { op: op @ (BinOp::And | BinOp::Or), left, right, .. } => {
                let (id, test) = match (&**left, &**right) {
                    (Expr::Var(id, _), other) | (other, Expr::Var(id, _)) => (id, other),
                    _ => return None,
                };
                if !typed(id, TypeAnn::Bool) {
                    return None;
                }
                (Some((id.clone(), *op == BinOp::And)), test)
            }
            _ => (None, expr),
        };
        let Expr::Binary { left, .. } = test else { return None };
        let Expr::Var(id, _) = &**left else { return None };
        if !typed(id, TypeAnn::Int64) {
            return None;
        }
        let mut test = test.clone();
        let (comparison, ..) = threshold(&mut test)?;
        Some(Self { guard, field: id.clone(), comparison })
    }

    fn selector(&self) -> String {
        match &self.guard {
            None => self.comparison.clone(),
            Some((name, active)) => {
                let join = if *active { "&" } else { "|" };
                format!("{name}{join}{}", self.comparison)
            }
        }
    }

    fn difference(&self, lo: i128, hi: i128, rises: bool) -> String {
        let guard = match &self.guard {
            Some((name, active)) => format!("{name}={active} "),
            None => String::new(),
        };
        let direction = if rises { "false->true" } else { "true->false" };
        format!("return {direction} iff {guard}{}=[{lo},{hi}] otherwise=same", self.field)
    }
}

fn signature(p: &Program, f: &FnDecl, lent: &[bool]) -> String {
    let ty = |t: &Option<TypeAnn>| {
        t.as_ref()
            .map(check_report::type_name)
            .unwrap_or_else(|| "?".into())
    };
    let params = f
        .params
        .iter()
        .zip(lent)
        .map(|(a, w)| format!("{}{}:{}", if *w { "!" } else { "" }, a.name, ty(&a.ty)))
        .collect::<Vec<_>>()
        .join(",");
    let mut s = format!(
        "{}({params})->{} uses=[{}]",
        f.name,
        ty(&f.return_type),
        f.capabilities.names().join(",")
    );
    if let Some(c) = p.contracts.iter().find(|c| c.fn_name == f.name) {
        for (key, lines) in [("requires", &c.requires), ("ensures", &c.ensures)] {
            for l in lines {
                s.push_str(&format!("\n{key} {}", l.text));
            }
        }
    }
    s
}

/// A byte ceiling also bounds ordinary token counts for byte-level BPE. The
/// target and its contracts are indivisible. Optional records are never cut.
pub fn describe(source: &str, name: &str, budget: usize) -> Result<String, String> {
    summarize(source, name, budget, 0)
}

/// Include the CLI newline when reporting the minimum successful request.
pub fn describe_line(source: &str, name: &str, budget: usize) -> Result<String, String> {
    summarize(source, name, budget, 1)
}

fn summarize(source: &str, name: &str, limit: usize, suffix: usize) -> Result<String, String> {
    let p = checked(source)?;
    let at = target(&p, name)?;
    summary(&p, at, &revision(source), limit, suffix, str::to_owned)
}

fn summary(
    p: &Program,
    at: usize,
    rev: &str,
    limit: usize,
    suffix: usize,
    display: impl Fn(&str) -> String,
) -> Result<String, String> {
    let name = &p.functions[at].name;
    let budget = limit.saturating_sub(suffix);
    let changes = effects::analyze_changes(p);
    let show = |f: &FnDecl| display(&signature(p, f, &changes[&f.name].lent));
    let mut out = format!("{rev} {}", show(&p.functions[at]));
    let decision = Decision::read(p, at);
    if let Some(rule) = &decision {
        out.push_str(&format!("\nrule {}", rule.selector()));
    }
    let mut calls = BTreeSet::new();
    let mut callers = BTreeSet::new();
    let mut rules = Vec::new();
    for (i, f) in p.functions.iter().enumerate() {
        if desugar::generated_fn(&f.name) {
            continue;
        }
        desugar::walk_stmts(&mut f.body.clone(), &mut |e| {
            if i == at {
                if let Some((key, ..)) = threshold(e) {
                    rules.push(key)
                }
            }
            if let Expr::Call { name: callee, .. } = e {
                if i == at {
                    calls.insert(callee.clone());
                }
                if *callee == *name {
                    callers.insert(display(&f.name));
                }
            }
        });
    }
    let mut extra = Vec::new();
    if decision.is_none() && !rules.is_empty() {
        extra.push(format!("thresholds {}", rules.join(" ")))
    }
    if !callers.is_empty() {
        extra.push(format!(
            "called-by {}",
            callers.into_iter().collect::<Vec<_>>().join(" ")
        ))
    }
    for f in &p.functions {
        if f.name != *name && !desugar::generated_fn(&f.name) && calls.contains(&f.name) {
            extra.push(format!("calls {}", show(f)));
        }
    }
    // Reserve room for the omission count before filling the remaining budget.
    // In particular, increasing the budget must never turn success into an error.
    let full = out.len() + extra.iter().map(|r| r.len() + 1).sum::<usize>();
    let mut omitted = extra.len();
    let reserve = if full <= budget || omitted == 0 {
        0
    } else {
        format!("\nomitted {omitted}").len()
    };
    let need = out.len() + reserve;
    if need > budget {
        return Err(format!("E_BUDGET need={}", need + suffix));
    }
    for row in extra {
        if out.len() + 1 + row.len() + reserve <= budget {
            out.push('\n');
            out.push_str(&row);
            omitted -= 1;
        }
    }
    if omitted > 0 {
        out.push_str(&format!("\nomitted {omitted}"));
    }
    Ok(out)
}

/// A checked candidate. The caller must compare the original again before writing.
pub struct Delta {
    /// Revision of the input.
    pub revision: String,
    /// Full text with one literal replaced.
    pub source: String,
    /// Compact preview, including the integer interval on which the predicate differs.
    pub report: String,
}

/// Change one unique comparison in the selected function. Reparse and compare
/// the entire program to the intended AST, including contracts and examples.
pub fn delta(source: &str, name: &str, key: &str, new: i64) -> Result<Delta, String> {
    delta_with_policy(source, name, key, new, None)
}

/// When specified, prove the exact return change before exposing a candidate.
pub fn delta_with_policy(
    source: &str,
    name: &str,
    key: &str,
    new: i64,
    policy: Option<&str>,
) -> Result<Delta, String> {
    change(source, name, key, new, revision(source), policy, checked).map_err(|e| e.message)
}

fn change(
    source: &str,
    name: &str,
    key: &str,
    new: i64,
    revision: String,
    policy: Option<&str>,
    check: impl Fn(&str) -> Result<Program, String>,
) -> Result<Delta, Rejection> {
    if new < 0 {
        return Err("E_RANGE".into());
    }
    let mut expected = check(source)?;
    let at = target(&expected, name)?;
    let decision = Decision::read(&expected, at);
    if policy.is_some() && expected.contracts.iter().any(|c| c.fn_name == name) {
        return Err("E_UNPROVEN contracts".into());
    }
    let original = policy.map(|spec| (spec, expected.functions[at].clone()));
    let comparison = if key.contains(['&', '|']) {
        let rule = decision.as_ref().ok_or("E_GUARD")?;
        if rule.selector() != key {
            return Err("E_GUARD".into());
        }
        rule.comparison.as_str()
    } else {
        key
    };
    let mut hits = Vec::new();
    desugar::walk_stmts(&mut expected.functions[at].body, &mut |e| {
        if let Some((address, n, line, op)) = threshold(e) {
            if address == comparison {
                hits.push((*n, line, op));
                *n = new;
            }
        }
    });
    let (old, line, op) = match hits.as_slice() {
        [] => return Err("E_NO_MATCH".into()),
        [one] => *one,
        _ => return Err("E_AMBIGUOUS".into()),
    };
    if old == new {
        return Err("E_UNCHANGED".into());
    }
    let mut lines = source.split_inclusive('\n');
    let row = lines
        .nth(line.checked_sub(1).ok_or("E_LINE")?)
        .ok_or("E_LINE")?;
    let base = source.len() - lines.map(str::len).sum::<usize>() - row.len();
    let literal = old.to_string();
    let candidates = row.match_indices(&literal);
    // Refuse a crowded line instead of reparsing unboundedly many candidates.
    for (offset, _) in candidates.take(8) {
        let start = base + offset;
        let mut candidate = source.to_owned();
        candidate.replace_range(start..start + literal.len(), &new.to_string());
        if !matches!(check(&candidate),Ok(ref p) if *p == expected) {
            continue;
        }
        let shift = i128::from(matches!(op, BinOp::Gt | BinOp::Le));
        let lo = i128::from(old.min(new)) + shift;
        let hi = i128::from(old.max(new)) + shift - 1;
        let impact = if let Some((spec, old_fn)) = &original {
            preserve::prove(old_fn, &expected.functions[at], spec)?
        } else {
            match &decision {
                Some(rule) => {
                    let rises = (new < old) == matches!(op, BinOp::Ge | BinOp::Gt);
                    rule.difference(lo, hi, rises)
                }
                None => format!("int-diff=[{lo},{hi}] return=unknown"),
            }
        };
        let report = format!("{revision} {name} {key} -> {new} L{line} ast=1 checked {impact}");
        return Ok(Delta {
            revision,
            source: candidate,
            report,
        });
    }
    Err("E_LITERAL use plain decimal".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn signatures_and_contracts_are_atomic() {
        let src = include_str!("../../../examples/contracts.ahs");
        let text = describe(src, "clamp", 512).unwrap();
        assert!(text.contains("requires lo <= hi"), "{text}");
        assert!(text.contains("ensures result"), "{text}");
        assert!(text.contains("called-by main"), "{text}");
        assert!(!text.contains("return lo"));
        assert!(describe(src, "clamp", 20)
            .unwrap_err()
            .starts_with("E_BUDGET"));
        assert_eq!(describe(src, "missing", 512).unwrap_err(), "E_NAME");
    }

    #[test]
    fn transitive_argument_changes_and_direct_callees() {
        let src = "fn fill(xs: List):\n    xs.push(7)\nfn more(xs: List):\n    fill(xs)\n";
        let text = describe(src, "more", 256).unwrap();
        assert!(text.contains("more(!xs:List)"), "{text}");
        assert!(text.contains("calls fill(!xs:List)"), "{text}");
    }

    #[test]
    fn budgets_preserve_complete_records() {
        let src = "fn f(x: Int) -> Bool:\n    return x >= 50\nfn g():\n    print(f(1))\n";
        let full = describe(src, "f", 1024).unwrap();
        let min = full.split("\ncalled-by").next().unwrap().len() + "\nomitted 1".len();
        assert_eq!(
            describe_line(src, "f", min).unwrap_err(),
            format!("E_BUDGET need={}", min + 1)
        );
        assert_eq!(describe_line(src, "f", min + 1).unwrap().len(), min);
        for budget in min..full.len() {
            let partial = describe(src, "f", budget).unwrap();
            assert!(partial.len() <= budget);
            assert!(partial.contains("\nomitted "));
        }
        assert_eq!(describe(src, "f", full.len()).unwrap(), full);
    }

    #[test]
    fn guard_is_part_of_the_request() {
        let src = "fn free(premium: Bool, amount: Int) -> Bool:\n    return premium and amount >= 500\n";
        let key = "premium&amount>=500";
        assert!(describe(src, "free", 200).unwrap().contains(key));
        let change = delta(src, "free", key, 300).unwrap();
        assert!(change.report.contains("false->true iff premium=true amount=[300,499] otherwise=same"));
        let other = src.replace(" and ", " or ");
        assert_eq!(delta(&other, "free", key, 300).err().unwrap(), "E_GUARD");
        let change = delta(&other, "free", "premium|amount>=500", 700).unwrap();
        assert!(change.report.contains("true->false iff premium=false amount=[500,699]"));
        let complex = src.replace("return", "print(1)\n    return");
        assert!(delta(&complex, "free", key, 300).is_err());
        assert!(delta(&complex, "free", "amount>=500", 300).unwrap().report.contains("return=unknown"));
    }

    #[test]
    fn ambiguity_and_boundaries() {
        let src = "fn f(x: Int) -> Bool:\n    return x > 500 and x > 500\n";
        assert_eq!(delta(src, "f", "x>500", 300).err().unwrap(), "E_AMBIGUOUS");
        assert!(delta(src, "f", "x>=500", 300).is_err());
        for (op, range) in [
            (">", "[301,500]"),
            ("<=", "[301,500]"),
            (">=", "[300,499]"),
            ("<", "[300,499]"),
        ] {
            let src=format!("fn f(x: Int) -> Bool:\n    return x {op} 500\nfn g(x: Int) -> Bool:\n    return x {op} 500\n");
            let change = delta(&src, "f", &format!("x{op}500"), 300).unwrap();
            assert!(change.report.contains(range));
            assert_eq!(change.source, src.replacen("500", "300", 1));
        }
    }
}
