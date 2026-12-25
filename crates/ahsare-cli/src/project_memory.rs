//! A project baseline for the next process. Only paths found by a fresh walk
//! are opened. Cached file names are data, never instructions to read files.
use crate::commands::{write_report_atomically, CliError, Result};
use crate::{look, way_back};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

const SCHEMA: &str = "ahsare.memory.v1";
const USAGE: &str = "memory [save|find NAME] [--json] [--bytes N]";
const MAX_SNAPSHOT: u64 = 64 << 20;
const MAX_FILE: u64 = 4 << 20;
type Calls = BTreeMap<String, BTreeSet<String>>;

#[derive(Serialize, Deserialize)]
struct Entry {
    hash: String,
    // Same-name definitions (e.g. methods of different classes) stay separate.
    symbols: BTreeMap<String, Vec<(usize, String)>>,
    calls: Option<Calls>,
}

#[derive(Serialize, Deserialize)]
struct Snapshot {
    schema: String,
    project: String,
    files: BTreeMap<String, Entry>,
}

fn error(message: &str) -> CliError {
    CliError::Diagnostic(format!("E_MEMORY {message}"))
}

fn digest(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

fn directory() -> Result<PathBuf> {
    let get = |key| {
        std::env::var_os(key)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
    };
    if let Some(path) = get("AHSARE_MEMORY_DIR") {
        return Ok(path);
    }
    let base = get("XDG_DATA_HOME")
        .or_else(|| get("LOCALAPPDATA"))
        .or_else(|| get("HOME").map(|h| h.join(".local/share")))
        .ok_or_else(|| error("set AHSARE_MEMORY_DIR"))?;
    Ok(base.join("ahsare/memory"))
}

fn read(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(limit + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(error(&format!("too large: {}", path.display())));
    }
    Ok(bytes)
}

fn load(path: &Path, project: &str) -> Result<Option<Snapshot>> {
    if !path.try_exists()? {
        return Ok(None);
    }
    let s: Snapshot = serde_json::from_slice(&read(path, MAX_SNAPSHOT)?)
        .map_err(|_| error("invalid snapshot"))?;
    if s.schema != SCHEMA || s.project != project {
        return Err(error("wrong schema or project"));
    }
    Ok(Some(s))
}

fn entry(path: &Path, text: &str, hash: String) -> Entry {
    let mut symbols: BTreeMap<String, Vec<(usize, String)>> = BTreeMap::new();
    for (name, line, stamp) in look::symbols(path, text) {
        symbols.entry(name).or_default().push((line, stamp));
    }
    let calls = if path.extension().is_some_and(|e| e == "ahs") {
        ahsare_lang::context::local_calls(text).ok()
    } else {
        None
    };
    Entry {
        hash,
        symbols,
        calls,
    }
}

fn scan(
    root: &Path,
    project: String,
    previous: Option<&Snapshot>,
    ahs_only: bool,
) -> Result<Snapshot> {
    let mut files = BTreeMap::new();
    let mut folders = vec![root.to_path_buf()];
    let mut total = 0;
    let mut visited = 0;
    while let Some(dir) = folders.pop() {
        for item in fs::read_dir(dir)? {
            visited += 1;
            if visited > 100_000 {
                return Err(error("more than 100000 entries"));
            }
            let item = item?;
            let kind = item.file_type()?;
            let path = item.path();
            if kind.is_dir() && !look::skip_directory(&path) && !path.join(".git").try_exists()? {
                folders.push(path);
                continue;
            }
            if !kind.is_file()
                || (ahs_only && path.extension() != Some(std::ffi::OsStr::new("ahs")))
                || !look::indexable(&path)
                || item.file_name().to_string_lossy().starts_with('.')
            {
                continue;
            }
            let rel = path
                .strip_prefix(root)
                .map_err(|_| error("outside project"))?;
            let native = rel
                .to_str()
                .filter(|s| !s.chars().any(char::is_control))
                .ok_or_else(|| error("unrepresentable path"))?;
            #[cfg(windows)]
            let key = native.replace('\\', "/");
            #[cfg(not(windows))]
            let key = native.to_owned();
            let bytes = read(&path, MAX_FILE)?;
            total += bytes.len();
            if total > 256 << 20 {
                return Err(error("more than 256 MiB of source"));
            }
            let hash = digest(&bytes);
            let old = previous.and_then(|s| s.files.get(&key));
            let value = match old {
                Some(e) if e.hash == hash => Entry {
                    hash,
                    symbols: e.symbols.clone(),
                    calls: e.calls.clone(),
                },
                _ => {
                    let text = std::str::from_utf8(&bytes)
                        .map_err(|_| error(&format!("not UTF-8: {key}")))?;
                    entry(&path, text, hash)
                }
            };
            files.insert(key, value);
        }
    }
    Ok(Snapshot {
        schema: SCHEMA.into(),
        project,
        files,
    })
}

// Follow incoming edges in both versions. A removed call must not hide its former caller.
fn review(old: &Entry, new: &Entry, changed: &BTreeSet<&str>) -> BTreeSet<String> {
    let mut reverse: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for graph in [old.calls.as_ref(), new.calls.as_ref()]
        .into_iter()
        .flatten()
    {
        for (caller, callees) in graph {
            for callee in callees {
                reverse.entry(callee).or_default().push(caller);
            }
        }
    }
    let mut pending: Vec<_> = changed.iter().copied().collect();
    let mut result = BTreeSet::new();
    while let Some(name) = pending.pop() {
        if let Some(callers) = reverse.get(name) {
            for &caller in callers {
                if !changed.contains(caller) && result.insert(caller.to_string()) {
                    pending.push(caller);
                }
            }
        }
    }
    result
}

fn diff(before: &Snapshot, now: &Snapshot) -> Vec<Value> {
    let paths: BTreeSet<_> = before.files.keys().chain(now.files.keys()).collect();
    let mut rows = Vec::new();
    for path in paths {
        let old = before.files.get(path);
        let new = now.files.get(path);
        let mut row = match (old, new) {
            (Some(a), Some(b)) if a.hash == b.hash => continue,
            (Some(a), Some(b)) => {
                let mut changed = BTreeSet::new();
                for name in a.symbols.keys().chain(b.symbols.keys()) {
                    let fingerprints = |e: &Entry| {
                        e.symbols
                            .get(name)
                            .into_iter()
                            .flatten()
                            .map(|(_, hash)| hash.clone())
                            .collect::<Vec<_>>()
                    };
                    if fingerprints(a) != fingerprints(b) {
                        changed.insert(name.as_str());
                    }
                }
                json!({"status":"modified", "changed":changed, "review": review(a,b,&changed)})
            }
            (Some(_), None) => json!({"status":"removed"}),
            (None, Some(_)) => json!({"status":"added"}),
            _ => unreachable!(),
        };
        row["path"] = json!(path);
        if path.ends_with(".ahs") && new.is_some_and(|e| e.calls.is_none()) {
            row["unchecked"] = json!(true);
        }
        rows.push(row);
    }
    rows
}

fn locations(now: &Snapshot, name: &str) -> Vec<Value> {
    let mut hits = Vec::new();
    for (path, file) in &now.files {
        if let Some(defs) = file.symbols.get(name) {
            for (line, _) in defs {
                hits.push(json!({"path":path, "line":line, "name":name}));
            }
        }
    }
    hits
}

fn render(report: &Value, machine: bool) -> String {
    if machine {
        return format!("{report}\n");
    }
    let mut out = format!(
        "{} files={} symbols={} unchecked={}\n",
        report["mode"].as_str().unwrap_or(""),
        report["source_files"],
        report["symbols"],
        report["unchecked"]
    );
    if let Some(files) = report["files"].as_array() {
        let label = if report["mode"] == "find" {
            "matches"
        } else {
            "changed"
        };
        out.push_str(&format!("{label}={}\n", files.len()));
        for row in files {
            let path = row["path"].as_str().unwrap_or("");
            if let Some(line) = row["line"].as_u64() {
                out.push_str(&format!(
                    "{path}:{line} {}\n",
                    row["name"].as_str().unwrap_or("")
                ));
                continue;
            }
            out.push_str(&format!("{} {path}", row["status"].as_str().unwrap_or("")));
            for key in ["changed", "review"] {
                if let Some(names) = row[key].as_array().filter(|a| !a.is_empty()) {
                    let names = names.iter().filter_map(Value::as_str).collect::<Vec<_>>();
                    out.push_str(&format!(" {key}={}", names.join(",")));
                }
            }
            if row["unchecked"] == true {
                out.push_str(" unchecked");
            }
            out.push('\n');
        }
    }
    out
}

fn root() -> Result<PathBuf> {
    way_back::project(&std::env::current_dir()?)
}

fn project_key(root: &Path) -> String {
    digest(root.as_os_str().as_encoded_bytes())
}

/// Resolve only a unique named .ahs function, never an arbitrary stored path.
pub fn resolve(name: &str) -> Result<PathBuf> {
    let root = root()?;
    let key = project_key(&root);
    let path = directory()?.join(format!("{key}.json"));
    let old = load(&path, &key)?;
    let now = scan(&root, key, old.as_ref(), true)?;
    let mut hits = now.files.iter().filter(|(p, e)| {
        p.ends_with(".ahs")
            && (e.symbols.contains_key(name)
                || e.calls
                    .as_ref()
                    .is_some_and(|graph| graph.contains_key(name)))
    });
    let (path, _) = hits
        .next()
        .ok_or_else(|| CliError::Diagnostic("E_NAME".into()))?;
    if hits.next().is_some() {
        return Err(CliError::Diagnostic("E_AMBIGUOUS use memory find".into()));
    }
    Ok(root.join(path))
}

pub fn command(args: &[String]) -> Result<()> {
    let usage = || CliError::InvalidArgs(USAGE.into());
    let mut args = args.iter().map(String::as_str);
    let mut mode = "diff";
    let mut query = "";
    let mut machine = false;
    let mut budget = 4096;
    while let Some(arg) = args.next() {
        match arg {
            "save" if mode == "diff" => mode = "save",
            "find" if mode == "diff" => {
                mode = "find";
                query = args.next().ok_or_else(usage)?;
            }
            "--json" => machine = true,
            "--bytes" => budget = args.next().and_then(|n| n.parse().ok()).ok_or_else(usage)?,
            _ => return Err(usage()),
        }
    }
    let root = root()?;
    let key = project_key(&root);
    let dir = directory()?;
    let path = dir.join(format!("{key}.json"));
    // Serialize writers before scanning. Read-only calls never create state.
    let _lock = if mode == "save" {
        if way_back::active() {
            return Err(error("run memory save directly"));
        }
        fs::create_dir_all(&dir)?;
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join(format!("{key}.lock")))?;
        lock.try_lock()
            .map_err(|_| error("another save is running"))?;
        Some(lock)
    } else {
        None
    };
    let old = load(&path, &key)?;
    if old.is_none() && mode == "diff" {
        return Err(error("no baseline: run ahsare memory save"));
    }
    let now = scan(&root, key, old.as_ref(), false)?;
    let symbols: usize = now
        .files
        .values()
        .flat_map(|e| e.symbols.values())
        .map(Vec::len)
        .sum();
    let unchecked = now
        .files
        .iter()
        .filter(|(p, e)| p.ends_with(".ahs") && e.calls.is_none())
        .count();
    let mut report = json!({"schema":SCHEMA, "mode":mode, "source_files":now.files.len(),
        "symbols":symbols, "unchecked":unchecked});
    if mode == "diff" {
        let rows = diff(old.as_ref().expect("baseline checked"), &now);
        report["changed_files"] = json!(rows.len());
        report["files"] = json!(rows);
    } else if mode == "find" {
        let hits = locations(&now, query);
        if hits.is_empty() {
            return Err(CliError::Diagnostic("E_NAME".into()));
        }
        report["files"] = json!(hits);
    }
    let out = render(&report, machine);
    if out.len() > budget {
        return Err(CliError::Diagnostic(format!("E_BUDGET need={}", out.len())));
    }
    if mode == "save" {
        let text = serde_json::to_string(&now).map_err(|_| error("serialization"))?;
        if text.len() as u64 > MAX_SNAPSHOT {
            return Err(error("snapshot too large"));
        }
        write_report_atomically(&path, &text, None, None)?;
    }
    print!("{out}");
    Ok(())
}
