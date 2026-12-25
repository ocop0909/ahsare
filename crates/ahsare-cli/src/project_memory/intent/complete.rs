//! Multiple independent Boolean drafts. Temporary false values exist only
//! inside the planner. Every generated expression is checked in its own draft.
use super::{
    cases, change, err, find, intent, json, never, root, valid_id, CliError, Project, Result, Value,
};
use crate::project_memory::{read, workflow, write_report_atomically};
use ahsare_lang::context::{case_table, plan_fill, DraftMode, ProjectModule};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Library {
    examples: String,
    original: intent::Table,
}

fn path(label: &str) -> Result<PathBuf> {
    if !valid_id(label) {
        return Err(err("E_LIBRARY"));
    }
    Ok(workflow::home()?.join(format!("library-{label}.json")))
}

pub(super) fn store(p: &Project, query: &str, label: &str) -> Result<Value> {
    let _guard = workflow::lock()?;
    let name = path(label)?;
    if name.try_exists()? {
        return Err(err("E_EXISTS library"));
    }
    let id = find(&p.files, query)?;
    let checked = never::inspect(&p.files, p.policy.as_deref(), "table", Some(&id), None)
        .map_err(CliError::Diagnostic)?;
    let examples = checked
        .rows
        .first()
        .ok_or_else(|| err("E_LIBRARY"))?
        .clone();
    case_table(&examples).map_err(CliError::Diagnostic)?;
    let original = intent::snapshot(&p.files, &id).map_err(CliError::Diagnostic)?;
    let data = json!(Library { examples, original }).to_string();
    if data.len() > 1 << 20 {
        return Err(err("E_LIMIT library"));
    }
    write_report_atomically(&name, &data, Some(&[]), None)?;
    Ok(json!({"saved":label,"source":id}))
}

