//! A project baseline for the next process. Only paths found by a fresh walk
//! are opened. Cached file names are data, never instructions to read files.
pub(crate) mod agent;
pub(crate) mod cases;
pub(crate) mod change;
pub(crate) mod intent;
mod limits;
pub(crate) mod migrate;
pub(crate) mod workflow;
use crate::commands::{write_report_atomically, CliError, Result};
use crate::{look, way_back};
use ahsare_lang::context::{resolve_id, review, valid_id, ProjectModule, Reverse};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

const SCHEMA: &str = "ahsare.memory.v1";
const USAGE: &str = "memory [save|find NAME|impact @TARGET|cases|test|forget CASE] [--json] [--bytes N]";
const MAX_SNAPSHOT: u64 = 64 << 20;
const MAX_FILE: u64 = 4 << 20;
type Calls = BTreeMap<String, BTreeSet<String>>;

type Node = (String, String);
type Sources = BTreeMap<String, String>;

#[derive(Clone, Default, Serialize, Deserialize)]
struct Entry {
    hash: String,
    // Same-name definitions (e.g. methods of different classes) stay separate.
    symbols: BTreeMap<String, Vec<(usize, String)>>,
    calls: Option<Calls>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    external: BTreeMap<String, BTreeSet<Node>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    lines: BTreeMap<String, usize>,
}

#[derive(Serialize, Deserialize)]
struct Snapshot {
    schema: String,
    #[serde(default)]
    graph_version: u8,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    identities: BTreeMap<String, Node>,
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
    Entry {
        hash,
        symbols,
        ..Entry::default()
    }
}

fn check_sources(files: &mut BTreeMap<String, Entry>, sources: &Sources) {
    // Limit total processing even when many entry points import a large library.
    let mut remaining = 256 << 20;
    for path in sources.keys() {
        let e = files.get_mut(path).expect("walked source");
        e.external.clear();
        e.lines.clear();
        e.calls = None;
        if let Ok(module) = ProjectModule::load(path, sources, &mut remaining) {
            let graph = module.graph();
            e.lines = graph.lines;
            let mut local = Calls::new();
            for (caller, edges) in graph.calls {
                let targets = local.entry(caller.clone()).or_default();
                for (file, name) in edges {
                    if &file == path {
                        targets.insert(name);
                    } else {
                        e.external
                            .entry(caller.clone())
                            .or_default()
                            .insert((file, name));
                    }
                }
            }
            e.calls = Some(local);
        }
    }
}

// Keep only unambiguous markers on checked function headers. A second marker
// in a broken file also prevents a spurious relocation.
fn identities(files: &BTreeMap<String, Entry>, sources: &Sources) -> BTreeMap<String, Node> {
    let mut ids = BTreeMap::new();
    let mut seen = BTreeSet::new();
    for (path, text) in sources {
        if !text.contains("# @id ") {
            continue;
        }
        let lines: BTreeMap<_, _> = files[path].lines.iter().map(|(name, &n)| (n, name)).collect();
        for (i, line) in text.lines().enumerate() {
            if let Some(id) = line.strip_prefix("# @id ").map(str::trim).filter(|id| valid_id(id)) {
                if !seen.insert(id) {
                    ids.remove(id);
                } else if let Some(&name) = lines.get(&(i + 2)) {
                    ids.insert(id.to_owned(), (path.clone(), name.clone()));
                }
            }
        }
    }
    ids
}

fn moves(before: &Snapshot, now: &Snapshot) -> Vec<Value> {
    let mut rows = Vec::new();
    for (id, (path, name)) in &now.identities {
        if let Some((old_path, old_name)) = before.identities.get(id) {
            if old_path != path || old_name != name {
                rows.push(json!({"id":id, "from":{"path":old_path,"name":old_name},
                    "to":{"path":path,"name":name}}));
            }
        }
    }
    rows
}

// Draft queries need the current source map but no symbol index. Keep a
// single walk so exclusions, symlink handling and size limits stay identical.
fn walk_sources(
    root: &Path,
    ahs_only: bool,
    mut visit: impl FnMut(&Path, &str, &str),
) -> Result<Sources> {
    let mut sources = Sources::new();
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
            let text = String::from_utf8(bytes).map_err(|_| error(&format!("not UTF-8: {key}")))?;
            visit(&path, &key, &text);
            if key.ends_with(".ahs") {
                sources.insert(key, text);
            }
        }
    }
    Ok(sources)
}

