//! Native workflow state is project-local, separate from tracked sources.
use super::{
    cases, directory, draft_sources, project_key, root, write_report_atomically, CliError, Result,
    Sources,
};
use ahsare_lang::context::{intent, resolve_id, valid_id};
use serde_json::json;
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::path::PathBuf;

pub(super) fn err(s: &str) -> CliError {
    CliError::Diagnostic(s.into())
}
pub(super) fn home() -> Result<PathBuf> {
    let d = directory()?.join(project_key(&root()?));
    fs::create_dir_all(&d)?;
    Ok(d)
}

pub(super) fn lock() -> Result<File> {
    let path = home()?.join("write.lock");
    let file = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)?;
    file.try_lock().map_err(|_| err("E_BUSY project writer"))?;
    Ok(file)
}

fn id(word: &str) -> Result<&str> {
    word.strip_prefix("@id:")
        .filter(|s| valid_id(s))
        .ok_or_else(|| err("E_ID"))
}

type Owners = BTreeMap<String, String>;
fn owners() -> Result<Owners> {
    let p = home()?.join("team.json");
    if !p.try_exists()? {
        return Ok(Owners::new());
    }
    serde_json::from_slice(&super::read(&p, 1 << 20)?).map_err(|_| err("E_TEAM"))
}

pub fn team(args: &[String]) -> Result<()> {
    let _guard = lock()?;
    let mut records = owners()?;
    let words: Vec<_> = args.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["list"] => {}
        [action, owner, targets @ ..]
            if !targets.is_empty()
                && super::limits::team_batch(targets.len())
                && valid_id(owner)
                && matches!(*action, "assign" | "release") =>
        {
            let files = draft_sources()?;
            for target in targets {
                let key = id(target)?;
                if records.get(key).is_some_and(|x| x.as_str() != *owner) {
                    return Err(err("E_OWNED"));
                }
                if *action == "release" {
                    records.remove(key).ok_or_else(|| err("E_UNASSIGNED"))?;
                } else {
                    resolve_id(&files, key).map_err(CliError::Diagnostic)?;
                    records.insert(key.into(), (*owner).into());
                }
            }
            if !super::limits::assignment_count(records.len()) {
                return Err(err("E_LIMIT team"));
            }
            write_report_atomically(
                &home()?.join("team.json"),
                &json!(records).to_string(),
                None,
                None,
            )?;
        }
        _ => {
            return Err(err(
                "E_ARGS team list | assign OWNER @id:ID ... | release OWNER @id:ID ...",
            ))
        }
    }
    println!("{}", json!(records));
    Ok(())
}

pub(super) fn authorize(files: &Sources, plan: &intent::Plan) -> Result<()> {
    let assignments = owners()?;
    if assignments.is_empty() {
        return Ok(());
    }
    let actor = std::env::var("AHSARE_AGENT_ID").unwrap_or_default();
    for (target, owner) in assignments {
        if actor == owner {
            continue;
        }
        for edit in &plan.edits {
            if target == edit.id
                || match intent::origin(files, &target, &edit.id) {
                    Ok(_) => true,
                    Err(e) if e == "E_UNRELATED" => false,
                    Err(e) => return Err(CliError::Diagnostic(e)),
                }
            {
                return Err(CliError::Diagnostic(format!(
                    "E_OWNED @id:{target} by={owner}"
                )));
            }
        }
    }
    Ok(())
}

