//! Project-wide exclusions for checked Boolean decisions. Both the expression
//! and all rule predicates are constant on every region we visit.
use super::{body, parameters, Axis, Formula, MAX_CELLS};
use crate::context::{resolve_id, valid_id, Delta, ProjectModule};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

type Sources = BTreeMap<String, String>;
pub const FILE: &str = "ahsare.never";
pub const MAX_BYTES: usize = 65536;
const LIMIT: &str = "E_LIMIT never";
const BAD: &str = "E_NEVER_RULE";

#[derive(Clone, Serialize)]
pub struct Rule {
    pub line: usize,
    pub id: String,
    pub when: String,
    pub forbidden: bool,
}

impl Rule {
    fn text(&self) -> String {
        format!("never @id:{} {}=>{}", self.id, self.when, self.forbidden)
    }
}

/// The manifest is data, never source code. Comments occupy their own lines.
pub fn parse(text: &str) -> Result<Vec<Rule>, String> {
    if text.len() > MAX_BYTES {
        return Err(LIMIT.into());
    }
    let mut rules = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let invalid = || format!("{BAD} L{}", i + 1);
        let mut words = line.split_whitespace();
        if words.next() != Some("never") {
            return Err(invalid());
        }
        let id = words
            .next()
            .and_then(|w| w.strip_prefix("@id:"))
            .filter(|s| valid_id(s))
            .ok_or_else(invalid)?;
        let (when, value) = words
            .next()
            .and_then(|s| s.split_once("=>"))
            .ok_or_else(invalid)?;
        if words.next().is_some() || when.is_empty() {
            return Err(invalid());
        }
        rules.push(Rule {
            line: i + 1,
            id: id.into(),
            when: when.into(),
            forbidden: value.parse::<bool>().map_err(|_| invalid())?,
        });
        if rules.len() > 128 {
            return Err(LIMIT.into());
        }
    }
    if rules.is_empty() {
        return Err("E_NEVER_EMPTY".into());
    }
    Ok(rules)
}

type Bounds = Vec<(usize, i64, i64)>;

