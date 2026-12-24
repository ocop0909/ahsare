//! Everything a program does to the disk, and the way back (docs/DESIGN_V68.md).
//!
//! Every built-in that touches a file goes through this file. A host may open a session:
//!
//! - **a journal** ([`begin`] with [`Mode::Journal`]): the program changes the disk as always,
//!   and before each change what it takes to reverse it is written to a folder of the run.
//!   [`undo`] reads that log backwards. A removed file is moved there, not deleted.
//! - **a plan** ([`Mode::Plan`]): the program sees its own changes and the disk sees none.
//!   What it would have changed is kept, shown, and can be carried out later ([`apply`]).
//!
//! `with transaction():` marks a place in either; an error that leaves the block takes back
//! what happened since. Without a session the functions are the plain ones of `std::fs`.

use serde_json::{json, Value as Json};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{self, ErrorKind, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;

pub mod whole;

/// Bytes one run may copy to be able to undo (moving a removed file costs nothing).
const COPY_LIMIT: u64 = 1 << 30;
/// Runs that are kept, and the bytes of what they keep: past either the oldest go.
const RUNS_KEPT: usize = 100;
const BYTES_KEPT: u64 = 4 << 30;

/// What a session does with changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Carry them out and remember how to reverse them.
    Journal,
    /// Keep them away from the disk.
    Plan,
}

/// One step of the way back.
#[derive(Clone, Debug, PartialEq)]
enum Step {
    /// The path was not there.
    Created(PathBuf),
    /// The file held what `blob` holds.
    Replaced {
        path: PathBuf,
        blob: PathBuf,
    },
    /// The file was `len` bytes long; bytes were added behind them.
    Grew {
        path: PathBuf,
        len: u64,
    },
    Moved {
        from: PathBuf,
        to: PathBuf,
    },
    /// An empty folder was removed.
    DirGone(PathBuf),
    /// A link was removed.
    LinkGone {
        path: PathBuf,
        to: PathBuf,
    },
    Mode {
        path: PathBuf,
        mode: u32,
    },
    /// Changed or removed with no copy: past [`COPY_LIMIT`].
    Lost(PathBuf),
}

impl Step {
    fn to_json(&self) -> Json {
        let s = |p: &Path| p.to_string_lossy().into_owned();
        match self {
            Step::Created(p) => json!({"op": "created", "path": s(p)}),
            Step::Replaced { path, blob } => {
                json!({"op": "replaced", "path": s(path), "blob": s(blob)})
            }
            Step::Grew { path, len } => json!({"op": "grew", "path": s(path), "len": len}),
            Step::Moved { from, to } => json!({"op": "moved", "from": s(from), "to": s(to)}),
            Step::DirGone(p) => json!({"op": "dir_gone", "path": s(p)}),
            Step::LinkGone { path, to } => {
                json!({"op": "link_gone", "path": s(path), "to": s(to)})
            }
            Step::Mode { path, mode } => json!({"op": "mode", "path": s(path), "mode": mode}),
            Step::Lost(p) => json!({"op": "lost", "path": s(p)}),
        }
    }

    fn from_json(v: &Json) -> Option<Step> {
        let p = |k: &str| v[k].as_str().map(PathBuf::from);
        Some(match v["op"].as_str()? {
            "created" => Step::Created(p("path")?),
            "replaced" => Step::Replaced {
                path: p("path")?,
                blob: p("blob")?,
            },
            "grew" => Step::Grew {
                path: p("path")?,
                len: v["len"].as_u64()?,
            },
            "moved" => Step::Moved {
                from: p("from")?,
                to: p("to")?,
            },
            "dir_gone" => Step::DirGone(p("path")?),
            "link_gone" => Step::LinkGone {
                path: p("path")?,
                to: p("to")?,
            },
            "mode" => Step::Mode {
                path: p("path")?,
                mode: v["mode"].as_u64()? as u32,
            },
            "lost" => Step::Lost(p("path")?),
            _ => return None,
        })
    }
}

/// What a plan knows of a path.
#[derive(Clone, Debug)]
enum Node {
    File(Vec<u8>),
    /// The content of a file that is on the disk somewhere (a copy, a move).
    Like(PathBuf),
    /// A folder. `fresh`: made by the program, so nothing of the disk shows through it.
    Dir {
        fresh: bool,
    },
    Gone,
}

struct Session {
    mode: Mode,
    /// Where the run is kept; made with the first change.
    home: PathBuf,
    folder: Option<PathBuf>,
    /// The log, open since the first step.
    log: Option<std::fs::File>,
    about: Json,
    steps: Vec<Step>,
    /// Files whose state before the last mark is safe already; `false`: only their length.
    covered: HashMap<PathBuf, bool>,
    copied: u64,
    blobs: usize,
    nodes: BTreeMap<PathBuf, Node>,
    /// The open `transaction()` blocks: the length of the log, or what the plan held.
    marks: Vec<(usize, BTreeMap<PathBuf, Node>)>,
    commands: Vec<String>,
    held: Vec<String>,
    commands_allowed: bool,
    /// Folders the run made for itself (`tempfile`): nobody misses what happens there.
    own: Vec<PathBuf>,
    /// The file the last change added to, as the program names it: the next line written to
    /// it needs no second look at the path.
    adding: Option<PathBuf>,
}

static SESSION: Mutex<Option<Session>> = Mutex::new(None);

fn with<T>(f: impl FnOnce(&mut Option<Session>) -> T) -> T {
    f(&mut SESSION.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Opens a session for the program this process runs. `home` is the folder of all kept runs;
/// `about` is written beside the log (the program, the time).
pub fn begin(mode: Mode, home: PathBuf, about: Json, commands_allowed: bool) {
    with(|s| {
        *s = Some(Session {
            mode,
            home,
            folder: None,
            log: None,
            about,
            steps: Vec::new(),
            covered: HashMap::new(),
            copied: 0,
            blobs: 0,
            nodes: BTreeMap::new(),
            marks: Vec::new(),
            commands: Vec::new(),
            held: Vec::new(),
            commands_allowed,
            own: Vec::new(),
            adding: None,
        })
    });
}

/// A path from the root, with its folder's links followed, so that one file has one name.
fn key(path: &Path) -> PathBuf {
    let whole = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(path)
    };
    let mut flat = PathBuf::new();
    for part in whole.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                flat.pop();
            }
            other => flat.push(other),
        }
    }
    let Some(last) = flat.file_name().map(|n| n.to_os_string()) else {
        return flat;
    };
    // The nearest folder that is there, by its real name, and the rest as written.
    let mut rest = vec![last];
    let mut up = flat.parent().map(Path::to_path_buf);
    while let Some(dir) = up {
        if let Ok(real) = dir.canonicalize() {
            let mut out = real;
            out.extend(rest.iter().rev());
            return out;
        }
        rest.extend(dir.file_name().map(|n| n.to_os_string()));
        up = dir.parent().map(Path::to_path_buf);
    }
    flat
}

/// [`key`], and for a link to a file the file: what reading and writing reach.
fn target(path: &Path) -> PathBuf {
    let k = key(path);
    match k.canonicalize() {
        Ok(real) if k.is_symlink() => real,
        _ => k,
    }
}

fn blake(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex()[..32].to_string()
}

/// What stands at a path, in one line: to tell later whether someone changed it since.
fn signature(path: &Path) -> String {
    let Ok(m) = std::fs::symlink_metadata(path) else {
        return "absent".into();
    };
    if m.is_symlink() {
        return format!(
            "link:{}",
            std::fs::read_link(path).unwrap_or_default().display()
        );
    }
    if m.is_dir() {
        return "dir".into();
    }
    match std::fs::read(path) {
        Ok(b) => format!("file:{}", blake(&b)),
        Err(_) => "unreadable".into(),
    }
}

/// [`signature`] of a folder with all it holds.
fn tree_signature(path: &Path) -> String {
    let one = signature(path);
    if one != "dir" {
        return one;
    }
    let mut all = String::new();
    let mut names: Vec<_> = std::fs::read_dir(path)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name())
        .collect();
    names.sort();
    for n in names {
        all.push_str(&format!(
            "{}\0{}\0",
            n.to_string_lossy(),
            tree_signature(&path.join(&n))
        ));
    }
    format!("tree:{}", blake(all.as_bytes()))
}

