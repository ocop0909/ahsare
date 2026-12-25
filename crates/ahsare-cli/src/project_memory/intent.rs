//! Plans use one admitted snapshot. Saved changes and batch completions
//! are rechecked under the project writer lock before any source writes.
use super::{cases, change, draft_sources, root, workflow::err, CliError, Result, Sources};
use ahsare_lang::context::{
    intent::{self, Plan},
    never, resolve_id, valid_id,
};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

mod complete;
pub(crate) mod local;

fn ids(files: &Sources) -> Result<BTreeSet<String>> {
    let mut ids = BTreeSet::new();
    for row in files.values().flat_map(|source| source.lines()) {
        if let Some(id) = row.strip_prefix("# @id ").map(str::trim) {
            if !valid_id(id) || !ids.insert(id.to_owned()) {
                return Err(err("E_AMBIGUOUS marker"));
            }
            if ids.len() > 256 {
                return Err(err("E_LIMIT manual"));
            }
        }
    }
    Ok(ids)
}

fn stem(word: &str) -> &str {
    if word.is_ascii() && word.len() >= 4 && !word.ends_with("ss") {
        word.strip_suffix('s').unwrap_or(word)
    } else {
        word
    }
}

fn find(files: &Sources, query: &str) -> Result<String> {
    if let Some(id) = query.strip_prefix("@id:") {
        resolve_id(files, id).map_err(CliError::Diagnostic)?;
        return Ok(id.to_owned());
    }
    let lower = query.to_lowercase();
    let parts: Vec<_> = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect();
    if parts.is_empty() || parts.len() > 16 {
        return Err(err("E_QUERY"));
    }
    let mut best: i32 = 0;
    let mut matches = Vec::new();
    for key in ids(files)? {
        let (file, name) = resolve_id(files, &key).map_err(CliError::Diagnostic)?;
        let name = name.to_lowercase();
        let marker = key.to_lowercase();
        let path = file.to_lowercase();
        let score = if name == lower || marker == lower {
            1000
        } else {
            parts
                .iter()
                .map(|&word| {
                    let term = stem(word);
                    if name
                        .split('_')
                        .chain(marker.split('_'))
                        .any(|part| stem(part) == term)
                    {
                        10 + term.len().min(24) as i32
                    } else if word.len() >= 3 && name.contains(word) {
                        5
                    } else if word.len() >= 3 && path.contains(word) {
                        1
                    } else {
                        0
                    }
                })
                .sum()
        };
        if score > best {
            best = score;
            matches.clear();
        }
        if score == best && score != 0 {
            matches.push(key);
        }
    }
    match matches.len() {
        0 => Err(err("E_NAME")),
        1 => Ok(matches.remove(0)),
        _ => Err(err(&format!("E_AMBIGUOUS {}", matches.join(",")))),
    }
}

fn read(name: &str) -> Result<String> {
    let s = super::read(std::path::Path::new(name), intent::MAX_BYTES as u64)?;
    String::from_utf8(s).map_err(|_| err("E_REQUEST"))
}

struct Project {
    files: Sources,
    policy: Option<String>,
    strict: bool,
}
impl Project {
    fn check(&self, text: &str) -> Result<(Plan, Sources)> {
        let plan = intent::plan(&self.files, self.policy.as_deref(), text, self.strict)
            .map_err(CliError::Diagnostic)?;
        let root = root()?;
        for path in plan.writes.keys() {
            crate::exclusions::check_root(&root, &root.join(path))?;
        }
        let mut next = self.files.clone();
        next.extend(plan.writes.clone());
        cases::check_files(&next)?;
        Ok((plan, next))
    }
    fn proposal(&self, text: &str, save: bool) -> Result<Value> {
        let (p, _) = self.check(text)?;
        if save {
            change::retain(text, &p)?;
        }
        Ok(
            json!({"request":text,"revision":p.revision,"proofs":p.proofs,"edits":p.edits.len(),"strict":p.strict}),
        )
    }
    fn mask(&self, answer: Option<&str>, save: bool) -> Result<Value> {
        let mut targets = BTreeMap::new();
        for id in ids(&self.files)? {
            if let Some((name, prefix, _)) =
                intent::cutoff(&self.files, &id).map_err(CliError::Diagnostic)?
            {
                if targets.insert(name, (id, prefix)).is_some() {
                    return Err(err("E_AMBIGUOUS function name"));
                }
            }
        }
        if targets.is_empty() {
            return Err(err("E_NO_CANDIDATE"));
        }
        let Some(answer) = answer else {
            let names = targets
                .keys()
                .map(|name| json!(name).to_string())
                .collect::<Vec<_>>()
                .join(" | ");
            return Ok(json!({"grammar":format!("root ::= ({names}) \"=\" [0-9]{{1,9}}")}));
        };
        let (name, number) = answer.split_once('=').ok_or_else(|| err("E_CHOICE"))?;
        if number.is_empty() || number.len() > 9 || !number.bytes().all(|c| c.is_ascii_digit()) {
            return Err(err("E_CHOICE"));
        }
        let (id, prefix) = targets.get(name).ok_or_else(|| err("E_CHOICE"))?;
        self.proposal(&format!("goal @id:{id} {prefix}{number}"), save)
    }