pub(super) fn batch(p: &Project, text: &str, tail: &[&str]) -> Result<Value> {
    let apply = match tail {
        [] => None,
        ["--apply", rev] => Some(*rev),
        _ => return Err(err("E_ARGS complete")),
    };
    let _guard = apply.map(|_| workflow::lock()).transpose()?;
    let mut requests = BTreeMap::new();
    let mut data = BTreeMap::new();
    for row in text
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.starts_with('#'))
    {
        let words: Vec<_> = row.split_whitespace().collect();
        let (target, mode, spec) = match words.as_slice() {
            [target, "contract"] => (*target, "contract", ""),
            [target, mode, spec] if *mode != "contract" => (*target, *mode, *spec),
            _ => return Err(err("E_COMPLETE")),
        };
        let id = target
            .strip_prefix("@id:")
            .filter(|s| valid_id(s))
            .ok_or_else(|| err("E_ID"))?;
        if requests.insert(id, (mode, spec)).is_some() {
            return Err(err("E_OVERLAP"));
        }
        if requests.len() > 16 {
            return Err(err("E_LIMIT complete"));
        }
        if mode == "use" {
            let record: Library = serde_json::from_slice(&read(&path(spec)?, 1 << 20)?)
                .map_err(|_| err("E_LIBRARY"))?;
            data.insert(id, record);
        }
    }
    if requests.is_empty() {
        return Err(err("E_COMPLETE"));
    }
    let op = json!(["complete/v1", text, data]).to_string();
    let rev = never::stamp(&p.files, p.policy.as_deref().unwrap_or(""), &op);
    if apply.is_some_and(|s| s != rev) {
        return Err(err("E_STALE"));
    }
    let mut files = p.files.clone();
    let mut locations = BTreeMap::new();
    for (name, source) in &p.files {
        let lines: Vec<_> = source.lines().collect();
        let mut offsets = Vec::new();
        let mut pos = 0;
        for (i, line) in source.split_inclusive('\n').enumerate() {
            if line.trim() == "return ?" {
                let has_post = i >= 1
                    && (lines[i - 1].trim_start().starts_with("ensures ")
                        || lines[i - 1].trim_start().starts_with("sağlar "));
                let id = i
                    .checked_sub(if has_post { 3 } else { 2 })
                    .and_then(|n| lines[n].strip_prefix("# @id "))
                    .map(str::trim)
                    .ok_or_else(|| err("E_HOLE"))?;
                if !requests.contains_key(id) || locations.insert(id, (name, i)).is_some() {
                    return Err(err("E_HOLE unlisted draft"));
                }
                offsets.push(pos + line.find('?').unwrap());
            }
            pos += line.len();
        }
        let stub = files.get_mut(name).unwrap();
        for pos in offsets.into_iter().rev() {
            stub.replace_range(pos..pos + 1, "false");
        }
    }
    if locations.len() != requests.len() {
        return Err(err("E_HOLE"));
    }
    let mut plan = intent::Plan::default();
    for (id, (mode, spec)) in requests {
        let (file, index) = locations[id];
        let contract = if mode == "contract" {
            Some(intent::from_contract(&files, id, index).map_err(CliError::Diagnostic)?)
        } else {
            None
        };
        let source = files.get_mut(file).unwrap();
        let offset: usize = source.split_inclusive('\n').take(index).map(str::len).sum();
        let start = offset
            + source[offset..]
                .lines()
                .next()
                .unwrap()
                .find("false")
                .unwrap();
        if let Some(expression) = contract {
            source.replace_range(start..start + 5, &expression);
            plan.edits.push(intent::Edit {
                id: id.to_owned(),
                path: file.clone(),
                line: index + 1,
                kind: "contract",
                old: p.files[file].lines().nth(index).unwrap().to_string(),
                new: source.lines().nth(index).unwrap().to_string(),
            });
            continue;
        }
        source.replace_range(start..start + 5, "?");
        let table = data.get(id).map_or(spec, |record| record.examples.as_str());
        let cases = case_table(table).map_err(CliError::Diagnostic)?;
        let rows: Vec<_> = cases.iter().map(String::as_str).collect();
        let mode = match mode {
            "infer" | "use" => DraftMode::Infer,
            "range" => DraftMode::Range,
            _ => return Err(err("E_COMPLETE mode")),
        };
        let fill = plan_fill(&files, id, &rows, mode, None).map_err(CliError::Diagnostic)?;
        if fill.path != *file {
            return Err(err("E_HOLE"));
        }
        let old = p.files[file].lines().nth(index).unwrap().to_string();
        let new = fill
            .source
            .lines()
            .nth(index)
            .ok_or_else(|| err("E_HOLE"))?
            .to_owned();
        files.insert(file.clone(), fill.source);
        plan.edits.push(intent::Edit {
            id: id.to_owned(),
            path: file.clone(),
            line: index + 1,
            kind: "complete",
            old,
            new,
        });
    }
    let root = root()?;
    let mut fuel = 256 << 20;
    for edit in &plan.edits {
        let file = &edit.path;
        crate::exclusions::check_root(&root, &root.join(file))?;
        ProjectModule::load(file, &files, &mut fuel).map_err(CliError::Diagnostic)?;
        if edit.kind == "contract" {
            plan.writes.insert(file.clone(), files[file].clone());
            continue;
        }
        let result = intent::snapshot(&files, &edit.id).map_err(CliError::Diagnostic)?;
        if let Some(record) = data.get(edit.id.as_str()) {
            if !record
                .original
                .compare(&result, false)
                .map_err(CliError::Diagnostic)?
                .is_empty()
            {
                return Err(err("E_LIBRARY mismatch"));
            }
        }
        plan.writes.insert(file.clone(), files[file].clone());
    }
    if let Some(policy) = p.policy.as_deref() {
        never::inspect(&files, Some(policy), "check", None, None).map_err(CliError::Diagnostic)?;
    }
    cases::check_files(&files)?;
    if apply.is_some() {
        workflow::authorize(&files, &plan)?;
        change::write(&root, &p.files, &plan.writes, &p.policy)?;
        return Ok(json!({"applied":rev}));
    }
    Ok(json!({"revision":rev,"edits":plan.edits,"equivalent":data.len()}))
}