fn tree_size(path: &Path) -> u64 {
    match std::fs::symlink_metadata(path) {
        Ok(m) if m.is_dir() => std::fs::read_dir(path)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| tree_size(&e.path()))
            .sum(),
        Ok(m) => m.len(),
        Err(_) => 0,
    }
}

fn private_dir(p: &Path) -> io::Result<()> {
    let mut b = std::fs::DirBuilder::new();
    b.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
    b.create(p)
}

/// Makes a link at `path` that points to `to`.
fn make_link(path: &Path, to: &Path) -> io::Result<()> {
    #[cfg(unix)]
    return std::os::unix::fs::symlink(to, path);
    #[cfg(windows)]
    {
        let end = path.parent().unwrap_or(Path::new("")).join(to);
        if end.is_dir() {
            std::os::windows::fs::symlink_dir(to, path)
        } else {
            std::os::windows::fs::symlink_file(to, path)
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (path, to);
        Err(ErrorKind::Unsupported.into())
    }
}

fn copy_whole(from: &Path, to: &Path) -> io::Result<()> {
    let m = std::fs::symlink_metadata(from)?;
    if m.is_symlink() {
        #[cfg(unix)]
        return std::os::unix::fs::symlink(std::fs::read_link(from)?, to);
        #[cfg(not(unix))]
        return std::fs::copy(from, to).map(|_| ());
    }
    if m.is_dir() {
        std::fs::create_dir_all(to)?;
        for e in std::fs::read_dir(from)? {
            let e = e?;
            copy_whole(&e.path(), &to.join(e.file_name()))?;
        }
        return Ok(());
    }
    std::fs::copy(from, to).map(|_| ())
}

fn remove_whole(p: &Path) -> io::Result<()> {
    if std::fs::symlink_metadata(p)?.is_dir() {
        std::fs::remove_dir_all(p)
    } else {
        std::fs::remove_file(p)
    }
}

/// `rename`, and on another disk a copy and a removal.
fn carry(from: &Path, to: &Path) -> io::Result<()> {
    if std::fs::rename(from, to).is_ok() {
        return Ok(());
    }
    // Another disk; anything else that is in the way is an error.
    if to.parent().is_some_and(|up| !up.is_dir()) || std::fs::symlink_metadata(to).is_ok() {
        return std::fs::rename(from, to);
    }
    if let Err(e) = copy_whole(from, to) {
        let _ = remove_whole(to);
        return Err(e);
    }
    remove_whole(from)
}

/// The number of a kept run and its folder, newest last.
fn kept(home: &Path) -> Vec<(u64, PathBuf)> {
    let mut all: Vec<(u64, PathBuf)> = std::fs::read_dir(home)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| Some((e.file_name().to_str()?.parse().ok()?, e.path())))
        .collect();
    all.sort();
    all
}

impl Session {
    fn folder(&mut self) -> io::Result<PathBuf> {
        if let Some(f) = &self.folder {
            return Ok(f.clone());
        }
        private_dir(&self.home)?;
        self.home = self.home.canonicalize()?;
        let runs = kept(&self.home);
        let mut bytes = 0;
        for (k, (_, old)) in runs.iter().rev().enumerate() {
            bytes += about(old)["bytes"].as_u64().unwrap_or(0);
            if k + 1 >= RUNS_KEPT || k > 0 && bytes > BYTES_KEPT {
                let _ = std::fs::remove_dir_all(old);
            }
        }
        let mut n = runs.last().map_or(1, |(n, _)| n + 1);
        let folder = loop {
            let f = self.home.join(n.to_string());
            // Two runs may ask at once: whoever makes the folder has the number.
            match std::fs::create_dir(&f) {
                Ok(()) => break f,
                Err(e) if e.kind() == ErrorKind::AlreadyExists => n += 1,
                Err(e) => return Err(e),
            }
        };
        std::fs::create_dir(folder.join("kept"))?;
        std::fs::write(folder.join("about.json"), self.about.to_string())?;
        self.folder = Some(folder.clone());
        Ok(folder)
    }

    fn is_own(&self, p: &Path) -> bool {
        self.own.iter().any(|o| p.starts_with(o))
    }

    /// Writes one step before what it reverses is done, so a run that is killed can be
    /// undone too.
    fn log(&mut self, step: Step) -> io::Result<()> {
        let folder = self.folder()?;
        let mut line = step.to_json().to_string();
        line.push('\n');
        if self.log.is_none() {
            let file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(folder.join("log.jsonl"))?;
            self.log = Some(file);
        }
        if let Some(f) = &mut self.log {
            f.write_all(line.as_bytes())?;
        }
        self.steps.push(step);
        Ok(())
    }

    fn blob(&mut self) -> io::Result<PathBuf> {
        self.blobs += 1;
        Ok(self.folder()?.join("kept").join(self.blobs.to_string()))
    }

    /// Before a file is written over.
    fn before_write(&mut self, p: &Path) -> io::Result<()> {
        if self.is_own(p) || self.covered.get(p) == Some(&true) {
            return Ok(());
        }
        match std::fs::metadata(p) {
            Err(_) => self.log(Step::Created(p.to_path_buf()))?,
            Ok(m) if !m.is_file() => return Ok(()),
            Ok(m) => {
                if self.copied + m.len() > COPY_LIMIT {
                    self.log(Step::Lost(p.to_path_buf()))?;
                } else {
                    let blob = self.blob()?;
                    std::fs::copy(p, &blob)?;
                    self.copied += m.len();
                    self.log(Step::Replaced {
                        path: p.to_path_buf(),
                        blob,
                    })?;
                }
            }
        }
        self.covered.insert(p.to_path_buf(), true);
        Ok(())
    }

    fn before_append(&mut self, p: &Path) -> io::Result<()> {
        if self.is_own(p) || self.covered.contains_key(p) {
            return Ok(());
        }
        match std::fs::metadata(p) {
            Err(_) => return self.before_write(p),
            Ok(m) => self.log(Step::Grew {
                path: p.to_path_buf(),
                len: m.len(),
            })?,
        }
        self.covered.insert(p.to_path_buf(), false);
        Ok(())
    }

    fn uncover(&mut self, p: &Path) {
        self.covered.retain(|k, _| !k.starts_with(p));
    }

    /// Takes a file or a folder away by moving it among what is kept.
    fn stash(&mut self, p: &Path) -> io::Result<()> {
        if self.is_own(p) {
            return remove_whole(p);
        }
        let blob = self.blob()?;
        self.log(Step::Moved {
            from: p.to_path_buf(),
            to: blob.clone(),
        })?;
        self.uncover(p);
        if std::fs::rename(p, &blob).is_ok() {
            return Ok(());
        }
        let size = tree_size(p);
        if self.copied + size > COPY_LIMIT {
            self.log(Step::Lost(p.to_path_buf()))?;
            return remove_whole(p);
        }
        self.copied += size;
        carry(p, &blob)
    }

    // ---- what a plan sees ----

    /// The nearest thing the plan holds at `p` or above it.
    fn node(&self, p: &Path) -> Option<(&Node, bool)> {
        let mut at = Some(p);
        while let Some(here) = at {
            if let Some(n) = self.nodes.get(here) {
                return Some((n, here == p));
            }
            at = here.parent();
        }
        None
    }

    /// Whether the disk shows through at `p`.
    fn open_to_disk(&self, p: &Path) -> bool {
        match self.node(p) {
            None => true,
            Some((Node::Dir { fresh: false }, _)) => true,
            Some(_) => false,
        }
    }

    fn kind(&self, p: &Path) -> Option<bool> {
        match self.node(p) {
            Some((Node::File(_) | Node::Like(_), true)) => Some(false),
            Some((Node::Dir { .. }, true)) => Some(true),
            _ if self.open_to_disk(p) => std::fs::metadata(p).ok().map(|m| m.is_dir()),
            _ => None,
        }
    }