    fn adjust(&self, query: &str, amount: &str, save: bool) -> Result<Value> {
        let id = find(&self.files, query)?;
        let (_, prefix, old) = intent::cutoff(&self.files, &id)
            .map_err(CliError::Diagnostic)?
            .ok_or_else(|| err("E_NO_CANDIDATE"))?;
        let digits = amount
            .strip_prefix(['+', '-', '='])
            .ok_or_else(|| err("E_AMOUNT"))?;
        if !digits.bytes().all(|c| c.is_ascii_digit()) {
            return Err(err("E_AMOUNT"));
        }
        let n = digits.parse::<i64>().map_err(|_| err("E_AMOUNT"))?;
        let new = match amount.as_bytes()[0] {
            b'+' => old.checked_add(n),
            b'-' => old.checked_sub(n),
            _ => Some(n),
        }
        .filter(|&value| value >= 0)
        .ok_or_else(|| err("E_AMOUNT"))?;
        self.proposal(&format!("goal @id:{id} {prefix}{new}"), save)
    }

    fn solve(&self, query: &str, want: &str, save: bool) -> Result<Value> {
        if want.contains(char::is_whitespace) || want.len() > 2048 {
            return Err(err("E_GOAL"));
        }
        let id = find(&self.files, query)?;
        // A bare pair is intentionally ambiguous. Preserve both interpretations
        // and compare their compiled outcomes without guessing the user's intent.
        if let Some((region, result)) = want.split_once("=>") {
            if let Some((field, values)) = region.split_once('=') {
                if let Some((a, b)) = values
                    .split_once(',')
                    .and_then(|(a, b)| Some((a.parse::<i64>().ok()?, b.parse::<i64>().ok()?)))
                {
                    if save {
                        return Err(err("E_AMBIGUOUS choose points or range"));
                    }
                    let (lo, hi) = (a.min(b), a.max(b));
                    let points = format!("change @id:{id} {field}={{{lo},{hi}}}=>{result}");
                    let range = format!("change @id:{id} {field}={lo}..{hi}=>{result}");
                    let (_, one) = self.check(&points)?;
                    let (_, two) = self.check(&range)?;
                    let witness = contrast(&one, &two, &id, &id)?;
                    return Ok(json!({"choices":[points,range],"distinguish":witness}));
                }
            }
        }
        let verb = if want.contains("=>") {
            "change"
        } else {
            "goal"
        };
        self.proposal(&format!("{verb} @id:{id} {want}"), save)
    }

