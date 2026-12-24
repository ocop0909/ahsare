//! Compact, static answers and revision-bound changes for a single Ahsare source.
//! Neither operation runs user code or opens imports.
use crate::ast::{BinOp, Expr, FnDecl, Program, TypeAnn};
use crate::{check_report, checker, desugar, effects, lexer, parser, LangError};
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
fn threshold(e: &mut Expr) -> Option<(String, &mut i64, usize)> {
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
    Some((format!("{id}{}{n}", op.as_str()), n, *line))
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
    let p = checked(source)?;
    let at = target(&p, name)?;
    let changes = effects::analyze_changes(&p);
    let show = |f: &FnDecl| signature(&p, f, &changes[&f.name].lent);
    let mut out = format!("{} {}", revision(source), show(&p.functions[at]));
    let mut calls = BTreeSet::new();
    let mut callers = BTreeSet::new();
    let mut rules = Vec::new();
    for (i, f) in p.functions.iter().enumerate() {
        if desugar::generated_fn(&f.name) {
            continue;
        }
        desugar::walk_stmts(&mut f.body.clone(), &mut |e| {
            if i == at {
                if let Some((key, _, _)) = threshold(e) {
                    rules.push(key)
                }
            }
            if let Expr::Call { name: callee, .. } = e {
                if i == at {
                    calls.insert(callee.clone());
                }
                if callee == name {
                    callers.insert(f.name.clone());
                }
            }
        });
    }
    let mut extra = Vec::new();
    if !rules.is_empty() {
        extra.push(format!("thresholds {}", rules.join(" ")))
    }
    if !callers.is_empty() {
        extra.push(format!(
            "called-by {}",
            callers.into_iter().collect::<Vec<_>>().join(" ")
        ))
    }
    for f in &p.functions {
        if f.name != name && !desugar::generated_fn(&f.name) && calls.contains(&f.name) {
            extra.push(format!("calls {}", show(f)));
        }
    }
    let mut omitted = 0;
    for row in extra {
        if out.len() + 1 + row.len() <= budget {
            out.push('\n');
            out.push_str(&row);
        } else {
            omitted += 1
        }
    }
    if omitted > 0 {
        out.push_str(&format!("\nomitted {omitted}"))
    }
    if out.len() > budget {
        return Err(format!("E_BUDGET need={}", out.len()));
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
    if new < 0 {
        return Err("E_RANGE".into());
    }
    let mut expected = checked(source)?;
    let at = target(&expected, name)?;
    let mut hits = Vec::new();
    desugar::walk_stmts(&mut expected.functions[at].body, &mut |e| {
        if let Some((address, n, line)) = threshold(e) {
            if address == key {
                hits.push((*n, line));
                *n = new;
            }
        }
    });
    let (old, line) = match hits.as_slice() {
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
        if !matches!(checked(&candidate),Ok(ref p) if *p == expected) {
            continue;
        }
        let revision = revision(source);
        let shift = i128::from(key.contains('>') && !key.contains('=') || key.contains("<="));
        let lo = i128::from(old.min(new)) + shift;
        let hi = i128::from(old.max(new)) + shift - 1;
        let report = format!(
            "{revision} {name} {key} -> {new} L{line} predicate-diff=[{lo},{hi}] ast=1 checked"
        );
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