fn scan(
    root: &Path,
    project: String,
    previous: Option<&Snapshot>,
    ahs_only: bool,
) -> Result<(Snapshot, Sources)> {
    let mut files = BTreeMap::new();
    let sources = walk_sources(root, ahs_only, |path, key, text| {
        let hash = digest(text.as_bytes());
        let value = match previous.and_then(|s| s.files.get(key)) {
            Some(e) if e.hash == hash => e.clone(),
            _ => entry(path, text, hash),
        };
        files.insert(key.to_owned(), value);
    })?;
    // A changed dependency can invalidate a caller whose own bytes are unchanged.
    let reuse = previous.is_some_and(|s| {
        s.graph_version == 2
            && s.files.keys().filter(|p| p.ends_with(".ahs")).count() == sources.len()
            && sources.keys().all(|p| s.files.get(p).is_some_and(|old| old.hash == files[p].hash))
    });
    if !reuse {
        check_sources(&mut files, &sources);
    }
    let identities = identities(&files, &sources);
    Ok((
        Snapshot {
            schema: SCHEMA.into(),
            graph_version: 2,
            identities,
            project,
            files,
        },
        sources,
    ))
}

fn incoming(index: &Snapshot, reverse: &mut Reverse) {
    for (path, file) in &index.files {
        if let Some(graph) = &file.calls {
            for (caller, callees) in graph {
                for callee in callees {
                    reverse
                        .entry((path.clone(), callee.clone()))
                        .or_default()
                        .insert((path.clone(), caller.clone()));
                }
            }
        }
        for (caller, targets) in &file.external {
            for node in targets {
                reverse
                    .entry(node.clone())
                    .or_default()
                    .insert((path.clone(), caller.clone()));
            }
        }
    }
}

// Both versions contribute edges. Removing an import must not hide a former caller.
fn diff(before: &Snapshot, now: &Snapshot) -> Vec<Value> {
    let mut reverse = Reverse::new();
    incoming(before, &mut reverse);
    incoming(now, &mut reverse);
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
                // Import-only edits can redirect a call without changing its body.
                for name in a.external.keys().chain(b.external.keys()) {
                    if a.external.get(name) != b.external.get(name) {
                        changed.insert(name);
                    }
                }
                json!({"status":"modified", "changed":changed, "review":review(&reverse,path,&changed)})
            }
            (Some(e), None) | (None, Some(e)) => {
                let names = e.lines.keys().map(String::as_str).collect();
                json!({"status":if old.is_some() {"removed"} else {"added"}, "review":review(&reverse,path,&names)})
            }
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
                let mut hit = json!({"path":path, "line":line, "name":name});
                if file.lines.get(name) == Some(line) {
                    if let Some((id,_)) = now.identities.iter().find(|(_, (p,n))| p == path && n == name) {
                        hit["id"] = json!(id);
                    }
                }
                hits.push(hit);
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
        let label = if report["mode"] != "diff" {
            "matches"
        } else {
            "changed"
        };
        out.push_str(&format!("{label}={}\n", files.len()));
        for row in files {
            let path = row["path"].as_str().unwrap_or("");
            if let Some(line) = row["line"].as_u64() {
                out.push_str(&format!(
                    "{path}:{line} {}",
                    row["name"].as_str().unwrap_or("")
                ));
            } else {
                out.push_str(&format!("{} {path}", row["status"].as_str().unwrap_or("")));
            }
            if let Some(id) = row["id"].as_str() {
                out.push_str(&format!(" @id:{id}"));
            }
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
    if let Some(moves) = report["relocated"].as_array() {
        for row in moves {
            let from = &row["from"];
            let to = &row["to"];
            out.push_str(&format!("moved @id:{} {}:{} -> {}:{}\n",
                row["id"].as_str().unwrap_or(""),
                from["path"].as_str().unwrap_or(""), from["name"].as_str().unwrap_or(""),
                to["path"].as_str().unwrap_or(""), to["name"].as_str().unwrap_or("")));
        }
    }
    out
}

