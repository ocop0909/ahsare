//! Regression cases are data, never project code or a cached path to open.
//! They live independently of the source baseline, so saving it cannot clear them.
use super::{
    digest, directory, error, project_key, read, root, scan, write_report_atomically, Address,
    CliError, Result, Sources,
};
use ahsare_lang::context::{resolve_id, valid_id, ProjectModule, Witness};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;
use std::fs;

const MAX_BYTES: u64 = 1 << 20;
const MAX_CASES: usize = 128;
const SCHEMA: &str = "ahsare.cases.v1";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    id: String,
    check: Witness,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Registry {
    schema: String,
    project: String,
    cases: BTreeMap<String, Case>,
}

fn key(case: &Case) -> Result<String> {
    let bytes = serde_json::to_vec(case).map_err(|_| error("invalid case"))?;
    Ok(digest(&bytes)[..16].to_owned())
}

fn load() -> Result<Registry> {
    let project = project_key(&root()?);
    let path = directory()?.join(format!("{project}.cases.json"));
    if !path.try_exists()? {
        return Ok(Registry {
            schema: SCHEMA.into(),
            project,
            cases: BTreeMap::new(),
        });
    }
    let reg: Registry =
        serde_json::from_slice(&read(&path, MAX_BYTES)?).map_err(|_| error("invalid cases"))?;
    if reg.schema != SCHEMA || reg.project != project || reg.cases.len() > MAX_CASES {
        return Err(error("wrong case schema, project or count"));
    }
    for (token, case) in &reg.cases {
        if !valid_id(&case.id) || key(case)? != *token {
            return Err(error("invalid case ID"));
        }
    }
    Ok(reg)
}

fn update(f: impl FnOnce(&mut Registry) -> Result<()>) -> Result<()> {
    if crate::way_back::active() {
        return Err(error("run case changes directly"));
    }
    let dir = directory()?;
    fs::create_dir_all(&dir)?;
    let project = project_key(&root()?);
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join(format!("{project}.cases.lock")))?;
    lock.try_lock()
        .map_err(|_| error("another case update is running"))?;
    let mut reg = load()?;
    f(&mut reg)?;
    let text = serde_json::to_string(&reg).map_err(|_| error("case serialization"))?;
    if reg.cases.len() > MAX_CASES || text.len() as u64 > MAX_BYTES {
        return Err(error("case limit"));
    }
    write_report_atomically(
        &dir.join(format!("{project}.cases.json")),
        &text,
        None,
        None,
    )?;
    Ok(())
}

pub(crate) fn remember(id: &str, check: Witness) -> Result<String> {
    let case = Case {
        id: id.into(),
        check,
    };
    let token = key(&case)?;
    update(|reg| {
        if reg.cases.values().any(|c| {
            c.id == id
                && c.check.inputs == case.check.inputs
                && c.check.expected != case.check.expected
        }) {
            return Err(error("conflicting case"));
        }
        reg.cases.insert(token.clone(), case);
        Ok(())
    })?;
    Ok(token)
}

fn run(reg: &Registry, files: &Sources) -> Result<()> {
    let mut remaining = 256 << 20;
    // Load each function once even if it has several remembered inputs.
    let mut groups = BTreeMap::new();
    for (token, case) in &reg.cases {
        groups
            .entry(&case.id)
            .or_insert_with(Vec::new)
            .push((token, &case.check));
    }
    for (id, checks) in groups {
        let diagnostic = |msg: String| CliError::Diagnostic(format!("{msg} @id:{id}"));
        let (path, name) = resolve_id(files, id).map_err(diagnostic)?;
        let module = ProjectModule::load(&path, files, &mut remaining).map_err(diagnostic)?;
        for (token, check) in checks {
            module
                .replay(&name, check)
                .map_err(|msg| diagnostic(format!("{msg} case={token}")))?;
        }
    }
    Ok(())
}

pub(crate) fn check_files(files: &Sources) -> Result<usize> {
    let reg = load()?;
    run(&reg, files)?;
    Ok(reg.cases.len())
}

pub(crate) fn check_candidate(address: &Address, source: &str) -> Result<usize> {
    let reg = load()?;
    if !reg.cases.is_empty() {
        let mut files = address.sources.clone();
        files.insert(address.key.clone(), source.to_owned());
        run(&reg, &files)?;
    }
    Ok(reg.cases.len())
}

pub(super) fn command(mode: &str, query: &str, machine: bool, budget: usize) -> Result<()> {
    let reg = load()?;
    let out = match mode {
        "test" => {
            if !reg.cases.is_empty() {
                let (_, files) = scan(&root()?, reg.project.clone(), None, true)?;
                run(&reg, &files)?;
            }
            let n = reg.cases.len();
            if machine {
                format!("{}\n", json!({"passed":n}))
            } else {
                format!("passed={n}\n")
            }
        }
        "forget" => {
            if !reg.cases.contains_key(query) {
                return Err(error("unknown case"));
            }
            if machine {
                format!("{}\n", json!({"forgot":query}))
            } else {
                format!("forgot={query}\n")
            }
        }
        _ if machine => format!("{}\n", json!(reg.cases)),
        _ => {
            let mut out = format!("cases={}\n", reg.cases.len());
            for (token, case) in &reg.cases {
                out.push_str(&format!(
                    "{token} @id:{} {} => {}\n",
                    case.id,
                    json!(case.check.inputs),
                    case.check.expected
                ));
            }
            out
        }
    };
    if out.len() > budget {
        return Err(CliError::Diagnostic(format!("E_BUDGET need={}", out.len())));
    }
    if mode == "forget" {
        update(|latest| {
            latest
                .cases
                .remove(query)
                .ok_or_else(|| error("unknown case"))?;
            Ok(())
        })?;
    }
    print!("{out}");
    Ok(())
}
