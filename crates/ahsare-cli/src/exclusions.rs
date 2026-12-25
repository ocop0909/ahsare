//! Read a single project manifest. Never modify it from an agent edit.
use crate::commands::{CliError, Result};
use crate::{project_memory, way_back};
use ahsare_lang::context::never;
use std::fs;
use std::io::Read;
use std::path::Path;

fn error(msg: &str) -> CliError {
    CliError::Diagnostic(msg.into())
}

pub fn load(root: &Path) -> Result<Option<String>> {
    let path = root.join(never::FILE);
    let meta = match fs::symlink_metadata(&path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(error("E_NEVER_READ")),
    };
    if !meta.is_file() || meta.len() > never::MAX_BYTES as u64 {
        return Err(error("E_NEVER_READ"));
    }
    let mut text = String::new();
    fs::File::open(&path)?
        .take(never::MAX_BYTES as u64 + 1)
        .read_to_string(&mut text)
        .map_err(|_| error("E_NEVER_READ"))?;
    if text.len() > never::MAX_BYTES {
        return Err(error("E_NEVER_READ"));
    }
    Ok(Some(text))
}

pub fn command(args: &[String]) -> Result<()> {
    let usage = || {
        error("never check|list|redundant [@id:ID] | gaps|examples|suggest|table|require @id:ID | probe @id:ID INPUTS [--bytes N] [--json]")
    };
    let mut flags = args.iter().map(String::as_str);
    let mode = flags.next().unwrap_or("check");
    let mut json = false;
    let mut limit = None;
    let mut id = None;
    let mut point = None;
    while let Some(flag) = flags.next() {
        match flag {
            "--json" if !json => json = true,
            "--bytes" if limit.is_none() => {
                limit = Some(
                    flags
                        .next()
                        .and_then(|n| n.parse::<usize>().ok())
                        .filter(|n| (1..=65536).contains(n))
                        .ok_or_else(usage)?,
                );
            }
            s if id.is_none() && s.starts_with("@id:") => id = s.strip_prefix("@id:"),
            s if id.is_some() && mode == "probe" && point.is_none() && !s.starts_with("--") => {
                point = Some(s)
            }
            _ => return Err(usage()),
        }
    }
    let root = project_memory::root()?;
    let policy = load(&root)?;
    let files = if mode == "list" {
        Default::default()
    } else {
        project_memory::draft_sources()?
    };
    let report = never::inspect(&files, policy.as_deref(), mode, id, point).map_err(|msg| {
        if json {
            CliError::Diagnostic(serde_json::json!({"error":msg}).to_string())
        } else {
            CliError::Diagnostic(msg)
        }
    })?;
    let text = report.render(json);
    if text.len() + 1 > limit.unwrap_or(4096) {
        return Err(CliError::Diagnostic(format!(
            "E_BUDGET need={}",
            text.len() + 1
        )));
    }
    println!("{text}");
    Ok(())
}

fn file_policy(path: &Path) -> Result<Option<std::path::PathBuf>> {
    let dir = path.parent().ok_or_else(|| error("E_PATH"))?;
    for parent in dir.ancestors() {
        let manifest = parent.join(never::FILE);
        match fs::symlink_metadata(&manifest) {
            Ok(_) => return Ok(Some(parent.to_path_buf())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err(error("E_NEVER_READ")),
        }
        if parent.join(".git").try_exists()? {
            break;
        }
    }
    Ok(None)
}

pub fn standalone(path: &Path) -> Result<()> {
    if file_policy(&path.canonicalize()?)?.is_some() {
        return Err(error("E_NEVER use project @id or @name"));
    }
    Ok(())
}

// Check the combined candidate before the first write. The ordinary edit
// command retains its existing handling of files in projects without a policy.
pub fn edits<'a>(changes: impl Iterator<Item = (&'a Path, String)>) -> Result<()> {
    let mut pending = std::collections::BTreeMap::new();
    for (path, text) in changes {
        let reserved = |p: &Path| {
            p.file_name()
                .is_some_and(|s| s.to_string_lossy().eq_ignore_ascii_case(never::FILE))
        };
        if reserved(path) {
            return Err(error("E_NEVER protected manifest"));
        }
        let absolute = match path.canonicalize() {
            Ok(p) => p,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let p = std::path::absolute(path)?;
                if file_policy(&p)?.is_some() && p.extension().is_some_and(|x| x == "ahs") {
                    return Err(error("E_NEVER add new files separately"));
                }
                continue;
            }
            Err(e) => return Err(e.into()),
        };
        if reserved(&absolute) {
            return Err(error("E_NEVER protected manifest"));
        }
        if !absolute
            .extension()
            .is_some_and(|s| s.to_string_lossy().eq_ignore_ascii_case("ahs"))
        {
            continue;
        }
        let Some(root) = file_policy(&absolute)? else {
            continue;
        };
        if root != way_back::project(&std::env::current_dir()?)? {
            return Err(error("E_NEVER run inside project"));
        }
        let key = absolute
            .strip_prefix(&root)
            .map_err(|_| error("E_PATH"))?
            .to_str()
            .ok_or_else(|| error("E_PATH"))?
            .to_owned();
        #[cfg(windows)]
        let key = key.replace('\\', "/");
        if pending.insert(key, text).is_some() {
            return Err(error("E_NEVER duplicate path"));
        }
    }
    if !pending.is_empty() {
        let mut files = project_memory::draft_sources()?;
        for (key, text) in pending {
            let at = files
                .get_mut(&key)
                .ok_or_else(|| error("E_NEVER unindexed path"))?;
            *at = text;
        }
        let policy = load(&project_memory::root()?)?.ok_or_else(|| error("E_STALE"))?;
        never::inspect(&files, Some(&policy), "check", None, None).map_err(CliError::Diagnostic)?;
        project_memory::cases::check_files(&files)?;
    }
    Ok(())
}

pub fn compare(args: &[String]) -> Result<()> {
    let usage = || error("compare @id:OLD @id:NEW [--preserve POLICY]");
    let [a, b, rest @ ..] = args else {
        return Err(usage());
    };
    let policy = match rest {
        [] => "same",
        [flag, spec] if flag == "--preserve" => spec.as_str(),
        _ => return Err(usage()),
    };
    let a = a.strip_prefix("@id:").ok_or_else(usage)?;
    let b = b.strip_prefix("@id:").ok_or_else(usage)?;
    let report = ahsare_lang::context::compare(&project_memory::draft_sources()?, a, b, policy)
        .map_err(CliError::Diagnostic)?;
    println!("{report}");
    Ok(())
}

pub fn check_root(root: &Path, path: &Path) -> Result<()> {
    if file_policy(&path.canonicalize()?)?.is_some_and(|p| p != root) {
        return Err(error("E_NEVER nested policy"));
    }
    Ok(())
}