fn version(target: &str, name: &str) -> Result<PathBuf> {
    if !valid_id(name) {
        return Err(err("E_VERSION"));
    }
    Ok(home()?.join(format!("{target}.{name}.table")))
}
fn stored(target: &str, name: &str) -> Result<intent::Table> {
    let data = super::read(&version(target, name)?, 8 << 20)?;
    serde_json::from_slice(&data).map_err(|_| err("E_TABLE"))
}
pub fn behavior(args: &[String]) -> Result<()> {
    let words: Vec<_> = args.iter().map(String::as_str).collect();
    let [action, target, tail @ ..] = words.as_slice() else {
        return Err(err("E_ARGS behavior"));
    };
    let target = id(target)?;
    let live = || intent::snapshot(&draft_sources()?, target).map_err(CliError::Diagnostic);
    let response = match (*action, tail) {
        ("origin", [to]) => {
            json!(intent::origin(&draft_sources()?, target, id(to)?).map_err(CliError::Diagnostic)?)
        }
        ("record", [label]) => {
            let _guard = lock()?;
            let table = live()?;
            let text = json!(table).to_string();
            if !super::limits::version_bytes(text.len()) {
                return Err(err("E_LIMIT table"));
            }
            let path = version(target, label)?;
            if path.try_exists()? {
                return Err(err("E_EXISTS version"));
            }
            write_report_atomically(&path, &text, Some(&[]), None)?;
            json!({"saved":label,"cells":table.values.len()})
        }
        ("versions", []) => {
            let prefix = format!("{target}.");
            let mut labels = Vec::new();
            for entry in fs::read_dir(home()?)? {
                let name = entry?.file_name();
                if let Some(label) = name
                    .to_str()
                    .and_then(|s| s.strip_prefix(&prefix))
                    .and_then(|s| s.strip_suffix(".table"))
                    .filter(|s| valid_id(s))
                {
                    labels.push(label.to_owned());
                }
            }
            labels.sort();
            json!(labels)
        }
        ("compare", [a, b]) => {
            let rows = stored(target, a)?
                .compare(&stored(target, b)?, false)
                .map_err(CliError::Diagnostic)?;
            json!({"same":rows.is_empty(),"differences":rows})
        }
        ("replay", [label]) => {
            let rows = stored(target, label)?
                .compare(&live()?, true)
                .map_err(CliError::Diagnostic)?;
            let changed = rows
                .iter()
                .filter(|row| row["before"] != row["after"])
                .count();
            json!({"changed":changed,"cases":rows})
        }
        ("tests", []) => {
            let table = live()?;
            json!(table.compare(&table, true).map_err(CliError::Diagnostic)?)
        }
        _ => {
            return Err(err(
                "E_ARGS behavior record|versions|replay|compare|tests|origin @id:ID ...",
            ))
        }
    };
    println!("{response}");
    Ok(())
}

/// Native adapters allow hosts without Python to constrain exact change requests.
pub(super) fn native(args: &[String]) -> Result<()> {
    let words: Vec<_> = args.iter().map(String::as_str).collect();
    let [mode, target, specs @ ..] = words.as_slice() else {
        return Err(err("E_ARGS native"));
    };
    let key = id(target)?;
    let files = draft_sources()?;
    if *mode == "pack" {
        return pack(&files, &args[1..]);
    }
    let (path, name) = resolve_id(&files, key).map_err(CliError::Diagnostic)?;
    if *mode == "context" && specs.is_empty() {
        let m = ahsare_lang::context::ProjectModule::load(&path, &files, &mut (128 << 20))
            .map_err(CliError::Diagnostic)?;
        println!(
            "{}",
            m.describe_line(&name, 1024).map_err(CliError::Diagnostic)?
        );
        return Ok(());
    }
    if !matches!(*mode, "preview" | "grammar")
        || specs.is_empty()
        || !super::limits::grammar_options(specs.len())
        || (*mode == "preview" && specs.len() != 1)
    {
        return Err(err("E_ARGS native"));
    }
    let rules = crate::exclusions::load(&root()?)?;
    crate::exclusions::check_root(&root()?, &root()?.join(path))?;
    let mut accepted = Vec::new();
    for spec in specs {
        if spec.contains(char::is_whitespace) {
            return Err(err("E_REGION"));
        }
        let text = format!("change {target} {spec}");
        let plan = match intent::plan(&files, rules.as_deref(), &text, false) {
            Ok(p) => p,
            Err(e) if *mode == "preview" => return Err(CliError::Diagnostic(e)),
            Err(_) => continue,
        };
        let mut candidate = files.clone();
        candidate.extend(plan.writes.clone());
        let checks = cases::check_files(&candidate);
        if *mode == "preview" {
            println!("{}", plan.render(false, true, Some(checks?)));
            return Ok(());
        }
        if checks.is_ok() && !accepted.contains(&text) {
            accepted.push(text);
        }
    }
    if accepted.is_empty() {
        return Err(err("E_NO_CANDIDATE"));
    }
    println!("{}", json!({"type":"string","enum":accepted}));
    Ok(())
}
/// Share a table only after comparing both partitions, including redundant cuts.
fn pack(files: &Sources, targets: &[String]) -> Result<()> {
    if !super::limits::packed_decisions(targets.len()) {
        return Err(err("E_LIMIT pack"));
    }
    let mut groups: Vec<(Vec<&str>, intent::Table)> = Vec::new();
    let mut remaining = 1usize << 20;
    'target: for target in targets {
        let table = intent::snapshot(files, id(target)?).map_err(CliError::Diagnostic)?;
        for (aliases, representative) in &mut groups {
            if representative
                .compare(&table, false)
                .is_ok_and(|diff| diff.is_empty())
            {
                if !aliases.contains(&target.as_str()) {
                    aliases.push(target);
                }
                continue 'target;
            }
        }
        remaining = remaining
            .checked_sub(json!(table).to_string().len())
            .ok_or_else(|| err("E_LIMIT pack"))?;
        groups.push((vec![target], table));
    }
    println!("{}", json!(groups));
    Ok(())
}