    fn list(&self, p: &Path) -> io::Result<Vec<(String, bool)>> {
        match self.kind(p) {
            None => return Err(ErrorKind::NotFound.into()),
            Some(false) => return Err(ErrorKind::NotADirectory.into()),
            Some(true) => {}
        }
        let mut out: BTreeMap<String, bool> = BTreeMap::new();
        if self.open_to_disk(p) {
            for e in std::fs::read_dir(p).into_iter().flatten().flatten() {
                out.insert(
                    e.file_name().to_string_lossy().into_owned(),
                    e.path().is_dir(),
                );
            }
        }
        for (k, n) in self.nodes.range(p.to_path_buf()..) {
            if !k.starts_with(p) {
                break;
            }
            if k.parent() != Some(p) {
                continue;
            }
            let name = k.file_name().unwrap_or_default().to_string_lossy();
            match n {
                Node::Gone => {
                    out.remove(name.as_ref());
                }
                n => {
                    out.insert(name.into_owned(), matches!(n, Node::Dir { .. }));
                }
            }
        }
        Ok(out.into_iter().collect())
    }

    fn content(&self, p: &Path) -> io::Result<Vec<u8>> {
        match self.node(p) {
            Some((Node::File(b), true)) => Ok(b.clone()),
            Some((Node::Like(real), true)) => std::fs::read(real),
            Some((Node::Dir { .. }, true)) => Err(ErrorKind::IsADirectory.into()),
            _ if self.open_to_disk(p) => std::fs::read(p),
            _ => Err(ErrorKind::NotFound.into()),
        }
    }

    /// Whether something can be put at `p`: its folder is there.
    fn room(&self, p: &Path) -> io::Result<()> {
        match p.parent().map(|d| self.kind(d)) {
            Some(Some(true)) => Ok(()),
            Some(Some(false)) => Err(ErrorKind::NotADirectory.into()),
            _ => Err(ErrorKind::NotFound.into()),
        }
    }

    fn put(&mut self, p: &Path, n: Node) -> io::Result<()> {
        self.room(p)?;
        if self.kind(p) == Some(true) {
            return Err(ErrorKind::IsADirectory.into());
        }
        self.nodes.insert(p.to_path_buf(), n);
        Ok(())
    }

    fn vanish(&mut self, p: &Path) {
        self.nodes.retain(|k, _| !k.starts_with(p));
        self.nodes.insert(p.to_path_buf(), Node::Gone);
    }

    /// `from` with all it holds, as it stands in the plan, placed at `to`.
    fn double(&mut self, from: &Path, to: &Path) -> io::Result<()> {
        match self.kind(from) {
            None => Err(ErrorKind::NotFound.into()),
            Some(false) => {
                let n = match self.node(from) {
                    Some((n @ (Node::File(_) | Node::Like(_)), true)) => n.clone(),
                    _ => Node::Like(from.to_path_buf()),
                };
                self.put(to, n)
            }
            Some(true) => {
                self.room(to)?;
                if self.kind(to).is_none() {
                    self.nodes
                        .insert(to.to_path_buf(), Node::Dir { fresh: true });
                }
                for (name, _) in self.list(from)? {
                    self.double(&from.join(&name), &to.join(&name))?;
                }
                Ok(())
            }
        }
    }
}

/// Runs `plan` in a plan and `direct` on the disk; the second gets the journal, if any.
fn change<T>(
    plan: impl FnOnce(&mut Session) -> io::Result<T>,
    direct: impl FnOnce(Option<&mut Session>) -> io::Result<T>,
) -> io::Result<T> {
    with(|s| match s {
        Some(s) if s.mode == Mode::Plan => plan(s),
        Some(s) => {
            s.adding = None;
            direct(Some(s))
        }
        None => direct(None),
    })
}

fn look<T>(plan: impl FnOnce(&Session) -> T, direct: impl FnOnce() -> T) -> T {
    with(|s| match s {
        Some(s) if s.mode == Mode::Plan => Some(plan(s)),
        _ => None,
    })
    .unwrap_or_else(direct)
}

pub(crate) fn read(p: &Path) -> io::Result<Vec<u8>> {
    look(|s| s.content(&target(p)), || std::fs::read(p))
}

/// Whether the path is a folder; `None` when nothing is there.
pub(crate) fn is_dir(p: &Path) -> Option<bool> {
    look(
        |s| s.kind(&target(p)),
        || std::fs::metadata(p).ok().map(|m| m.is_dir()),
    )
}

pub(crate) fn is_link(p: &Path) -> bool {
    look(
        |s| {
            let k = key(p);
            s.open_to_disk(&k) && k.is_symlink()
        },
        || p.is_symlink(),
    )
}

/// Where a link leads, as it says.
pub(crate) fn link_target(p: &Path) -> io::Result<PathBuf> {
    if !is_link(p) {
        return Err(match is_dir(p) {
            None => io::ErrorKind::NotFound.into(),
            Some(_) => io::ErrorKind::InvalidInput.into(),
        });
    }
    std::fs::read_link(p)
}

/// The names in a folder, each with whether it is a folder.
pub(crate) fn list(p: &Path) -> io::Result<Vec<(String, bool)>> {
    look(
        |s| s.list(&target(p)),
        || {
            let mut out = Vec::new();
            for e in std::fs::read_dir(p)? {
                let e = e?;
                out.push((
                    e.file_name().to_string_lossy().into_owned(),
                    e.path().is_dir(),
                ));
            }
            Ok(out)
        },
    )
}

/// Length, last change (seconds since 1970) and mode.
pub(crate) fn stat(p: &Path) -> io::Result<(u64, f64, u32)> {
    fn of(m: &std::fs::Metadata) -> (u64, f64, u32) {
        let mtime = m
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0.0, |d| d.as_secs_f64());
        #[cfg(unix)]
        let mode = std::os::unix::fs::MetadataExt::mode(m);
        #[cfg(not(unix))]
        let mode = if m.is_dir() { 0o040_777 } else { 0o100_666 };
        (m.len(), mtime, mode)
    }
    let now = || {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0.0, |d| d.as_secs_f64())
    };
    look(
        |s| {
            let k = target(p);
            match s.node(&k) {
                Some((Node::File(b), true)) => Ok((b.len() as u64, now(), 0o100_644)),
                Some((Node::Like(real), true)) => std::fs::metadata(real).map(|m| of(&m)),
                Some((Node::Dir { fresh: true }, true)) => Ok((4096, now(), 0o040_755)),
                _ if s.open_to_disk(&k) => std::fs::metadata(&k).map(|m| of(&m)),
                _ => Err(ErrorKind::NotFound.into()),
            }
        },
        || std::fs::metadata(p).map(|m| of(&m)),
    )
}

pub fn write(p: &Path, bytes: &[u8]) -> io::Result<()> {
    change(
        |s| s.put(&target(p), Node::File(bytes.to_vec())),
        |s| {
            if let Some(s) = s {
                s.before_write(&target(p))?;
            }
            std::fs::write(p, bytes)
        },
    )
}

pub(crate) fn append(p: &Path, bytes: &[u8]) -> io::Result<()> {
    let more = || {
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(p)?
            .write_all(bytes)
    };
    let same = with(|s| {
        s.as_ref().is_some_and(|s| {
            s.mode == Mode::Journal
                && s.adding.as_deref().map(Path::as_os_str) == Some(p.as_os_str())
        })
    });
    if same {
        return more();
    }
    let done = change(
        |s| {
            let k = target(p);
            // A long run of small writes grows one text in place.
            if let Some(Node::File(have)) = s.nodes.get_mut(&k) {
                have.extend_from_slice(bytes);
                return Ok(());
            }
            let mut have = match s.content(&k) {
                Ok(b) => b,
                Err(e) if e.kind() == ErrorKind::NotFound => Vec::new(),
                Err(e) => return Err(e),
            };
            have.extend_from_slice(bytes);
            s.put(&k, Node::File(have))
        },
        |s| {
            if let Some(s) = s {
                s.before_append(&target(p))?;
            }
            more()
        },
    );
    if done.is_ok() {
        with(|s| {
            if let Some(s) = s {
                s.adding = Some(p.to_path_buf());
            }
        });
    }
    done
}