fn bounds(axes: &mut [Axis<'_>], spec: &str, exact: bool) -> Result<Bounds, String> {
    let mut used = BTreeSet::new();
    let mut out = Vec::new();
    if spec == "*" && (!exact || axes.is_empty()) {
        return Ok(out);
    }
    for pair in spec.split(',') {
        let (name, field) = pair.split_once('=').ok_or(BAD)?;
        let i = axes.iter().position(|a| a.name == name).ok_or(BAD)?;
        if !used.insert(i) {
            return Err(BAD.into());
        }
        let axis = &mut axes[i];
        let number = |s: &str| s.parse::<i64>().map_err(|_| BAD);
        let (lo, hi) = if axis.boolean {
            let b = i64::from(field.parse::<bool>().map_err(|_| BAD)?);
            axis.starts.insert(1);
            (b, b)
        } else if let Some((a, b)) = field.split_once("..") {
            if exact || (a.is_empty() && b.is_empty()) {
                return Err(BAD.into());
            }
            (
                if a.is_empty() { i64::MIN } else { number(a)? },
                if b.is_empty() { i64::MAX } else { number(b)? },
            )
        } else {
            let x = number(field)?;
            (x, x)
        };
        if hi < lo {
            return Err(BAD.into());
        }
        // Boolean cuts are already {0, 1}. A cut after true would create
        // an empty third region outside the type's domain.
        if !axis.boolean {
            axis.starts.insert(lo);
            axis.cut_after(hi);
        }
        out.push((i, lo, hi));
    }
    if exact && out.len() != axes.len() {
        return Err("E_CASE signature".into());
    }
    Ok(out)
}

fn matches(input: &[i64], region: &Bounds) -> bool {
    region.iter().all(|&(i, a, b)| (a..=b).contains(&input[i]))
}

fn args(axes: &[Axis<'_>], values: &[i64]) -> String {
    if axes.is_empty() {
        return "*".into();
    }
    axes.iter()
        .zip(values)
        .map(|(axis, &n)| format!("{}={}", axis.name, axis.show(n)))
        .collect::<Vec<_>>()
        .join(",")
}

#[derive(Default, Serialize)]
pub struct Report {
    pub rules: usize,
    pub functions: usize,
    pub regions: usize,
    pub covered: usize,
    pub rows: Vec<String>,
}

impl Report {
    pub fn render(&self, json: bool) -> String {
        if json {
            return serde_json::json!(self).to_string();
        }
        if !self.rows.is_empty() {
            return self.rows.join("\n");
        }
        format!(
            "proved={} functions={} covered={}/{}",
            self.rules, self.functions, self.covered, self.regions
        )
    }
}

fn describe(axes: &[Axis<'_>], ranges: &[(i64, i64)]) -> String {
    let mut parts = Vec::new();
    for (axis, &(a, b)) in axes.iter().zip(ranges) {
        if (a, b)
            == if axis.boolean {
                (0, 1)
            } else {
                (i64::MIN, i64::MAX)
            }
        {
            continue;
        }
        let value = if a == b {
            axis.show(a)
        } else if a == i64::MIN {
            format!("..{b}")
        } else if b == i64::MAX {
            format!("{a}..")
        } else {
            format!("{a}..{b}")
        };
        parts.push(format!("{}={value}", axis.name));
    }
    if parts.is_empty() {
        "*".into()
    } else {
        parts.join(",")
    }
}

type Region = (bool, Vec<(i64, i64)>);

// Coalesce only touching boxes with the same result and identical spans
// on every other axis. Never bridge a covered cell or a different result.
fn compact(axes: &[Axis<'_>], mut regions: Vec<Region>) -> Vec<Region> {
    for i in 0..axes.len() {
        regions.sort_by(|(x, a), (y, b)| {
            x.cmp(y)
                .then_with(|| a[..i].cmp(&b[..i]))
                .then_with(|| a[i + 1..].cmp(&b[i + 1..]))
                .then_with(|| a[i].cmp(&b[i]))
        });
        let mut merged: Vec<Region> = Vec::new();
        for (result, span) in regions {
            if let Some((prev, last)) = merged.last_mut() {
                if *prev == result
                    && last[..i] == span[..i]
                    && last[i + 1..] == span[i + 1..]
                    && last[i].1.checked_add(1) == Some(span[i].0)
                {
                    last[i].1 = span[i].1;
                    continue;
                }
            }
            merged.push((result, span));
        }
        regions = merged;
    }
    regions
}

// Generate paired observations at the edges of every finite transition.
// Cartesian products beyond the table reader's limit are never truncated.
fn table(axes: &[Axis<'_>], formula: &Formula) -> Result<String, String> {
    if axes.is_empty() {
        return Err("E_CASE no inputs".into());
    }
    let mut columns = Vec::new();
    let mut count = 1;
    for axis in axes {
        let mut samples = BTreeSet::new();
        for &cut in axis.starts.iter().skip(1) {
            samples.insert(cut - 1);
            samples.insert(cut);
        }
        if samples.is_empty() {
            samples.insert(0);
        }
        count *= samples.len();
        if count > 32 {
            return Err("E_LIMIT table".into());
        }
        columns.push(samples.into_iter().collect::<Vec<_>>());
    }
    let mut text = axes.iter().map(|a| a.name).collect::<Vec<_>>().join(",");
    for i in 0..count {
        let mut cursor = i;
        let mut values = Vec::new();
        for column in &columns {
            values.push(column[cursor % column.len()]);
            cursor /= column.len();
        }
        let row = axes
            .iter()
            .zip(&values)
            .map(|(a, &v)| a.show(v))
            .collect::<Vec<_>>()
            .join(",");
        text.push_str(&format!(";{row}=>{}", formula.eval(&values)));
        if text.len() > MAX_BYTES {
            return Err(LIMIT.into());
        }
    }
    Ok(text)
}

fn check_one(
    f: &crate::ast::FnDecl,
    id: &str,
    rules: &[&Rule],
    mode: &str,
    point: Option<&str>,
    report: &mut Report,
) -> Result<(), String> {
    let mut axes = parameters(f)?;
    let formula = Formula::compile(body(f)?, &mut axes, &mut 256)?;
    let mut boxes: Vec<(&Rule, Bounds)> = Vec::new();
    for rule in rules {
        let region =
            bounds(&mut axes, &rule.when, false).map_err(|e| format!("{e} L{}", rule.line))?;
        for (prior, other) in &boxes {
            if rule.forbidden != prior.forbidden
                && region
                    .iter()
                    .all(|&(i, a, b)| other.iter().all(|&(j, c, d)| i != j || (a <= d && c <= b)))
            {
                return Err(format!("E_NEVER_CONFLICT L{} L{}", prior.line, rule.line));
            }
        }
        boxes.push((*rule, region));
    }
    if let Some(spec) = point {
        let mut values = vec![0; axes.len()];
        for (i, n, _) in bounds(&mut axes, spec, true)? {
            values[i] = n;
        }
        let value = formula.eval(&values);
        let hit: Vec<_> = boxes
            .iter()
            .filter(|(_, r)| matches(&values, r))
            .map(|(r, _)| *r)
            .collect();
        let state = match hit.first() {
            None => "gap",
            Some(r) if r.forbidden == value => "violation",
            _ => "covered",
        };
        let lines = hit
            .iter()
            .map(|r| r.line.to_string())
            .collect::<Vec<_>>()
            .join(",");
        report
            .rows
            .push(format!("@id:{id} result={value} {state} lines={lines}"));
        return Ok(());
    }
    let mut cells = 1;
    let mut partitions = Vec::new();
    for axis in &axes {
        cells *= axis.starts.len();
        if cells > MAX_CELLS {
            return Err(LIMIT.into());
        }
        let mut spans = Vec::new();
        let mut starts = axis.starts.iter().copied().peekable();
        while let Some(lo) = starts.next() {
            let hi =
                starts
                    .peek()
                    .map(|n| n - 1)
                    .unwrap_or(if axis.boolean { 1 } else { i64::MAX });
            spans.push((lo, hi));
        }
        partitions.push(spans);
    }
    report.regions += cells;
    if report.regions > 65536 {
        return Err(LIMIT.into());
    }
    let mut input = vec![0; axes.len()];
    let mut ranges = vec![(0, 0); axes.len()];
    let mut necessary = BTreeSet::new();
    let mut proposals = Vec::new();
    for index in 0..cells {
        let mut cursor = index;
        for (i, spans) in partitions.iter().enumerate() {
            let (lo, hi) = spans[cursor % spans.len()];
            cursor /= spans.len();
            ranges[i] = (lo, hi);
            input[i] = 0i64.clamp(lo, hi);
        }
        let actual = formula.eval(&input);
        let mut hits = boxes.iter().filter(|(_, r)| matches(&input, r));
        let first = hits.next();
        if let Some((rule, _)) = first {
            if rule.forbidden == actual {
                return Err(format!(
                    "E_NEVER L{} {} got={actual}",
                    rule.line,
                    args(&axes, &input)
                ));
            }
            report.covered += 1;
            if hits.next().is_none() {
                necessary.insert(rule.line);
            }
        }
        match mode {
            "gaps" if first.is_none() => report
                .rows
                .push(format!("{}=>{actual}", args(&axes, &input))),
            "suggest" if first.is_none() => proposals.push((!actual, ranges.clone())),
            "require" if first.is_none() => return Err(format!("E_GAP {}", args(&axes, &input))),
            "examples" => report
                .rows
                .push(format!("{}=>{actual}", args(&axes, &input))),
            _ => {}
        }
        if report.rows.len() > 4096 {
            return Err(LIMIT.into());
        }
    }
    if mode == "suggest" {
        for (forbidden, ranges) in compact(&axes, proposals) {
            report.rows.push(format!(
                "never @id:{id} {}=>{forbidden}",
                describe(&axes, &ranges)
            ));
        }
    }
    if mode == "table" {
        report.rows.push(table(&axes, &formula)?);
    }
    if mode == "redundant" {
        for rule in rules {
            if !necessary.contains(&rule.line) {
                report.rows.push(format!("L{} {}", rule.line, rule.text()));
            }
        }
    }
    Ok(())
}

pub fn inspect(
    files: &Sources,
    policy: Option<&str>,
    mode: &str,
    id: Option<&str>,
    point: Option<&str>,
) -> Result<Report, String> {
    let valid = match mode {
        "list" | "check" | "redundant" => point.is_none(),
        "examples" | "gaps" | "suggest" | "table" | "require" => id.is_some() && point.is_none(),
        "probe" => id.is_some() && point.is_some(),
        _ => false,
    };
    if !valid || id.is_some_and(|s| !valid_id(s)) {
        return Err("E_ARGS never".into());
    }
    let rules = match policy {
        Some(text) => parse(text)?,
        None if matches!(
            mode,
            "examples" | "suggest" | "gaps" | "probe" | "table" | "require"
        ) =>
        {
            vec![]
        }
        None => return Err("E_NO_POLICY".into()),
    };
    let mut groups = BTreeMap::new();
    for rule in &rules {
        if id.is_none_or(|s| s == rule.id) {
            groups
                .entry(rule.id.as_str())
                .or_insert_with(Vec::new)
                .push(rule);
        }
    }
    if let Some(id) = id {
        if groups.is_empty() && matches!(mode, "check" | "list" | "redundant") {
            return Err("E_NO_RULE".into());
        }
        groups.entry(id).or_default();
    }
    let mut report = Report {
        functions: groups.len(),
        ..Report::default()
    };
    let mut remaining = 128 << 20;
    for (id, items) in groups {
        report.rules += items.len();
        if mode == "list" {
            report
                .rows
                .extend(items.iter().map(|r| format!("L{} {}", r.line, r.text())));
            continue;
        }
        let inspect_id = |e: String| format!("{e} @id:{id}");
        let (path, name) = resolve_id(files, id).map_err(inspect_id)?;
        let module = ProjectModule::load(&path, files, &mut remaining).map_err(inspect_id)?;
        let f = module.expanded(&name, None).map_err(inspect_id)?;
        check_one(&f, id, &items, mode, point, &mut report).map_err(inspect_id)?;
    }
    if mode == "suggest" {
        let bytes = policy.unwrap_or_default().len()
            + report.rows.iter().map(|s| s.len() + 1).sum::<usize>();
        if rules.len() + report.rows.len() > 128 || bytes > MAX_BYTES {
            return Err(LIMIT.into());
        }
    }
    Ok(report)
}

pub fn stamp(files: &Sources, policy: &str, operation: &str) -> String {
    let mut hash = blake3::Hasher::new();
    for item in std::iter::once(operation)
        .chain(std::iter::once(policy))
        .chain(files.iter().flat_map(|(p, s)| [p.as_str(), s.as_str()]))
    {
        hash.update(&(item.len() as u64).to_le_bytes());
        hash.update(item.as_bytes());
    }
    hash.finalize().to_hex()[..16].to_owned()
}

pub fn guard_delta(
    files: &Sources,
    path: &str,
    policy: &str,
    change: &mut Delta,
) -> Result<usize, String> {
    let operation = serde_json::json!(["delta", path, change.revision, change.source]).to_string();
    let rev = stamp(files, policy, &operation);
    let mut updated = files.clone();
    updated.insert(path.into(), change.source.clone());
    let report = inspect(&updated, Some(policy), "check", None, None)?;
    change.report.replace_range(..change.revision.len(), &rev);
    change.revision = rev;
    change.report.push_str(&format!(" never={}", report.rules));
    Ok(report.rules)
}

/// Resolve every name against checked parameters before emitting a predicate.
pub(in crate::context) fn region(
    f: &crate::ast::FnDecl,
    spec: &str,
) -> Result<Vec<(String, bool, i64, i64)>, String> {
    let mut axes = super::inputs(f)?;
    let fields = bounds(&mut axes, spec, false).map_err(|_| "E_REGION")?;
    if fields.is_empty() {
        return Err("E_REGION".into());
    }
    Ok(fields
        .into_iter()
        .map(|(i, lo, hi)| (axes[i].name.to_owned(), axes[i].boolean, lo, hi))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn shop() -> Sources {
        Sources::from([
            ("rules.ahs".into(),"fn eligible(p: Bool, n: Int) -> Bool:\n    return p and n >= 300\n".into()),
            ("main.ahs".into(),"import \"rules\" as r\n# @id S\nfn ship(p: Bool, n: Int) -> Bool:\n    return r.eligible(p, n)\n".into()),
        ])
    }
    const POLICY: &str = "# shipping\nnever @id:S p=false=>true\nnever @id:S n=..299=>true\n";

    #[test]
    fn coverage_roundtrip_and_probe() {
        let files = shop();
        let show = |mode| {
            inspect(&files, Some(POLICY), mode, Some("S"), None)
                .unwrap()
                .render(false)
        };
        assert_eq!(show("check"), "proved=2 functions=1 covered=3/4");
        assert_eq!(show("gaps"), "p=true,n=300=>true");
        let extra = show("suggest");
        assert_eq!(extra, "never @id:S p=true,n=300..=>false");
        let all = format!("{POLICY}{extra}");
        let report = inspect(&files, Some(&all), "check", None, None).unwrap();
        assert_eq!(report.regions, report.covered);
        assert!(inspect(&files, Some(&all), "gaps", Some("S"), None)
            .unwrap()
            .rows
            .is_empty());
        let probe = inspect(
            &files,
            Some(POLICY),
            "probe",
            Some("S"),
            Some("n=-9,p=false"),
        )
        .unwrap();
        assert_eq!(probe.rows, ["@id:S result=false covered lines=2,3"]);
    }

    #[test]
    fn conflict_violation_and_redundancy_are_distinct() {
        let files = shop();
        let err = |p: &str| inspect(&files, Some(p), "check", None, None).err().unwrap();
        assert!(err("never @id:S n=300=>true").contains("p=true,n=300 got=true"));
        assert!(err(&format!("{POLICY}never @id:S n=-4..1=>false")).contains("E_NEVER_CONFLICT"));
        let redundant = format!("{POLICY}never @id:S n=-9..0=>true");
        let result = inspect(&files, Some(&redundant), "redundant", None, None).unwrap();
        assert_eq!(result.rows, ["L4 never @id:S n=-9..0=>true"]);
        for p in [
            "",
            "# only",
            "never @id:S p=1=>true",
            "never @id:S n=4..3=>false",
            "never @id:S n=0,n=2=>false",
            "never @id:S unknown=true=>true",
            "never @id:unknown *=>true",
            "never @id:S n=..=>true",
        ] {
            assert!(err(p).starts_with("E_"));
        }
    }

    #[test]
    fn both_boolean_values_cover_exactly_two_regions() {
        let files = Sources::from([(
            "a.ahs".into(),
            "# @id B\nfn flag(ok: Bool) -> Bool:\n    return ok\n".into(),
        )]);
        let text = "never @id:B ok=true=>false\nnever @id:B ok=false=>true";
        let result = inspect(&files, Some(text), "require", Some("B"), None).unwrap();
        assert_eq!((result.covered, result.regions), (2, 2));
        let sample = inspect(&files, Some(text), "table", Some("B"), None).unwrap();
        assert_eq!(sample.rows, ["ok;false=>false;true=>true"]);
    }

    #[test]
    fn bounds_and_unsupported_sources_fail_closed() {
        let mut files = shop();
        let policy="never @id:S n=-9223372036854775808=>true\nnever @id:S p=true,n=9223372036854775807=>false";
        assert!(inspect(&files, Some(policy), "check", None, None).is_ok());
        files.insert(
            "rules.ahs".into(),
            "fn eligible(p: Bool, n: Int) -> Bool:\n    print(n)\n    return true\n".into(),
        );
        assert!(inspect(&files, Some(policy), "check", None, None)
            .err()
            .unwrap()
            .contains("E_UNPROVEN"));
    }
}
