//! Exact search over a bounded family of Boolean functions. We only need
//! two distinct behaviours to establish ambiguity. Never sample thresholds
//! to decide uniqueness: each template represents a whole interval.
use super::{BTreeSet, FnDecl, Input, TypeAnn, Witness};

#[derive(Clone, Copy)]
struct Flag<'a> {
    name: &'a str,
    negated: bool,
}

impl Flag<'_> {
    fn value(self, row: &Witness) -> bool {
        let Input::Bool(b) = row.inputs[self.name] else {
            unreachable!("typed example")
        };
        b != self.negated
    }

    fn text(self) -> String {
        if self.negated {
            format!("not {}", self.name)
        } else {
            self.name.into()
        }
    }
}

// For 'and', a false flag forces false. For 'or', a true flag forces
// true. Otherwise the integer test alone determines the row's result.
fn thresholds(
    rows: &[Witness],
    field: &str,
    guard: Option<(Flag<'_>, bool)>,
    rising: bool,
) -> Option<(i128, i128)> {
    // MIN would be a constant decision. A wider bound handles MAX + 1.
    let mut lo = i128::from(i64::MIN) + 1;
    let mut hi = i128::from(i64::MAX);
    for row in rows {
        if let Some((flag, forced)) = guard {
            if flag.value(row) == forced {
                if row.expected != forced {
                    return None;
                }
                continue;
            }
        }
        let Input::Int(x) = row.inputs[field] else {
            unreachable!("typed example")
        };
        if row.expected == rising {
            hi = hi.min(i128::from(x));
        } else {
            lo = lo.max(i128::from(x) + 1);
        }
    }
    (lo <= hi).then_some((lo, hi))
}

pub(super) fn candidates(f: &FnDecl, rows: &[Witness]) -> Result<BTreeSet<String>, String> {
    if !rows.iter().any(|r| r.expected) || !rows.iter().any(|r| !r.expected) {
        return Err("E_CASE need true and false".into());
    }
    let mut flags = Vec::new();
    let mut fields = Vec::new();
    for p in &f.params {
        match p.ty {
            Some(TypeAnn::Bool) => {
                for negated in [false, true] {
                    flags.push(Flag {
                        name: &p.name,
                        negated,
                    });
                }
            }
            Some(TypeAnn::Int64) => fields.push(p.name.as_str()),
            _ => return Err("E_UNPROVEN expected Bool or Int".into()),
        }
    }
    let mut out = BTreeSet::new();
    for flag in &flags {
        if rows.iter().all(|r| flag.value(r) == r.expected) {
            out.insert(flag.text());
            if out.len() == 2 {
                return Ok(out);
            }
        }
    }
    // Consider each pair once, in declaration order. Both operands must
    // be essential, so repeated names and constant rules are excluded.
    for (i, a) in flags.iter().enumerate() {
        for b in &flags[i + 1..] {
            if a.name == b.name {
                continue;
            }
            for (op, forced) in [("and", false), ("or", true)] {
                if rows.iter().all(|r| {
                    let result = if a.value(r) == forced {
                        forced
                    } else {
                        b.value(r)
                    };
                    result == r.expected
                }) {
                    out.insert(format!("{} {op} {}", a.text(), b.text()));
                    if out.len() == 2 {
                        return Ok(out);
                    }
                }
            }
        }
    }
    let guards = flags
        .iter()
        .flat_map(|&flag| [Some((flag, false)), Some((flag, true))]);
    for guard in std::iter::once(None).chain(guards) {
        let prefix = match guard {
            None => String::new(),
            Some((flag, forced)) => {
                let op = if forced { "or" } else { "and" };
                format!("{} {op} ", flag.text())
            }
        };
        for field in &fields {
            for (op, rising) in [(">=", true), ("<", false)] {
                let Some((lo, hi)) = thresholds(rows, field, guard, rising) else {
                    continue;
                };
                // Adjacent candidates make the verifier return exactly the
                // point splitting the interval. Probe near observed values
                // for open-ended ranges instead of asking about enormous sums.
                let mid = if lo == i128::from(i64::MIN) + 1 {
                    (hi - 1).min(0).max(lo)
                } else if hi == i128::from(i64::MAX) {
                    lo.max(0).min(hi - 1).max(lo)
                } else {
                    lo + (hi - lo) / 2
                };
                out.insert(format!("{prefix}{field} {op} {mid}"));
                if lo < hi {
                    out.insert(format!("{prefix}{field} {op} {}", mid + 1));
                }
                if out.len() > 1 {
                    return Ok(out);
                }
            }
        }
    }
    if out.is_empty() {
        return Err("E_NO_RULE".into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::super::infer_rule;

    const ONE: &str = "fn allowed(total: Int) -> Bool:\n    return ?\n";

    #[test]
    fn exact_boundary_or_a_question_never_a_sampled_guess() {
        let cases = ["total=299=>false", "total=301=>true"];
        assert_eq!(infer_rule(ONE, &cases, false).unwrap(), "ask total=300");
        assert_eq!(
            infer_rule(ONE, &cases, true).unwrap_err(),
            "E_AMBIGUOUS ask total=300"
        );
        for (answer, k) in [("total=300=>true", 300), ("total=300=>false", 301)] {
            let rule = infer_rule(ONE, &[answer, cases[1], cases[0]], false).unwrap();
            assert_eq!(rule, format!("total >= {k}"));
        }
        let wide = ["total=0=>false", "total=100=>true"];
        assert_eq!(infer_rule(ONE, &wide, false).unwrap(), "ask total=50");
    }

    #[test]
    fn guarded_and_boolean_rules_need_evidence() {
        let src = "fn ship(premium: Bool, total: Int) -> Bool:\n    return ?\n";
        let a = "premium=true,total=299=>false";
        let b = "premium=true,total=300=>true";
        let c = "premium=false,total=300=>false";
        assert!(infer_rule(src, &[a, b], false)
            .unwrap()
            .starts_with("ask premium=false,"));
        assert_eq!(
            infer_rule(src, &[a, b, c], false).unwrap(),
            "premium and total >= 300"
        );
        let flags = "fn allowed(valid: Bool, blocked: Bool) -> Bool:\n    return ?\n";
        let rows = [
            "valid=false,blocked=false=>false",
            "valid=true,blocked=false=>true",
            "valid=true,blocked=true=>false",
        ];
        assert_eq!(
            infer_rule(flags, &rows, false).unwrap(),
            "valid and not blocked"
        );
    }

    #[test]
    fn signed_bounds_and_inconsistent_examples() {
        for k in [i64::MIN + 1, -7, 0, i64::MAX] {
            let yes = format!("total={}=>true", k - 1);
            let no = format!("total={k}=>false");
            assert_eq!(
                infer_rule(ONE, &[&yes, &no], false).unwrap(),
                format!("total < {k}")
            );
        }
        let non_monotone = ["total=1=>true", "total=2=>false", "total=3=>true"];
        assert_eq!(
            infer_rule(ONE, &non_monotone, false).unwrap_err(),
            "E_NO_RULE"
        );
        for bad in [
            &["total=0=>true"][..],
            &["total=0=>true", "total=0=>false"],
            &[],
        ] {
            assert!(infer_rule(ONE, bad, false)
                .unwrap_err()
                .starts_with("E_CASE"));
        }
    }
}