    // Synthesize the common endpoint interpretations and filter them through
    // the same verifier, private cases and never checks as change --apply.
    fn suggest(&self, query: &str, field: &str, bounds: &str, value: &str) -> Result<Value> {
        if !valid_id(field)
            || value.len() > 256
            || value.contains(char::is_whitespace)
            || value.contains('|')
        {
            return Err(err("E_REGION"));
        }
        let id = find(&self.files, query)?;
        let (a, b) = bounds.split_once("..").ok_or_else(|| err("E_BOUNDS"))?;
        let a = a.parse::<i64>().map_err(|_| err("E_BOUNDS"))?;
        let b = b.parse::<i64>().map_err(|_| err("E_BOUNDS"))?;
        if a >= b {
            return Err(err("E_BOUNDS"));
        }
        let mut spans = BTreeSet::from([format!("{{{a},{b}}}")]);
        for lo in [a, a + 1] {
            for hi in [b - 1, b] {
                if lo <= hi {
                    spans.insert(format!("{lo}..{hi}"));
                }
            }
        }
        let mut menu = Vec::new();
        let mut tables = Vec::<intent::Table>::new();
        for span in spans {
            let text = format!("change @id:{id} {field}={span}=>{value}");
            let Ok((_, next)) = self.check(&text) else {
                continue;
            };
            let table = intent::snapshot(&next, &id).map_err(CliError::Diagnostic)?;
            if tables
                .iter()
                .any(|t| t.compare(&table, false).is_ok_and(|rows| rows.is_empty()))
            {
                continue;
            }
            tables.push(table);
            menu.push(text);
        }
        if menu.is_empty() {
            return Err(err("E_NO_CANDIDATE"));
        }
        Ok(json!({"type":"string","enum":menu}))
    }

    fn shrink(&self, text: &str) -> Result<Value> {
        let mut rows: Vec<_> = text
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.starts_with('#'))
            .collect();
        if rows.len() > 32 {
            return Err(err("E_LIMIT shrink"));
        }
        let failure = |s: &str| self.check(s).err().map(|e| e.to_string());
        let initial = failure(&rows.join("\n")).ok_or_else(|| err("E_NO_FAILURE"))?;
        if !initial.starts_with("E_") {
            return Err(err("E_NOT_REPRODUCIBLE"));
        }
        let mut i = 0;
        while i < rows.len() && rows.len() > 1 {
            let mut reduced = rows.clone();
            reduced.remove(i);
            if failure(&reduced.join("\n")).as_ref() == Some(&initial) {
                rows = reduced;
                i = 0;
            } else {
                i += 1;
            }
        }
        Ok(json!({"error":initial,"request":rows.join("\n")}))
    }
}

fn contrast(left: &Sources, right: &Sources, a: &str, b: &str) -> Result<Value> {
    let l = intent::snapshot(left, a).map_err(CliError::Diagnostic)?;
    let r = intent::snapshot(right, b).map_err(CliError::Diagnostic)?;
    let score = |row: &Value| {
        row["input"]
            .as_str()
            .unwrap_or("")
            .split(',')
            .filter_map(|s| s.split_once('='))
            .map(|(_, x)| {
                x.parse::<i64>()
                    .map(|n| n.unsigned_abs() as u128)
                    .unwrap_or(u128::from(x == "true"))
            })
            .sum::<u128>()
    };
    let rows = l
        .compare(&r, true)
        .or_else(|_| l.compare(&r, false))
        .map_err(CliError::Diagnostic)?;
    Ok(rows
        .into_iter()
        .filter(|row| row["before"] != row["after"])
        .min_by_key(score)
        .unwrap_or(Value::Null))
}

fn join(project: &Project, paths: &[&str], save: bool) -> Result<Value> {
    if !(2..=8).contains(&paths.len()) {
        return Err(err("E_ARGS join"));
    }
    let mut groups = BTreeMap::<(String, String), Vec<(i64, i64, String)>>::new();
    let mut other = BTreeSet::new();
    for &path in paths {
        let text = read(path)?;
        project.check(&text)?;
        for row in text
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.starts_with('#'))
        {
            let words: Vec<_> = row.split_whitespace().collect();
            let ["change", target, spec] = words.as_slice() else {
                other.insert(row.to_owned());
                continue;
            };
            for part in intent::expand_points(spec)
                .map_err(CliError::Diagnostic)?
                .split('|')
            {
                let (region, value) = part.split_once("=>").ok_or_else(|| err("E_REGION"))?;
                let (key, span) = region.split_once('=').ok_or_else(|| err("E_REGION"))?;
                let parse = |s: &str| {
                    s.parse::<i64>()
                        .map_err(|_| err("E_JOIN expected single Int axis"))
                };
                let (lo, hi) = match span.split_once("..") {
                    Some((lo, hi)) => (
                        if lo.is_empty() { i64::MIN } else { parse(lo)? },
                        if hi.is_empty() { i64::MAX } else { parse(hi)? },
                    ),
                    None => (parse(span)?, parse(span)?),
                };
                groups
                    .entry(((*target).into(), key.into()))
                    .or_default()
                    .push((lo, hi, value.into()));
            }
        }
    }
    for ((id, key), mut ranges) in groups {
        ranges.sort();
        let mut merged = Vec::<(i64, i64, String)>::new();
        for (lo, hi, value) in ranges {
            if let Some((_, end, prior)) = merged.last_mut() {
                if *prior == value && lo <= end.saturating_add(1) {
                    *end = hi.max(*end);
                    continue;
                }
                if lo <= *end {
                    return Err(err(&format!("E_CONFLICT {id} {key}={lo}")));
                }
            }
            merged.push((lo, hi, value));
        }
        let specs = merged
            .into_iter()
            .map(|(lo, hi, v)| format!("{key}={lo}..{hi}=>{v}"))
            .collect::<Vec<_>>()
            .join("|");
        other.insert(format!("change {id} {specs}"));
    }
    project.proposal(&other.into_iter().collect::<Vec<_>>().join("\n"), save)
}