/// The program is in another folder now, and its paths mean other files.
pub(crate) fn elsewhere() {
    with(|s| {
        if let Some(s) = s {
            s.adding = None;
        }
    });
}

/// A file's time of change becomes now; a file that is not there is made.
pub(crate) fn touch(p: &Path) -> io::Result<()> {
    change(
        |s| match s.kind(&target(p)) {
            Some(_) => Ok(()),
            None => s.put(&target(p), Node::File(Vec::new())),
        },
        |s| {
            if let (Some(s), false) = (s, p.exists()) {
                s.before_write(&target(p))?;
            }
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(p)?
                .set_modified(std::time::SystemTime::now())
        },
    )
}

pub(crate) fn mkdir(p: &Path) -> io::Result<()> {
    change(
        |s| {
            let k = key(p);
            if s.kind(&k).is_some() {
                return Err(ErrorKind::AlreadyExists.into());
            }
            s.room(&k)?;
            s.nodes.insert(k, Node::Dir { fresh: true });
            Ok(())
        },
        |s| {
            if let (Some(s), false) = (s, p.is_symlink() || p.exists()) {
                let k = key(p);
                if !s.is_own(&k) {
                    s.log(Step::Created(k))?;
                }
            }
            std::fs::create_dir(p)
        },
    )
}

pub fn mkdir_all(p: &Path) -> io::Result<()> {
    match is_dir(p) {
        Some(true) => return Ok(()),
        Some(false) => return Err(ErrorKind::AlreadyExists.into()),
        None => {}
    }
    if let Some(up) = p.parent().filter(|u| !u.as_os_str().is_empty()) {
        mkdir_all(up)?;
    }
    match mkdir(p) {
        Err(e) if e.kind() == ErrorKind::AlreadyExists => Ok(()),
        other => other,
    }
}

pub(crate) fn remove_file(p: &Path) -> io::Result<()> {
    change(
        |s| {
            let k = key(p);
            match s.kind(&k) {
                Some(false) => {
                    s.vanish(&k);
                    Ok(())
                }
                Some(true) => Err(ErrorKind::IsADirectory.into()),
                None => Err(ErrorKind::NotFound.into()),
            }
        },
        |s| {
            if std::fs::symlink_metadata(p)?.is_dir() {
                return Err(ErrorKind::IsADirectory.into());
            }
            match s {
                Some(s) => s.stash(&key(p)),
                None => std::fs::remove_file(p),
            }
        },
    )
}

pub(crate) fn remove_dir(p: &Path) -> io::Result<()> {
    change(
        |s| {
            let k = key(p);
            if !s.list(&k)?.is_empty() {
                return Err(ErrorKind::DirectoryNotEmpty.into());
            }
            s.vanish(&k);
            Ok(())
        },
        |s| {
            // Done first: a folder that is not empty stays.
            std::fs::remove_dir(p)?;
            match s {
                Some(s) if !s.is_own(&key(p)) => s.log(Step::DirGone(key(p))),
                _ => Ok(()),
            }
        },
    )
}

pub(crate) fn remove_tree(p: &Path) -> io::Result<()> {
    change(
        |s| {
            let k = key(p);
            match s.kind(&k) {
                Some(true) => {
                    s.vanish(&k);
                    Ok(())
                }
                Some(false) => Err(ErrorKind::NotADirectory.into()),
                None => Err(ErrorKind::NotFound.into()),
            }
        },
        |s| {
            if !std::fs::symlink_metadata(p)?.is_dir() {
                return Err(ErrorKind::NotADirectory.into());
            }
            match s {
                Some(s) => s.stash(&key(p)),
                None => std::fs::remove_dir_all(p),
            }
        },
    )
}

/// `rename`; `carried`: on to another disk too (`shutil.move`).
pub(crate) fn rename(from: &Path, to: &Path, carried: bool) -> io::Result<()> {
    let (f, t) = (key(from), key(to));
    if t != f && t.starts_with(&f) {
        return Err(io::Error::new(
            ErrorKind::InvalidInput,
            "a folder cannot be moved into itself",
        ));
    }
    // `shutil.move` of a folder makes the folders on the way to its new place.
    if carried && is_dir(from) == Some(true) {
        if let Some(up) = t.parent() {
            mkdir_all(up)?;
        }
    }
    change(
        |s| {
            let (f, t) = (key(from), key(to));
            if s.kind(&f).is_none() {
                return Err(ErrorKind::NotFound.into());
            }
            if f == t {
                return Ok(());
            }
            if s.kind(&t) == Some(true) && !s.list(&t)?.is_empty() {
                return Err(ErrorKind::DirectoryNotEmpty.into());
            }
            s.double(&f, &t)?;
            s.vanish(&f);
            Ok(())
        },
        |s| {
            let go = || {
                if carried {
                    carry(from, to)
                } else {
                    std::fs::rename(from, to)
                }
            };
            let Some(s) = s else {
                return go();
            };
            let (f, t) = (key(from), key(to));
            if f == t || s.is_own(&f) && s.is_own(&t) {
                return go();
            }
            std::fs::symlink_metadata(from)?;
            if s.is_own(&f) {
                // Out of a folder of the run's own: a new file as far as anyone else sees.
                s.before_write(&t)?;
                return go();
            }
            if t.is_file() {
                s.uncover(&t);
                s.before_write(&t)?;
            } else if t.is_dir() {
                s.log(Step::DirGone(t.clone()))?;
            }
            s.log(Step::Moved {
                from: f.clone(),
                to: t.clone(),
            })?;
            s.uncover(&f);
            s.uncover(&t);
            let done = go();
            if done.is_err() {
                // Nothing moved: the way back has nothing to move either.
                s.steps.pop();
                rewrite_log(s)?;
            }
            done
        },
    )
}

pub(crate) fn copy_file(from: &Path, to: &Path) -> io::Result<()> {
    // Copied onto itself a file would be emptied.
    if target(from) == target(to) && is_dir(from).is_some() {
        return Err(io::Error::new(
            ErrorKind::InvalidInput,
            "source and target are the same file",
        ));
    }
    change(
        |s| s.double(&target(from), &target(to)),
        |s| {
            if let (Some(s), true) = (s, from.is_file()) {
                s.before_write(&target(to))?;
            }
            std::fs::copy(from, to).map(|_| ())
        },
    )
}

pub(crate) fn copy_tree(from: &Path, to: &Path) -> io::Result<()> {
    mkdir_all(to)?;
    for (name, dir) in list(from)? {
        let (a, b) = (from.join(&name), to.join(&name));
        if dir {
            copy_tree(&a, &b)?;
        } else {
            copy_file(&a, &b)?;
        }
    }
    Ok(())
}

pub(crate) fn chmod(p: &Path, mode: u32) -> io::Result<()> {
    change(
        |s| match s.kind(&target(p)) {
            Some(_) => Ok(()),
            None => Err(ErrorKind::NotFound.into()),
        },
        |s| {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let old = std::fs::metadata(p)?.permissions().mode();
                if let Some(s) = s.filter(|s| !s.is_own(&target(p))) {
                    s.log(Step::Mode {
                        path: target(p),
                        mode: old,
                    })?;
                }
                std::fs::set_permissions(p, std::fs::Permissions::from_mode(mode))
            }
            #[cfg(not(unix))]
            {
                let _ = (s, mode);
                std::fs::metadata(p).map(|_| ())
            }
        },
    )
}

/// A folder or a file `tempfile` made on the disk for the run itself.
pub(crate) fn own(p: &Path) {
    with(|s| {
        if let Some(s) = s {
            s.own.push(key(p));
            if s.mode == Mode::Plan {
                // On the disk already, and the program's to use there.
                let n = if p.is_dir() {
                    Node::Dir { fresh: true }
                } else {
                    Node::File(Vec::new())
                };
                s.nodes.insert(key(p), n);
            }
        }
    });
}

/// How many steps the way back has now.
pub(crate) fn steps() -> usize {
    with(|s| s.as_ref().map_or(0, |s| s.steps.len()))
}

/// The folder the run is kept in, made if it has none yet.
pub(crate) fn folder() -> Option<PathBuf> {
    with(|s| {
        s.as_mut()
            .filter(|s| s.mode == Mode::Journal)
            .and_then(|s| s.folder().ok())
    })
}