pub(crate) fn root() -> Result<PathBuf> {
    way_back::project(&std::env::current_dir()?)
}

fn project_key(root: &Path) -> String {
    digest(root.as_os_str().as_encoded_bytes())
}

// IDs are explicit source annotations. Never infer identity from similar bodies.
// Check every occurrence, even in broken files, before accepting an ID.
fn locate(now: &Snapshot, sources: &Sources, query: &str) -> Result<Node> {
    let query = query.strip_prefix('@').unwrap_or(query);
    let ambiguous = || CliError::Diagnostic("E_AMBIGUOUS use explicit FILE FN".into());
    let missing = || CliError::Diagnostic("E_NAME".into());
    if let Some(id) = query.strip_prefix("id:") {
        return resolve_id(sources, id).map_err(CliError::Diagnostic);
    }
    let mut hits = now.files.iter().filter(|(p, e)| {
        p.ends_with(".ahs") && (e.symbols.contains_key(query) || e.lines.contains_key(query))
    });
    let (path, _) = hits.next().ok_or_else(missing)?;
    if hits.next().is_some() {
        return Err(ambiguous());
    }
    Ok((path.clone(), query.into()))
}

pub struct Address {
    pub path: PathBuf,
    pub name: String,
    pub(crate) key: String,
    pub(crate) sources: Sources,
}

impl Address {
    pub fn module(&self) -> Result<ProjectModule<'_>> {
        ProjectModule::load(&self.key, &self.sources, &mut (256 << 20))
            .map_err(CliError::Diagnostic)
    }

    pub fn source(&self) -> &str {
        &self.sources[&self.key]
    }
}

pub(crate) fn draft_sources() -> Result<BTreeMap<String, String>> {
    walk_sources(&root()?, true, |_, _, _| {})
}

pub fn resolve(query: &str) -> Result<Address> {
    let root = root()?;
    let key = project_key(&root);
    let path = directory()?.join(format!("{key}.json"));
    let old = load(&path, &key)?;
    let (now, sources) = scan(&root, key, old.as_ref(), true)?;
    let (key, name) = locate(&now, &sources, query)?;
    Ok(Address {
        path: root.join(&key),
        name,
        key,
        sources,
    })
}

pub fn command(args: &[String]) -> Result<()> {
    if args == ["dna"] {return agent::dna();}
    let usage = || CliError::InvalidArgs(USAGE.into());
    let mut args = args.iter().map(String::as_str);
    let mut mode = "diff";
    let mut query = "";
    let mut machine = false;
    let mut budget = 4096;
    while let Some(arg) = args.next() {
        match arg {
            "save" | "cases" | "test" if mode == "diff" => mode = arg,
            "find" | "impact" | "forget" if mode == "diff" => {
                mode = arg;
                query = args.next().ok_or_else(usage)?;
            }
            "--json" => machine = true,
            "--bytes" => budget = args.next().and_then(|n| n.parse().ok()).ok_or_else(usage)?,
            _ => return Err(usage()),
        }
    }
    if matches!(mode, "cases" | "test" | "forget") {
        return cases::command(mode, query, machine, budget);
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
    let (now, sources) = scan(&root, key, old.as_ref(), mode == "impact")?;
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
        let before = old.as_ref().expect("baseline checked");
        let relocated = moves(before, &now);
        if !relocated.is_empty() {
            report["relocated"] = json!(relocated);
        }
        let rows = diff(before, &now);
        report["changed_files"] = json!(rows.len());
        report["files"] = json!(rows);
    } else if mode == "impact" || (mode == "find" && query.starts_with("@id:")) {
        let (path, name) = locate(&now, &sources, query)?;
        let line = now.files[&path]
            .lines
            .get(&name)
            .ok_or_else(|| CliError::Diagnostic("E_UNCHECKED".into()))?;
        let mut hit = json!({"path":path, "name":name, "line":line});
        if mode == "impact" {
            let mut reverse = Reverse::new();
            incoming(&now, &mut reverse);
            hit["review"] = json!(review(&reverse, &path, &BTreeSet::from([name.as_str()])));
        }
        report["files"] = json!([hit]);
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