pub fn command(args: &[String]) -> Result<()> {
    let mut strict = false;
    let mut save = false;
    let mut words = Vec::new();
    for arg in args {
        match arg.as_str() {
            "--strict" if !strict => strict = true,
            "--save" if !save => save = true,
            s => words.push(s),
        }
    }
    if save
        && !matches!(
            words.first(),
            Some(&"solve" | &"join" | &"pick" | &"adjust")
        )
    {
        return Err(err("E_ARGS save"));
    }
    let p = Project {
        files: draft_sources()?,
        policy: crate::exclusions::load(&root()?)?,
        strict,
    };
    let files = &p.files;
    let out = match words.as_slice() {
        ["mask"]=>p.mask(None,false)?,
        ["adjust",query,amount]=>p.adjust(query,amount,save)?,
        ["pick",answer]=>p.mask(Some(answer),save)?,
        ["find", query] => json!({"target":format!("@id:{}",find(files,query)?)}),
        ["solve", query, want] => p.solve(query, want, save)?,
        ["suggest",query,field,bounds,value]=>p.suggest(query,field,bounds,value)?,
        ["join", paths @ ..] => join(&p, paths, save)?,
        ["shrink", path] => p.shrink(&read(path)?)?,
        ["risk", path] => {
            intent::risk(files, &p.check(&read(path)?)?.0).map_err(CliError::Diagnostic)?
        }
        ["contrast", a, b] => contrast(files, files, &find(files, a)?, &find(files, b)?)?,
        ["shadow", path, target, points @ ..] if !points.is_empty() => {
            let (_, next) = p.check(&read(path)?)?;
            intent::shadow(files, &next, &find(files, target)?, points)
                .map_err(CliError::Diagnostic)?
        }
        ["run", target, point] => {
            let rows = intent::shadow(files, files, &find(files, target)?, &[point])
                .map_err(CliError::Diagnostic)?;
            rows[0]["before"].clone()
        }
        ["manual", queries @ ..] => {
            let targets = if queries.is_empty() {
                ids(files)?
            } else {
                queries
                    .iter()
                    .map(|q| find(files, q))
                    .collect::<Result<_>>()?
            };
            let mut entries = Vec::new();
            for id in targets {
                entries.push(intent::description(files, &id).map_err(CliError::Diagnostic)?);
            }
            let rules = p
                .policy
                .as_deref()
                .map(never::parse)
                .transpose()
                .map_err(CliError::Diagnostic)?
                .unwrap_or_default();
            json!({"functions":entries,"never":rules,"revision":never::stamp(files,p.policy.as_deref().unwrap_or(""),"manual/v1")})
        }
        ["complete", path, tail @ ..] if !strict => complete::batch(&p, &read(path)?, tail)?,
        ["library", target, label] if !strict => complete::store(&p, target, label)?,
        _ => return Err(err(
            "E_ARGS intent find|mask|pick|adjust|solve|suggest|join|shrink|risk|contrast|shadow|run|manual|complete|library",
        )),
    };
    println!("{out}");
    Ok(())
}