/// The disk can be brought back to this moment: files written from now on are copied anew.
pub(crate) fn settle() {
    with(|s| {
        if let Some(s) = s {
            s.covered.clear();
            s.adding = None;
        }
    });
}

/// Takes back every step after the first `n` (`tape.rs`; `n` is a moment of [`settle`]).
pub(crate) fn back_to(n: usize) -> io::Result<()> {
    with(|s| match s {
        Some(s) if n <= s.steps.len() => {
            s.marks = vec![(n, BTreeMap::new())];
            take_back(s, 0)
        }
        _ => Ok(()),
    })
}

/// What the steps after the first `n` did to `path`.
pub(crate) enum Since {
    Nothing,
    /// Whether it was there before them.
    Was(bool),
    Unknown,
}

pub(crate) fn since(path: &Path, n: usize) -> Since {
    let path = &key(path);
    with(|s| {
        let Some(s) = s else { return Since::Unknown };
        for step in s.steps.iter().skip(n) {
            match step {
                Step::Created(p) if path.starts_with(p) => return Since::Was(false),
                Step::Moved { from, .. } if from == path => return Since::Was(true),
                Step::Moved { from, to } if path.starts_with(from) || path.starts_with(to) => {
                    return Since::Unknown;
                }
                Step::Replaced { path: p, .. }
                | Step::Grew { path: p, .. }
                | Step::DirGone(p)
                | Step::LinkGone { path: p, .. }
                | Step::Mode { path: p, .. }
                | Step::Lost(p)
                    if p == path =>
                {
                    return Since::Was(true);
                }
                _ => {}
            }
        }
        Since::Nothing
    })
}

/// From here the run writes down what it asked of the world, so that it can be resumed.
pub fn keep_answers() {
    crate::tape::begin();
}

/// Before [`finish`]: what is to be said about a run that was resumed, and for one that
/// failed how many commands need not run again and how many seconds they took.
pub fn answers(failed: bool) -> (Option<String>, Option<(usize, f64)>) {
    let note = crate::tape::settled(failed);
    let kept = if failed {
        crate::tape::failed()
    } else {
        crate::tape::ended_well();
        None
    };
    crate::tape::end();
    (note, kept)
}

/// Goes on with the run kept in `folder` as one run: its steps are this run's, and undoing
/// this run undoes both.
pub fn resume(home: PathBuf, id: Option<u64>, about: Json) -> Result<u64, String> {
    let home = home.canonicalize().unwrap_or(home);
    let here = about["folder"].as_str().unwrap_or("").to_string();
    let mut found = None;
    for (n, folder) in kept(&home).into_iter().rev() {
        let of = self::about(&folder);
        let fits = match id {
            Some(id) => id == n,
            None => of["folder"].as_str() == Some(&here) && folder.join("tape.jsonl").is_file(),
        };
        if fits {
            found = Some((n, folder, of));
            break;
        }
    }
    let Some((n, folder, of)) = found else {
        return Err(match id {
            Some(id) => format!("no run {id} is kept (`ahsare history`)"),
            None => "no run in this folder started another program: there is nothing to go on from, run it again".into(),
        });
    };
    if of["undone"] == json!(true) {
        return Err(format!("run {n} was undone: run the program again"));
    }
    crate::tape::resume(&folder, of["ended"] == "ok").map_err(|e| format!("run {n}: {e}"))?;
    let steps = steps_of(&folder);
    let commands = of["commands"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| c.as_str().map(str::to_string))
        .collect();
    begin(Mode::Journal, home, about, true);
    with(|s| {
        if let Some(s) = s {
            s.folder = Some(folder);
            s.blobs = steps.len() + 1_000_000 * (1 + of["resumed"].as_u64().unwrap_or(0) as usize);
            s.about["resumed"] = json!(of["resumed"].as_u64().unwrap_or(0) + 1);
            s.steps = steps;
            s.commands = commands;
        }
    });
    Ok(n)
}

static SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The program wrote to the error stream, which is shown at once.
pub(crate) fn said() {
    SAID.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// Whether the run so far can be forgotten: it changed no file, started no program and wrote
/// nothing to the error stream. `false` when no session watched it.
pub fn untouched() -> bool {
    !SAID.load(std::sync::atomic::Ordering::Relaxed)
        && with(|s| {
            s.as_ref()
                .is_some_and(|s| s.steps.is_empty() && s.commands.is_empty() && s.own.is_empty())
        })
}

/// Whether the program may start `command` now. A plan holds it back.
pub(crate) fn command(command: &str) -> bool {
    with(|s| match s {
        Some(s) if s.mode == Mode::Plan && !s.commands_allowed => {
            s.held.push(command.to_string());
            false
        }
        Some(s) => {
            if s.commands.len() < 200 {
                s.commands.push(command.to_string());
            }
            true
        }
        None => true,
    })
}

// ---- transactions ----

/// `with transaction():` begins: gives the number of the open block.
pub(crate) fn mark() -> i64 {
    with(|s| {
        let s = s.get_or_insert_with(|| Session {
            mode: Mode::Journal,
            home: std::env::temp_dir().join(format!("ahsare-transactions-{}", std::process::id())),
            folder: None,
            log: None,
            about: json!({}),
            steps: Vec::new(),
            covered: HashMap::new(),
            copied: 0,
            blobs: 0,
            nodes: BTreeMap::new(),
            marks: Vec::new(),
            commands: Vec::new(),
            held: Vec::new(),
            commands_allowed: true,
            own: Vec::new(),
            adding: None,
        });
        // What is safe so far is safe for the whole run, not for this block.
        s.covered.clear();
        s.adding = None;
        s.marks.push((s.steps.len(), s.nodes.clone()));
        s.marks.len() as i64
    })
}

/// The block ended well: its changes are part of what is around it.
pub(crate) fn release(mark: i64) {
    with(|s| {
        if let Some(s) = s {
            s.marks.truncate((mark.max(1) - 1) as usize);
        }
    });
}

/// The block failed: everything since its beginning is taken back.
pub(crate) fn rollback(mark: i64) -> io::Result<()> {
    with(|s| match s {
        Some(s) => take_back(s, (mark.max(1) - 1) as usize),
        None => Ok(()),
    })
}

fn take_back(s: &mut Session, at: usize) -> io::Result<()> {
    let Some((len, nodes)) = s.marks.get(at).cloned() else {
        return Ok(());
    };
    s.marks.truncate(at);
    if s.mode == Mode::Plan {
        s.nodes = nodes;
        return Ok(());
    }
    let back = s.steps.split_off(len);
    s.covered.clear();
    s.adding = None;
    let mut failed = None;
    for step in back.iter().rev() {
        if let Err(e) = reverse(step) {
            failed.get_or_insert(e);
        }
    }
    rewrite_log(s)?;
    failed.map_or(Ok(()), Err)
}

fn rewrite_log(s: &mut Session) -> io::Result<()> {
    let Some(folder) = &s.folder else {
        return Ok(());
    };
    s.log = None;
    let text: String = s
        .steps
        .iter()
        .map(|x| x.to_json().to_string() + "\n")
        .collect();
    std::fs::write(folder.join("log.jsonl"), text)
}

/// Does the opposite of one step. A step whose change never came about has nothing to
/// reverse and is no error.
fn reverse(step: &Step) -> io::Result<()> {
    let quiet = |r: io::Result<()>| match r {
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::AlreadyExists) => Ok(()),
        // Someone put something of theirs into a folder the run made: it stays.
        Err(e) if e.kind() == ErrorKind::DirectoryNotEmpty => Ok(()),
        other => other,
    };
    match step {
        Step::Created(p) => quiet(match std::fs::symlink_metadata(p) {
            Ok(m) if m.is_dir() => std::fs::remove_dir(p),
            _ => std::fs::remove_file(p),
        }),
        Step::Replaced { path, blob } => std::fs::copy(blob, path).map(|_| ()),
        Step::Grew { path, len } => std::fs::OpenOptions::new()
            .write(true)
            .open(path)
            .and_then(|f| f.set_len(*len)),
        Step::Moved { from, to } => {
            if std::fs::symlink_metadata(to).is_err() {
                return Ok(());
            }
            if let Some(up) = from.parent() {
                std::fs::create_dir_all(up)?;
            }
            carry(to, from)
        }
        Step::DirGone(p) => quiet(std::fs::create_dir(p)),
        Step::LinkGone { path, to } => quiet(make_link(path, to)),
        Step::Mode { path, mode } => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(path, std::fs::Permissions::from_mode(*mode))
            }
            #[cfg(not(unix))]
            {
                let _ = (path, mode);
                Ok(())
            }
        }
        Step::Lost(_) => Ok(()),
    }
}

