//! Preview is stateless by default. Saving retains only the request and its
//! options. Applying always recomputes the plan, exclusions and private cases.
use super::{
    cases, directory, draft_sources, project_key, root, way_back, CliError, Result, Sources,
};
use crate::exclusions;
use ahsare_lang::{context::intent, disk};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    strict: bool,
    text: String,
}

fn error(message: &str) -> CliError {
    CliError::Diagnostic(message.into())
}

fn cache(root: &Path, revision: &str) -> Result<PathBuf> {
    if revision.len() != 16 || !revision.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(error("E_REV"));
    }
    Ok(directory()?
        .join(project_key(root))
        .join(format!("{revision}.change")))
}

fn load(path: &Path) -> Result<Request> {
    if !fs::symlink_metadata(path).is_ok_and(|m| m.is_file()) {
        return Err(error("E_NO_CHANGE"));
    }
    let bytes = super::read(path, 128 << 10)?;
    serde_json::from_slice(&bytes).map_err(|_| error("E_SAVED_CHANGE"))
}

fn save(path: &Path, request: &Request) -> Result<()> {
    fs::create_dir_all(path.parent().unwrap())?;
    let data = serde_json::to_vec(request).map_err(|_| error("E_SAVED_CHANGE"))?;
    let mut options = fs::OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    match options.open(path) {
        Ok(mut f) => {
            if let Err(e) = f.write_all(&data).and_then(|_| f.sync_all()) {
                drop(f);
                let _ = fs::remove_file(path);
                return Err(e.into());
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            let old = load(path)?;
            if old.text != request.text || old.strict != request.strict {
                return Err(error("E_SAVED_CHANGE"));
            }
        }
        Err(e) => return Err(e.into()),
    }
    Ok(())
}

fn read_request(input: impl Read) -> Result<String> {
    let mut text = String::new();
    input
        .take(intent::MAX_BYTES as u64 + 1)
        .read_to_string(&mut text)?;
    if text.len() > intent::MAX_BYTES {
        return Err(error("E_LIMIT change"));
    }
    Ok(text)
}

pub(super) fn check_file(root: &Path, file: &str, old: &str) -> Result<()> {
    let path = root.join(file);
    exclusions::check_root(root, &path)?;
    let meta = fs::symlink_metadata(&path)?;
    if !meta.is_file() || meta.permissions().readonly() || path.canonicalize()? != path {
        return Err(error("E_WRITE path"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.nlink() != 1 {
            return Err(error("E_WRITE linked"));
        }
    }
    if fs::read(&path)? != old.as_bytes() {
        return Err(error("E_STALE"));
    }
    Ok(())
}

pub(super) fn retain(text: &str, plan: &intent::Plan) -> Result<()> {
    save(
        &cache(&root()?, &plan.revision)?,
        &Request {
            strict: plan.strict,
            text: text.to_owned(),
        },
    )
}

pub(super) fn write(
    root: &Path,
    files: &Sources,
    writes: &Sources,
    policy: &Option<String>,
) -> Result<()> {
    transact(
        root,
        files,
        writes,
        || {
            let actual = draft_sources()?;
            let mut expected = files.clone();
            expected.extend(writes.clone());
            if actual != expected || &exclusions::load(root)? != policy {
                return Err(error("E_STALE"));
            }
            cases::check_files(&actual)?;
            if let Some(text) = policy {
                ahsare_lang::context::never::inspect(&actual, Some(text), "check", None, None)
                    .map_err(CliError::Diagnostic)?;
            }
            Ok(())
        },
        Some(policy),
    )
}

pub(super) fn transact(
    root: &Path,
    files: &Sources,
    writes: &Sources,
    verify: impl FnOnce() -> Result<()>,
    policy: Option<&Option<String>>,
) -> Result<()> {
    if way_back::active() || std::env::var("AHSARE_UNDO").is_ok_and(|s| s == "0") {
        return Err(error("E_UNDO run change directly with undo enabled"));
    }
    way_back::need_home()?;
    if let Some(policy) = policy {
        if &draft_sources()? != files || &exclusions::load(root)? != policy {
            return Err(error("E_STALE"));
        }
    }
    for file in writes.keys() {
        check_file(root, file, &files[file])?;
    }
    way_back::begin("change");
    let result = writes
        .iter()
        .try_for_each(|(file, text)| -> Result<()> {
            check_file(root, file, &files[file])?;
            disk::write(&root.join(file), text.as_bytes())
                .map_err(|e| CliError::Diagnostic(format!("E_WRITE {e}")))?;
            if fs::read(root.join(file))? != text.as_bytes() {
                return Err(error("E_WRITE verify"));
            }
            Ok(())
        })
        .and_then(|_| verify());
    let report = disk::finish(result.is_err(), true);
    if result.is_err()
        && writes
            .keys()
            .any(|f| fs::read_to_string(root.join(f)).ok().as_ref() != files.get(f))
    {
        return Err(error("E_ROLLBACK verify files"));
    }
    result?;
    if report.id.is_none() {
        return Err(error("E_UNDO missing journal after write"));
    }
    Ok(())
}

fn budget(text: &str, limit: usize) -> Result<()> {
    if text.len() + 1 > limit {
        return Err(CliError::Diagnostic(format!(
            "E_BUDGET need={}",
            text.len() + 1
        )));
    }
    Ok(())
}

pub fn command(args: &[String]) -> Result<()> {
    execute(args).map(|s| println!("{s}")).map_err(|e| {
        if !args.iter().any(|arg| arg == "--json") {
            return e;
        }
        let message = e.to_string();
        let code = message
            .split_whitespace()
            .next()
            .filter(|s| s.starts_with("E_"))
            .unwrap_or("E_IO");
        CliError::Diagnostic(serde_json::json!({"error":code,"message":message}).to_string())
    })
}

pub fn goal(args: &[String]) -> Result<()> {
    let mut options = vec!["--goal".to_owned()];
    options.extend_from_slice(args);
    command(&options)
}

pub fn mcp(args: &[String]) -> Result<()> {
    let [rev] = args else {
        return Err(error("E_REV"));
    };
    let project = root()?;
    load(&cache(&project, rev)?)?;
    ahsare_mcp::enable_saved_apply(rev, project, |rev| {
        let dir = std::env::current_dir()
            .and_then(|d| d.canonicalize())
            .map_err(|_| "E_MCP_PERMIT")?;
        if root().map_err(|_| "E_MCP_PERMIT")? != dir {
            return Err("E_MCP_PERMIT".into());
        }
        execute(&["--apply".into(), rev.into()])
            .map(|_| ())
            .map_err(|e| e.to_string())
    })
    .map_err(CliError::Diagnostic)?;
    crate::commands::cmd_mcp()
}

fn execute(args: &[String]) -> Result<String> {
    let (mut goal, mut repair, mut tests) = (false, false, false);
    let usage = || {
        error("E_ARGS change @id:ID REGION=>BOOL | FILE | - [--strict] [--diff] [--save | --apply REV]")
    };
    let mut words = args.iter().map(String::as_str);
    let (mut strict, mut diff, mut json, mut retain) = (false, false, false, false);
    let mut operation = None;
    let mut limit = None;
    let mut positional = Vec::new();
    while let Some(word) = words.next() {
        match word {
            "--goal" if !goal => goal = true,
            "--repair" if !repair => repair = true,
            "--tests" if !tests => tests = true,
            "--strict" if !strict => strict = true,
            "--save" if !retain => retain = true,
            "--diff" if !diff => diff = true,
            "--json" if !json => json = true,
            "--bytes" if limit.is_none() => {
                limit = Some(
                    words
                        .next()
                        .and_then(|s| s.parse::<usize>().ok())
                        .filter(|n| (1..=65536).contains(n))
                        .ok_or_else(usage)?,
                );
            }
            "--show" | "--forget" | "--apply" if operation.is_none() => {
                operation = Some((word, words.next().ok_or_else(usage)?));
            }
            s if !s.starts_with("--") => positional.push(s),
            _ => return Err(usage()),
        }
    }
    if (repair && !goal) || (goal && positional.len() != 2) || (tests && operation.is_some()) {
        return Err(usage());
    }
    strict |= repair;
    let verb = if repair {
        "repair"
    } else if goal {
        "goal"
    } else {
        "change"
    };
    let root = root()?;
    let limit = limit.unwrap_or(4096);
    if let Some((action, rev)) = operation {
        if retain || (diff && action == "--apply") {
            return Err(usage());
        }
        if action != "--apply" {
            if !positional.is_empty() || strict || diff {
                return Err(usage());
            }
            let path = cache(&root, rev)?;
            let text = if action == "--forget" {
                if json {
                    serde_json::json!({"forgot":rev}).to_string()
                } else {
                    format!("forgot {rev}")
                }
            } else {
                let saved = load(&path)?;
                if json {
                    serde_json::json!(saved).to_string()
                } else {
                    format!("strict={}\n{}", saved.strict, saved.text.trim_end())
                }
            };
            budget(&text, limit)?;
            if action == "--forget" {
                fs::remove_file(path).map_err(|_| error("E_NO_CHANGE"))?;
            }
            return Ok(text);
        }
    }
    let request = match positional.as_slice() {
        [] if !strict => load(&cache(&root, operation.ok_or_else(usage)?.1)?)?,
        ["-"] => Request {
            strict,
            text: read_request(std::io::stdin().lock())?,
        },
        [file] => Request {
            strict,
            text: read_request(fs::File::open(file)?)?,
        },
        [id, spec]
            if id.starts_with("@id:")
                && !spec.contains(char::is_whitespace)
                && !id.contains(char::is_whitespace) =>
        {
            Request {
                strict,
                text: format!("{verb} {id} {spec}"),
            }
        }
        _ => return Err(usage()),
    };
    let _writer = if operation.is_some() {
        Some(super::workflow::lock()?)
    } else {
        None
    };
    let files = draft_sources()?;
    let policy = exclusions::load(&root)?;
    let revision = intent::revision(&files, policy.as_deref(), &request.text, request.strict);
    if operation.is_some_and(|(_, rev)| rev != revision) {
        return Err(error("E_STALE"));
    }
    let plan = intent::plan(&files, policy.as_deref(), &request.text, request.strict)
        .map_err(CliError::Diagnostic)?;
    let mut updated = files.clone();
    for (file, new) in &plan.writes {
        exclusions::check_root(&root, &root.join(file))?;
        updated.insert(file.clone(), new.clone());
    }
    let n = cases::check_files(&updated)?;
    let mut text = if operation.is_some() {
        if json {
            serde_json::json!({"applied": revision}).to_string()
        } else {
            format!("applied {revision}")
        }
    } else {
        plan.render(diff, json, Some(n))
    };
    if tests {
        let rows = intent::tests(&files, &plan).map_err(CliError::Diagnostic)?;
        if json {
            let mut view: serde_json::Value =
                serde_json::from_str(&text).map_err(|_| error("E_JSON"))?;
            view["tests"] = serde_json::Value::Array(rows);
            text = view.to_string();
        } else {
            for row in rows {
                text.push('\n');
                text.push_str(&row.to_string());
            }
        }
    }
    budget(&text, limit)?;
    if retain {
        save(&cache(&root, &revision)?, &request)?;
    }
    if operation.is_some() {
        super::workflow::authorize(&files, &plan)?;
        write(&root, &files, &plan.writes, &policy)?;
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rollback_rechecks_all_files() {
        // Keep the process-wide journal, current folder and undo directory isolated.
        if std::env::var_os("AHSARE_TEST_TRANSACTION_CHILD").is_none() {
            let tmp = std::env::temp_dir().join(format!("ahs-transaction-{}", std::process::id()));
            fs::create_dir(&tmp).unwrap();
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .arg("rollback_rechecks_all_files")
                .current_dir(&tmp)
                .env("AHSARE_TEST_TRANSACTION_CHILD", "yes")
                .env("AHSARE_UNDO_DIR", tmp.join("undo"))
                .env("AHSARE_UNDO", "1")
                .status()
                .unwrap();
            fs::remove_dir_all(tmp).unwrap();
            assert!(status.success());
            return;
        }
        let root = std::env::current_dir().unwrap().canonicalize().unwrap();
        let mut files = Sources::new();
        let mut writes = Sources::new();
        for path in ["a.ahs", "b.ahs"] {
            fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(path)
                .unwrap()
                .write_all(b"old")
                .unwrap();
            files.insert(path.into(), "old".into());
            writes.insert(path.into(), "new".into());
        }
        let result = transact(
            &root,
            &files,
            &writes,
            || {
                for path in writes.keys() {
                    assert_eq!(fs::read_to_string(path)?, "new");
                }
                Err(error("E_POSTCHECK"))
            },
            None,
        );
        assert!(result.unwrap_err().to_string().contains("E_POSTCHECK"));
        for path in files.keys() {
            assert_eq!(fs::read_to_string(path).unwrap(), "old");
        }
    }
}
