//! Rank small, non-overlapping source excerpts against an issue received on
//! stdin. Only the explicit source path is opened. Reports are untrusted text.
use super::{source, CliError, Result};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::path::Path;

const MAX_REPORT: u64 = 64 * 1024;
const MAX_SOURCE: u64 = 4 * 1024 * 1024;
const RADIUS: usize = 9;

fn read(input: impl Read, limit: u64) -> Result<String> {
    let mut text = String::new();
    input.take(limit + 1).read_to_string(&mut text)?;
    if text.len() as u64 > limit || text.contains('\0') {
        return Err(CliError::Diagnostic("E_ISSUE_SIZE".into()));
    }
    Ok(text)
}

fn identifiers(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|s| s.len() >= 3 && !s.bytes().all(|c| c.is_ascii_digit()))
}

// Keep whole identifiers alongside their snake_case and camelCase parts.
fn keys(s: &str) -> BTreeSet<String> {
    let mut terms: BTreeSet<String> = source::stems(s).into_iter().collect();
    terms.extend(
        identifiers(s)
            .filter(|s| s.contains('_') || s.chars().any(char::is_uppercase))
            .map(|s| format!("={}", s.to_lowercase())),
    );
    terms
}

fn evidence(lines: &[&str], report: &str, filename: &str) -> Vec<f64> {
    let title = keys(report.lines().next().unwrap_or_default());
    let query = keys(report);
    let mut counts = BTreeMap::new();
    let mut hits = Vec::with_capacity(lines.len());
    for line in lines {
        let terms: Vec<_> = keys(line)
            .into_iter()
            .filter(|w| query.contains(w))
            .collect();
        for word in &terms {
            *counts.entry(word.clone()).or_insert(0usize) += 1;
        }
        hits.push(terms);
    }
    let quoted: BTreeSet<_> = report
        .lines()
        .map(str::trim)
        .filter(|s| s.len() >= 12)
        .collect();
    let mut scores = vec![0.0; lines.len()];
    for (i, terms) in hits.iter().enumerate() {
        let text = lines[i].trim();
        if text.is_empty() {
            continue;
        }
        for word in terms {
            let rarity = ((lines.len() + 1) as f64 / counts[word] as f64).ln();
            let weight = if title.contains(word) { 3.0 } else { 1.0 };
            scores[i] += weight * rarity * if word.starts_with('=') { 1.5 } else { 1.0 };
        }
        if text.starts_with('#') || text.starts_with("//") || text.starts_with(">>>") {
            scores[i] *= 0.4;
        }
        if quoted.contains(text) {
            scores[i] += 60.0;
        }
    }
    // A named traceback frame points into this file. Never follow its path.
    for row in report.lines() {
        if let Some((path, number)) = row.split_once("\", line ") {
            let last = path.rsplit(['/', '\\', '"']).next();
            if last == Some(filename) {
                if let Some(n) = number
                    .split(',')
                    .next()
                    .and_then(|s| s.parse::<usize>().ok())
                {
                    if n > 0 && n <= scores.len() {
                        scores[n - 1] += 100.0;
                    }
                }
            }
        }
    }
    scores
}

fn excerpts(path: &str, lines: &[&str], scores: &[f64], budget: usize) -> String {
    let mut order = Vec::new();
    for (i, score) in scores.iter().enumerate() {
        if *score <= 0.0 {
            continue;
        }
        let lo = i.saturating_sub(RADIUS);
        let hi = (i + RADIUS + 1).min(scores.len());
        let nearby = scores[lo..hi].iter().sum::<f64>();
        order.push((i, score * 2.0 + nearby));
    }
    order.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    let mut used = vec![false; lines.len()];
    let mut out = String::new();
    for (i, _) in order {
        if used[i] {
            continue;
        }
        let (mut lo, mut hi) = (i, i);
        let mut bytes = lines[i].len() + 1;
        let size = |a, b, n: usize| format!("== {path}:{}-{}\n", a + 1, b + 1).len() + n;
        if out.len() + size(i, i, bytes) > budget {
            continue;
        }
        for _ in 0..RADIUS {
            if lo > 0 && !used[lo - 1] {
                let more = lines[lo - 1].len() + 1;
                if out.len() + size(lo - 1, hi, bytes + more) <= budget {
                    lo -= 1;
                    bytes += more;
                }
            }
            if hi + 1 < lines.len() && !used[hi + 1] {
                let more = lines[hi + 1].len() + 1;
                if out.len() + size(lo, hi + 1, bytes + more) <= budget {
                    hi += 1;
                    bytes += more;
                }
            }
        }
        used[lo..=hi].fill(true);
        out.push_str(&format!("== {path}:{}-{}\n", lo + 1, hi + 1));
        for line in &lines[lo..=hi] {
            out.push_str(line);
            out.push('\n');
        }
        if budget - out.len() < path.len() + 10 {
            break;
        }
    }
    out
}

pub(super) fn run(path: &str, budget: usize) -> Result<()> {
    let file = Path::new(path);
    if !file.is_file() || !source::is_source(file) {
        return Err(CliError::InvalidArgs(
            "look --issue needs one source file".into(),
        ));
    }
    let report = read(std::io::stdin().lock(), MAX_REPORT)?;
    let source = read(std::fs::File::open(file)?, MAX_SOURCE)?;
    let lines: Vec<_> = source.lines().collect();
    if lines.len() > 200_000 {
        return Err(CliError::Diagnostic("E_ISSUE_SIZE".into()));
    }
    let name = file.file_name().and_then(|s| s.to_str()).unwrap_or(path);
    let scores = evidence(&lines, report.trim(), name);
    if !scores.iter().any(|s| *s > 0.0) {
        return Err(CliError::Diagnostic("E_NO_MATCH".into()));
    }
    let result = excerpts(path, &lines, &scores, budget);
    if result.is_empty() {
        return Err(CliError::Diagnostic("E_BUDGET".into()));
    }
    let _ = std::io::stdout().write_all(result.as_bytes());
    Ok(())
}