// ---- the end of a run ----

/// What a run did to the disk, or would do.
#[derive(Clone, Debug, Default)]
pub struct Report {
    /// The run's number, when it changed something.
    pub id: Option<u64>,
    /// `(kind, path, detail)`: `new`, `changed`, `removed`, `moved`, `lost`.
    pub changes: Vec<(&'static str, String, String)>,
    /// Programs that ran, or that a plan held back.
    pub commands: Vec<String>,
    pub held: Vec<String>,
}

/// Ends the session. `failed`: the program stopped with an error or a status other than 0;
/// open transactions are taken back then, and with `atomic` everything is.
pub fn finish(failed: bool, atomic: bool) -> Report {
    with(|slot| {
        let Some(mut s) = slot.take() else {
            return Report::default();
        };
        if failed && !s.marks.is_empty() {
            let _ = take_back(&mut s, 0);
        }
        if failed && atomic {
            s.marks = vec![(0, BTreeMap::new())];
            let _ = take_back(&mut s, 0);
        }
        let mut report = Report {
            commands: std::mem::take(&mut s.commands),
            held: std::mem::take(&mut s.held),
            ..Report::default()
        };
        let id_of = |f: &Path| f.file_name().and_then(|n| n.to_str()?.parse().ok());
        if s.mode == Mode::Plan {
            s.about["failed"] = json!(failed);
            let _ = save_plan(&mut s, &mut report);
            report.id = s.folder.as_deref().and_then(id_of);
            for o in &s.own {
                let _ = remove_whole(o);
            }
            return report;
        }
        let Some(folder) = s.folder.clone() else {
            return report;
        };
        // An open file keeps its folder on Windows.
        s.log = None;
        // A run that can be gone on with is kept whatever it changed.
        let tape = folder.join("tape.jsonl");
        if s.steps.is_empty() && !tape.is_file() {
            let _ = std::fs::remove_dir_all(&folder);
            return report;
        }
        report.changes = summary(&s.steps, &s.home);
        report.id = id_of(&folder);
        // Folders that came as a whole: what they hold counts too.
        let arrived: BTreeSet<&Path> = s
            .steps
            .iter()
            .filter_map(|x| match x {
                Step::Moved { from, to } if from.starts_with(&s.home) => Some(to.as_path()),
                _ => None,
            })
            .collect();
        let after: BTreeMap<String, String> = touched(&s.steps, &s.home)
            .into_iter()
            .map(|p| {
                let now = if arrived.contains(p.as_path()) && signature(&p) == "dir" {
                    whole::tree_stat(&p)
                } else {
                    signature(&p)
                };
                (p.to_string_lossy().into_owned(), now)
            })
            .collect();
        s.about["ended"] = json!(if failed { "error" } else { "ok" });
        s.about["after"] = json!(after);
        s.about["bytes"] = json!(tree_size(&folder.join("kept")));
        s.about["commands"] = json!(report.commands);
        let _ = std::fs::write(folder.join("about.json"), s.about.to_string());
        report
    })
}

/// Every path a log changes, but for those among the kept.
fn touched(steps: &[Step], home: &Path) -> BTreeSet<PathBuf> {
    let mut out = BTreeSet::new();
    for s in steps {
        match s {
            Step::Created(p) | Step::DirGone(p) | Step::Lost(p) => {
                out.insert(p.clone());
            }
            Step::Replaced { path, .. }
            | Step::Grew { path, .. }
            | Step::Mode { path, .. }
            | Step::LinkGone { path, .. } => {
                out.insert(path.clone());
            }
            Step::Moved { from, to } => {
                out.insert(from.clone());
                out.insert(to.clone());
            }
        }
    }
    out.retain(|p| !p.starts_with(home));
    out
}

/// A log as what a person would say happened: what is there now against what was before.
fn summary(steps: &[Step], home: &Path) -> Vec<(&'static str, String, String)> {
    // Whether each path was there before the run, by the first step that names it.
    let mut before: BTreeMap<PathBuf, bool> = BTreeMap::new();
    let mut moved: BTreeMap<PathBuf, PathBuf> = BTreeMap::new();
    let mut lost: BTreeSet<PathBuf> = BTreeSet::new();
    let mut folders: BTreeSet<PathBuf> = BTreeSet::new();
    for s in steps {
        let mut first = |p: &Path, was: bool| {
            before.entry(p.to_path_buf()).or_insert(was);
        };
        match s {
            Step::Created(p) => first(p, false),
            Step::DirGone(p) => {
                first(p, true);
                folders.insert(p.clone());
            }
            Step::Lost(p) => {
                first(p, true);
                lost.insert(p.clone());
            }
            Step::Replaced { path, .. }
            | Step::Grew { path, .. }
            | Step::Mode { path, .. }
            | Step::LinkGone { path, .. } => first(path, true),
            Step::Moved { from, to } => {
                first(from, true);
                first(to, false);
                if !to.starts_with(home) && !from.starts_with(home) {
                    let origin = moved.remove(from).unwrap_or_else(|| from.clone());
                    moved.insert(to.clone(), origin);
                }
            }
        }
    }
    let arrived: BTreeSet<&PathBuf> = moved
        .iter()
        .filter(|(to, _)| to.exists())
        .map(|(_, from)| from)
        .collect();
    let mut out: Vec<(&'static str, String, String)> = Vec::new();
    // The folder that came or went last, its line, and the files in it: one line for all.
    let mut whole: Option<(&PathBuf, usize, usize)> = None;
    for (p, was) in &before {
        if p.starts_with(home) {
            continue;
        }
        let is = std::fs::symlink_metadata(p).is_ok();
        let shown = p.to_string_lossy().into_owned();
        let kind = match (was, is) {
            _ if lost.contains(p) => "lost",
            (false, true) => {
                if let Some(from) = moved.get(p) {
                    out.push(("moved", shown, from.to_string_lossy().into_owned()));
                    continue;
                }
                "new"
            }
            (true, true) => "changed",
            (true, false) if arrived.contains(p) => continue,
            (true, false) => "removed",
            (false, false) => continue,
        };
        let folder = p.is_dir() || kind == "removed" && folders.contains(p);
        if let Some((up, line, files)) = &mut whole {
            if p.starts_with(up) && out[*line].0 == kind {
                if !folder {
                    *files += 1;
                    out[*line].2 =
                        format!("folder, {files} file{}", if *files == 1 { "" } else { "s" });
                }
                continue;
            }
        }
        if folder && matches!(kind, "removed" | "new") {
            whole = Some((p, out.len(), 0));
        }
        out.push((kind, shown, if folder { "folder" } else { "" }.to_string()));
    }
    out
}

// ---- plans ----

/// The lines that differ between two texts, as `(removed, added, shown)`.
fn difference(old: &str, new: &str) -> (usize, usize, Vec<String>) {
    let (a, b): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
    let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let tail = a[head..]
        .iter()
        .rev()
        .zip(b[head..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let (x, y) = (&a[head..a.len() - tail], &b[head..b.len() - tail]);
    if x.len().saturating_mul(y.len()) > 4_000_000 {
        return (x.len(), y.len(), Vec::new());
    }
    // The longest lines both keep, from the end back.
    let w = y.len() + 1;
    let mut t = vec![0u32; (x.len() + 1) * w];
    for i in (0..x.len()).rev() {
        for j in (0..y.len()).rev() {
            t[i * w + j] = if x[i] == y[j] {
                t[(i + 1) * w + j + 1] + 1
            } else {
                t[(i + 1) * w + j].max(t[i * w + j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    let (mut gone, mut come) = (0, 0);
    let mut shown = Vec::new();
    let mut at = usize::MAX;
    while i < x.len() || j < y.len() {
        if i < x.len() && j < y.len() && x[i] == y[j] {
            i += 1;
            j += 1;
            continue;
        }
        let line = head + i + 1;
        if at != line && (at == usize::MAX || line > at + 1) {
            shown.push(format!("@@ line {line}"));
        }
        at = line;
        if j >= y.len() || i < x.len() && t[(i + 1) * w + j] >= t[i * w + j + 1] {
            shown.push(format!("-{}", x[i]));
            gone += 1;
            i += 1;
        } else {
            shown.push(format!("+{}", y[j]));
            come += 1;
            j += 1;
        }
    }
    (gone, come, shown)
}

/// Writes what the plan holds as steps that [`apply`] can carry out, and says what they are.
fn save_plan(s: &mut Session, report: &mut Report) -> io::Result<()> {
    let nodes = std::mem::take(&mut s.nodes);
    let own = s.own.clone();
    let mut steps: Vec<Json> = Vec::new();
    let mut blobs: Vec<Vec<u8>> = Vec::new();
    let mut removed: Vec<PathBuf> = Vec::new();
    let text = |p: &Path| p.to_string_lossy().into_owned();
    for (p, n) in nodes
        .iter()
        .filter(|(p, _)| !own.iter().any(|o| p.starts_with(o)))
    {
        // What lies in a folder that goes is gone with it.
        let under = removed.iter().any(|r: &PathBuf| p.starts_with(r));
        let there = std::fs::symlink_metadata(p).ok().filter(|_| !under);
        let was_dir = there.as_ref().is_some_and(|m| m.is_dir());
        match n {
            Node::Gone => {
                if there.is_some() {
                    steps.push(json!({"do": "remove", "path": text(p), "was": tree_signature(p)}));
                    let files = count_files(p);
                    let detail = if was_dir {
                        format!("folder, {files} file{}", if files == 1 { "" } else { "s" })
                    } else {
                        String::new()
                    };
                    report.changes.push(("removed", text(p), detail));
                    removed.push(p.clone());
                }
            }
            Node::Dir { fresh } => {
                if *fresh && there.is_some() {
                    // Removed and made again: what the disk has there goes first.
                    steps.push(json!({"do": "remove", "path": text(p), "was": tree_signature(p)}));
                    report
                        .changes
                        .push(("removed", text(p), "to make room for a folder".into()));
                    removed.push(p.clone());
                }
                if *fresh {
                    steps.push(json!({"do": "mkdir", "path": text(p)}));
                    report.changes.push(("new", text(p), "folder".into()));
                }
            }
            Node::File(_) | Node::Like(_) => {
                let bytes = match n {
                    Node::File(b) => b.clone(),
                    Node::Like(real) => std::fs::read(real)?,
                    _ => Vec::new(),
                };
                if was_dir {
                    steps.push(json!({"do": "remove", "path": text(p), "was": tree_signature(p)}));
                    report
                        .changes
                        .push(("removed", text(p), "folder, for a file".into()));
                    removed.push(p.clone());
                }
                let old = if was_dir || under {
                    None
                } else {
                    std::fs::read(p).ok()
                };
                if old.as_deref() == Some(&bytes[..]) {
                    continue;
                }
                let detail = match (&old, std::str::from_utf8(&bytes)) {
                    (Some(o), Ok(new)) => match std::str::from_utf8(o) {
                        Ok(o) => {
                            let (gone, come, lines) = difference(o, new);
                            let mut d = format!("+{come} -{gone}");
                            for l in lines.iter().take(40) {
                                d.push_str("\n    ");
                                d.extend(l.chars().take(200));
                            }
                            if lines.len() > 40 {
                                d.push_str(&format!("\n    … {} more lines", lines.len() - 40));
                            }
                            d
                        }
                        _ => format!("{} bytes", bytes.len()),
                    },
                    (None, Ok(new)) => match new.lines().count() {
                        1 => "1 line".to_string(),
                        n => format!("{n} lines"),
                    },
                    _ => format!("{} bytes", bytes.len()),
                };
                report.changes.push((
                    if old.is_some() { "changed" } else { "new" },
                    text(p),
                    detail,
                ));
                blobs.push(bytes);
                steps.push(json!({
                    "do": "write", "path": text(p), "blob": blobs.len(), "was": if was_dir || under { Json::Null } else { json!(signature(p)) },
                    "like": match n { Node::Like(r) => text(r), _ => String::new() },
                }));
            }
        }
    }
    // A plan of nothing is kept too: `ahsare apply` means the last plan, not one before it.
    // A plan whose program asked for other programs is not the whole of what it does.
    s.about["held"] = json!(report.held);
    s.about["plan"] = json!(true);
    let folder = s.folder()?;
    for (k, b) in blobs.iter().enumerate() {
        std::fs::write(folder.join("kept").join((k + 1).to_string()), b)?;
    }
    std::fs::write(folder.join("plan.json"), json!(steps).to_string())
}

fn count_files(p: &Path) -> usize {
    match std::fs::symlink_metadata(p) {
        Ok(m) if m.is_dir() => std::fs::read_dir(p)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| count_files(&e.path()))
            .sum(),
        Ok(_) => 1,
        Err(_) => 0,
    }
}

// ---- kept runs ----

/// A run that is kept, for `ahsare history`.
#[derive(Clone, Debug)]
pub struct Kept {
    pub id: u64,
    pub about: Json,
    pub plan: bool,
    pub undone: bool,
    pub changes: Vec<(&'static str, String, String)>,
}

fn real(home: &Path) -> PathBuf {
    home.canonicalize().unwrap_or_else(|_| home.to_path_buf())
}

fn about(folder: &Path) -> Json {
    std::fs::read_to_string(folder.join("about.json"))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_else(|| json!({}))
}

fn set_about(folder: &Path, name: &str, value: Json) -> Result<(), String> {
    let mut a = about(folder);
    a[name] = value;
    std::fs::write(folder.join("about.json"), a.to_string()).map_err(|e| e.to_string())
}

fn steps_of(folder: &Path) -> Vec<Step> {
    std::fs::read_to_string(folder.join("log.jsonl"))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| Step::from_json(&serde_json::from_str(l).ok()?))
        .collect()
}

/// The kept runs, newest first.
pub fn history(home: &Path) -> Vec<Kept> {
    let home = &real(home);
    kept(home)
        .into_iter()
        .rev()
        .map(|(id, folder)| {
            let a = about(&folder);
            Kept {
                id,
                plan: a["plan"] == json!(true),
                undone: a["undone"] == json!(true),
                changes: summary(&steps_of(&folder), home),
                about: a,
            }
        })
        .collect()
}

/// Whether a run was started in the project `now` stands in, or changed a file there. The
/// project: the nearest folder with `.git`, or the folder itself.
fn of_here(run: &Json, now: &Json) -> bool {
    let place = |a: &Json| {
        let p = PathBuf::from(a["folder"].as_str()?);
        Some(p.canonicalize().unwrap_or(p))
    };
    let Some(here) = place(now) else {
        return true;
    };
    let root = here.ancestors().find(|d| d.join(".git").exists());
    let root = root.unwrap_or(here.as_path());
    let changed = run["after"].as_object().into_iter().flatten();
    place(run).is_none_or(|p| p.starts_with(root))
        || changed.into_iter().any(|(p, _)| Path::new(p).starts_with(root))
}

/// Reverses a run (when `id` is `None` the last one of this project that is not undone yet:
/// another program may be at work in another one). Refuses when a
/// file it would touch was changed since, unless `force`. The undo is a run of its own: it
/// can be undone. `redo`: undo the last undo.
pub fn undo(
    home: &Path,
    id: Option<u64>,
    force: bool,
    redo: bool,
    now: Json,
) -> Result<(u64, Report), String> {
    let home = &real(home);
    let runs = kept(home);
    let is_undo = |a: &Json| a["undoes"].is_u64();
    let (id, folder) = match id {
        Some(id) => runs.into_iter().find(|(n, _)| *n == id).ok_or_else(|| {
            format!("There is no run {id}; `ahsare history` lists the runs that are kept")
        })?,
        None => {
            let mut elsewhere = None;
            let mut found = None;
            for (n, f) in runs.into_iter().rev() {
                let a = about(&f);
                if a["plan"] == json!(true)
                    || a["undone"] == json!(true)
                    || a["inside"] == json!(true)
                    || is_undo(&a) != redo
                {
                    continue;
                }
                if of_here(&a, &now) {
                    found = Some((n, f));
                    break;
                }
                elsewhere.get_or_insert((n, a["folder"].as_str().unwrap_or("?").to_string()));
            }
            found.ok_or_else(|| match (elsewhere, redo) {
                (Some((n, folder)), _) => format!(
                    "No run that is kept changed anything in this project. The last one elsewhere is run {n}, in {folder}: name its number to take it back"
                ),
                (None, true) => "There is no undo to take back".into(),
                (None, false) => "No run that is kept changed anything".into(),
            })?
        }
    };
    let a = about(&folder);
    if a["plan"] == json!(true) {
        return Err(format!("Run {id} is a plan: it changed nothing"));
    }
    if a["undone"] == json!(true) {
        return Err(format!("Run {id} is undone already"));
    }
    let steps = steps_of(&folder);
    if !force {
        let changed: Vec<&str> = a["after"]
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(p, sig)| {
                let p = Path::new(p);
                let now = if sig.as_str().is_some_and(|s| s.starts_with("stat:")) {
                    whole::tree_stat(p)
                } else {
                    signature(p)
                };
                Some(now.as_str()) != sig.as_str()
            })
            .map(|(p, _)| p.as_str())
            .collect();
        if !changed.is_empty() {
            return Err(format!(
                "Run {id} is not undone: changed since then: {}. `--force` puts back what was there before the run all the same",
                changed.join(", ")
            ));
        }
        for s in &steps {
            if let Step::Replaced { blob, .. } = s {
                if !blob.exists() {
                    return Err(format!("Run {id} cannot be undone: a copy it kept is gone"));
                }
            }
        }
    }
    let mut about_undo = now;
    about_undo["undoes"] = json!(id);
    about_undo["program"] = json!(format!("undo {id}"));
    begin(Mode::Journal, home.to_path_buf(), about_undo, true);
    let mut failed = None;
    for s in steps.iter().rev() {
        if let Err(e) = reverse_kept(s) {
            failed.get_or_insert(format!("{e} ({})", s.to_json()));
        }
    }
    let report = finish(false, false);
    if let Some(e) = failed {
        return Err(format!("Run {id} is undone only in part: {e}"));
    }
    set_about(&folder, "undone", json!(true))?;
    // Undoing an undo: the first run stands again.
    if let Some(first) = a["undoes"].as_u64() {
        let _ = set_about(&home.join(first.to_string()), "undone", json!(false));
    }
    Ok((id, report))
}

/// [`reverse`] through the functions above, so that the undo is in a journal too.
fn reverse_kept(step: &Step) -> io::Result<()> {
    let gone = |p: &Path| std::fs::symlink_metadata(p).is_err();
    match step {
        Step::Created(p) => match std::fs::symlink_metadata(p) {
            Err(_) => Ok(()),
            Ok(m) if m.is_dir() => match remove_dir(p) {
                Err(e) if e.kind() == ErrorKind::DirectoryNotEmpty => Ok(()),
                other => other,
            },
            Ok(_) => remove_file(p),
        },
        Step::Replaced { path, blob } => {
            if path.is_dir() {
                return Err(ErrorKind::IsADirectory.into());
            }
            match copy_file(blob, path) {
                // A file nobody may write to, but which was replaced all the same.
                Err(e) if e.kind() == ErrorKind::PermissionDenied && path.is_file() => {
                    remove_file(path)?;
                    copy_file(blob, path)
                }
                other => other,
            }
        }
        Step::Grew { path, len } => {
            let mut b = std::fs::read(path)?;
            b.truncate(*len as usize);
            write(path, &b)
        }
        Step::Moved { to, .. } if gone(to) => Ok(()),
        Step::Moved { from, to } => {
            if let Some(up) = from.parent() {
                mkdir_all(up)?;
            }
            rename(to, from, true)
        }
        Step::DirGone(p) if gone(p) => mkdir(p),
        Step::DirGone(_) | Step::Lost(_) => Ok(()),
        Step::LinkGone { path, to } => change(
            |_| Err(ErrorKind::Unsupported.into()),
            |s| {
                if let Some(s) = s {
                    s.log(Step::Created(key(path)))?;
                }
                make_link(path, to)
            },
        ),
        Step::Mode { path, mode } => chmod(path, *mode),
    }
}

/// Carries out a kept plan (the last one when `id` is `None`), as a run that can be undone.
/// Refuses when a file it was made for has changed.
pub fn apply(home: &Path, id: Option<u64>, now: Json) -> Result<(u64, Report), String> {
    let home = &real(home);
    let (id, folder) = kept(home)
        .into_iter()
        .rev()
        .find(|(n, f)| match id {
            Some(id) => *n == id,
            None => f.join("plan.json").is_file() && of_here(&about(f), &now),
        })
        .ok_or("There is no plan of this project to apply; `ahsare plan <file>` makes one")?;
    let a = about(&folder);
    let steps: Vec<Json> = std::fs::read_to_string(folder.join("plan.json"))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .ok_or(format!("Run {id} is no plan"))?;
    if a["applied"].is_u64() {
        return Err(format!(
            "Plan {id} is applied already, as run {}",
            a["applied"]
        ));
    }
    if a["held"].as_array().is_some_and(|h| !h.is_empty()) {
        return Err(format!(
            "Plan {id} is not the whole program: it asked for other programs, which a plan does not start. Run the program itself (`ahsare undo` takes its files back), or plan it with `--commands`"
        ));
    }
    if a["failed"] == json!(true) {
        return Err(format!(
            "Plan {id} is of a program that stopped with an error: mend it and plan it again"
        ));
    }
    if steps.is_empty() {
        return Err(format!("Plan {id} changes nothing"));
    }
    let path = |s: &Json| PathBuf::from(s["path"].as_str().unwrap_or_default());
    let changed: Vec<String> = steps
        .iter()
        .filter(|s| {
            s["was"].is_string() && {
                let now = if s["do"] == "remove" {
                    tree_signature(&path(s))
                } else {
                    signature(&path(s))
                };
                s["was"] != json!(now)
            }
        })
        .map(|s| s["path"].as_str().unwrap_or_default().to_string())
        .collect();
    if !changed.is_empty() {
        return Err(format!(
            "Plan {id} is out of date: changed since it was made: {}. Make it again",
            changed.join(", ")
        ));
    }
    let mut about_run = now;
    about_run["program"] = json!(format!(
        "apply {id} ({})",
        a["program"].as_str().unwrap_or("")
    ));
    begin(Mode::Journal, home.to_path_buf(), about_run, true);
    let mut done = Ok(());
    for s in &steps {
        let p = path(s);
        done = match s["do"].as_str() {
            Some("remove") if p.is_dir() && !p.is_symlink() => remove_tree(&p),
            Some("remove") => remove_file(&p),
            Some("mkdir") => mkdir_all(&p),
            _ => std::fs::read(folder.join("kept").join(s["blob"].to_string()))
                .and_then(|b| write(&p, &b))
                .and_then(|()| {
                    // A copy or a move keeps the mode of the file it is of.
                    match s["like"].as_str().filter(|l| !l.is_empty()) {
                        Some(l) if Path::new(l).is_file() => {
                            stat(Path::new(l)).and_then(|(_, _, m)| chmod(&p, m & 0o7777))
                        }
                        _ => Ok(()),
                    }
                }),
        };
        if done.is_err() {
            break;
        }
    }
    let failed = done.is_err();
    let report = finish(failed, true);
    done.map_err(|e| format!("Plan {id} is not applied, and nothing is changed: {e}"))?;
    set_about(&folder, "applied", json!(report.id))?;
    Ok((id, report))
}
