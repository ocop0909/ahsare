//! Infer one finite interval (or its complement). Both transitions must
//! have been observed. Every possible boundary lies in one of two gaps.
use super::{BTreeSet, FnDecl, Input, TypeAnn, Witness};

pub(super) fn candidates(f: &FnDecl, cases: &[Witness]) -> Result<BTreeSet<String>, String> {
    let [p] = f.params.as_slice() else {
        return Err("E_RANGE need one Int".into());
    };
    if p.ty != Some(TypeAnn::Int64) {
        return Err("E_RANGE need one Int".into());
    }
    let mut points = Vec::new();
    for row in cases {
        let Input::Int(n) = row.inputs[&p.name] else {
            return Err("E_CASE".into());
        };
        points.push((n, row.expected));
    }
    points.sort_unstable();
    let transitions: Vec<_> = points
        .windows(2)
        .filter(|w| w[0].1 != w[1].1)
        .map(|w| (i128::from(w[0].0) + 1, i128::from(w[1].0)))
        .collect();
    if transitions.len() < 2 {
        return Err("E_CASE need both transitions".into());
    }
    let &[(a, b), (c, d)] = transitions.as_slice() else {
        return Err("E_NO_RULE".into());
    };
    let x = &p.name;
    let rule = |lo, hi| {
        if points[0].1 {
            format!("{x} < {lo} or {x} >= {hi}")
        } else {
            format!("{x} >= {lo} and {x} < {hi}")
        }
    };
    let lo = a + (b - a) / 2;
    let hi = c + (d - c) / 2;
    let mut out = BTreeSet::from([rule(lo, hi)]);
    if b - a >= d - c && a < b {
        out.insert(rule(lo + 1, hi));
    } else if c < d {
        out.insert(rule(lo, hi + 1));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use crate::context::{case_table, draft, DraftMode};
    fn solve(table: &str) -> Result<String, String> {
        let rows = case_table(table)?;
        let refs = rows.iter().map(String::as_str).collect::<Vec<_>>();
        draft(
            "fn allowed(n: Int) -> Bool:\n    return ?\n",
            &refs,
            false,
            DraftMode::Range,
        )
    }
    #[test]
    fn both_edges_and_their_complement() {
        assert_eq!(
            solve("n;121=>false;18=>true;17=>false;120=>true").unwrap(),
            "n >= 18 and n < 121"
        );
        assert_eq!(
            solve("n;-2=>true;-1=>false;1=>false;2=>true").unwrap(),
            "n < -1 or n >= 2"
        );
        assert_eq!(
            solve("n;-1=>false;0=>true;1=>false").unwrap(),
            "n >= 0 and n < 1"
        );
        assert_eq!(
            solve("n;16=>false;18=>true;120=>true;121=>false").unwrap(),
            "ask n=17"
        );
        assert_eq!(
            solve("n;17=>false;18=>true;120=>true;122=>false").unwrap(),
            "ask n=121"
        );
        assert_eq!(
            solve("n;1=>false;2=>true;3=>false;4=>true").unwrap_err(),
            "E_NO_RULE"
        );
        assert!(solve("n;1=>false;2=>true")
            .unwrap_err()
            .starts_with("E_CASE"));
    }
}
