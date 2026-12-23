//! `ahsare do <command>` (docs/DESIGN_V92.md): what any program does to a folder, taken back.
//!
//! The journal of the parent module sees what an Ahsare program does through its own
//! functions. Another program asks nobody. So before it starts a copy of the folder is held,
//! and when it has ended the folder is compared with it; the difference is written as the
//! steps of a run like any other, which `undo`, `redo` and `history` read.
//!
//! The copy is kept beside the runs from one command to the next: only files that changed
//! since are copied again.

use super::*;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Bytes of one folder that are held, unless the host says otherwise.
pub const HOLD_LIMIT: u64 = 2 << 30;
/// Seconds after which what a guarded session left open is settled by whoever looks.
const GUARD_AGE: i64 = 24 * 3600;
/// A file changed this short a time before it was looked at may change again without its
/// time telling so.
const SLACK: i64 = 2_000_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Kind {
    File,
    Dir,
    Link,
}

/// What stood at a path.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Entry {
    kind: Kind,
    len: u64,
    mtime: i64,
    ctime: i64,
    ino: u64,
    mode: u32,
    /// Whether an unchanged time means an unchanged file.
    safe: bool,
    /// The number of the copy; 0: none.
    copy: u64,
    /// Where a link points.
    link: String,
}

impl Entry {
    fn of(path: &Path, m: &std::fs::Metadata) -> Option<Entry> {
        let kind = if m.is_symlink() {
            Kind::Link
        } else if m.is_dir() {
            Kind::Dir
        } else if m.is_file() {
            Kind::File
        } else {
            return None; // a socket, a pipe
        };
        let mtime = m.modified().ok().map_or(0, nanos);
        #[cfg(unix)]
        let (ctime, ino, mode) = {
            use std::os::unix::fs::MetadataExt;
            (
                m.ctime() * 1_000_000_000 + m.ctime_nsec(),
                m.ino(),
                m.mode(),
            )
        };
        #[cfg(not(unix))]
        let (ctime, ino, mode) = (mtime, 0, 0);
        Some(Entry {
            kind,
            len: m.len(),
            mtime,
            ctime,
            ino,
            mode,
            safe: false,
            copy: 0,
            link: match kind {
                Kind::Link => std::fs::read_link(path)
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                _ => String::new(),
            },
        })
    }

    fn same_time(&self, other: &Entry) -> bool {
        (self.len, self.mtime, self.ctime, self.ino, self.mode)
            == (other.len, other.mtime, other.ctime, other.ino, other.mode)
    }
}

fn nanos(t: std::time::SystemTime) -> i64 {
    t.duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as i64)
}

/// By path from the root of the folder; the root itself is the empty path.
type Tree = BTreeMap<PathBuf, Entry>;

/// Everything under `root` but for `skip`. Links are not followed, so nothing outside is
/// reached. Names that are no Unicode text (a log cannot
/// hold them) and folders that cannot be read are counted.
fn walk(root: &Path, skip: &Path) -> (Tree, usize) {
    let (mut out, mut odd) = (Tree::new(), 0);
    let Some(top) = std::fs::symlink_metadata(root)
        .ok()
        .and_then(|m| Entry::of(root, &m))
    else {
        return (out, odd);
    };
    out.insert(PathBuf::new(), top);
    // Level by level: the folders of one level are read side by side.
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
    let mut level = vec![PathBuf::new()];
    while !level.is_empty() {
        let mut next = Vec::new();
        let mut take = |(found, odds): (Vec<(PathBuf, Entry)>, usize)| {
            odd += odds;
            next.extend(
                found
                    .iter()
                    .filter(|(_, e)| e.kind == Kind::Dir)
                    .map(|(p, _)| p.clone()),
            );
            out.extend(found);
        };
        if level.len() < 32 || threads == 1 {
            take(read_dirs(root, skip, &level));
        } else {
            let share = level.len().div_ceil(threads);
            std::thread::scope(|s| {
                let parts: Vec<_> = level
                    .chunks(share)
                    .map(|part| s.spawn(move || read_dirs(root, skip, part)))
                    .collect();
                for part in parts {
                    match part.join() {
                        Ok(found) => take(found),
                        // Not seen is not the same as not there.
                        Err(cause) => std::panic::resume_unwind(cause),
                    }
                }
            });
        }
        level = next;
    }
    (out, odd)
}

/// What stands in each of `dirs`, and how much of it cannot be held.
fn read_dirs(root: &Path, skip: &Path, dirs: &[PathBuf]) -> (Vec<(PathBuf, Entry)>, usize) {
    let (mut out, mut odd) = (Vec::new(), 0);
    for dir in dirs {
        let Ok(names) = std::fs::read_dir(root.join(dir)) else {
            odd += 1;
            continue;
        };
        for e in names.flatten() {
            let whole = e.path();
            if whole == skip {
                continue;
            }
            if e.file_name().to_str().is_none() {
                odd += 1;
                continue;
            }
            if let Some(entry) = e.metadata().ok().and_then(|m| Entry::of(&whole, &m)) {
                out.push((dir.join(e.file_name()), entry));
            }
        }
    }
    (out, odd)
}

fn save(tree: &Tree, to: &Path) -> io::Result<()> {
    let mut text = String::new();
    for (p, e) in tree {
        text.push_str(&serde_json::to_string(&(p, e)).map_err(io::Error::other)?);
        text.push('\n');
    }
    // Written beside and moved into place: a run that is going on holds the old one.
    let beside = to.with_extension("new");
    std::fs::write(&beside, text)?;
    std::fs::rename(beside, to)
}

fn load(from: &Path) -> Option<Tree> {
    std::fs::read_to_string(from)
        .ok()?
        .lines()
        .map(|l| serde_json::from_str::<(PathBuf, Entry)>(l).ok())
        .collect()
}

fn link_or_copy(from: &Path, to: &Path) -> io::Result<()> {
    std::fs::hard_link(from, to).or_else(|_| std::fs::copy(from, to).map(|_| ()))
}

/// What is held before a command.
#[derive(Clone, Debug, Default)]
pub struct Cover {
    pub root: PathBuf,
    pub files: usize,
    pub bytes: u64,
    /// Files copied now; the others were held already.
    pub copied: usize,
    /// Files with no copy: past the limit, not readable, with a name that is no text.
    pub missing: usize,
}

/// A folder that is held while a command runs.
pub struct Held {
    /// `pending/<name>`: what is needed to settle this run, whoever does it.
    folder: PathBuf,
    /// Locked while this process lives.
    lock: Option<File>,
}

fn store_of(home: &Path, root: &Path) -> PathBuf {
    home.join("held")
        .join(blake(root.to_string_lossy().as_bytes()))
}

fn locked(path: &Path) -> io::Result<File> {
    let f = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)?;
    f.lock()?;
    Ok(f)
}

/// Holds `root` as it is now.
pub fn hold(home: &Path, root: &Path, limit: u64, about: Json) -> io::Result<(Held, Cover)> {
    private_dir(home)?;
    let home = &home.canonicalize()?;
    let root = &root.canonicalize()?;
    settle_ended(home);
    let store = store_of(home, root);
    let (copies, index) = (store.join("copies"), store.join("index"));
    private_dir(&copies)?;
    let alone = locked(&store.join("lock"))?;

    let taken = nanos(std::time::SystemTime::now());
    let old = load(&index).unwrap_or_default();
    let (mut tree, odd) = walk(root, home);
    let gone = old.keys().any(|p| !tree.contains_key(p));
    // The time as a number: no copy gets a number a run that still goes on may hold.
    let most = old.values().map(|e| e.copy).max().unwrap_or(0);
    let mut next = (most + 1).max(taken.unsigned_abs());
    let mut wanted: Vec<(&PathBuf, &mut Entry)> = Vec::new();
    let mut cover = Cover {
        root: root.clone(),
        missing: odd,
        ..Cover::default()
    };
    for (p, e) in tree.iter_mut().filter(|(_, e)| e.kind == Kind::File) {
        cover.files += 1;
        cover.bytes += e.len;
        match old.get(p) {
            Some(o) if o.copy > 0 && o.safe && o.same_time(e) => {
                (e.safe, e.copy) = (true, o.copy);
            }
            _ => wanted.push((p, e)),
        }
    }
    if cover.bytes > limit {
        // The largest files are the ones left out.
        let mut room =
            limit.saturating_sub(cover.bytes - wanted.iter().map(|w| w.1.len).sum::<u64>());
        wanted.sort_by_key(|w| w.1.len);
        let mut fit = 0;
        while fit < wanted.len() && wanted[fit].1.len <= room {
            room -= wanted[fit].1.len;
            fit += 1;
        }
        cover.missing += wanted.len() - fit;
        cover.files -= wanted.len() - fit;
        cover.bytes -= wanted[fit..].iter().map(|w| w.1.len).sum::<u64>();
        wanted.truncate(fit);
    }
    for (_, e) in &mut wanted {
        e.copy = next;
        e.safe = e.mtime.max(e.ctime) + SLACK < taken;
        next += 1;
    }
    let failed = AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
    let share = wanted.len().div_ceil(threads).max(1);
    let changed = !wanted.is_empty() || gone;
    cover.copied = wanted.len();
    std::thread::scope(|s| {
        for part in wanted.chunks_mut(share) {
            let (failed, copies) = (&failed, &copies);
            s.spawn(move || {
                for (p, e) in part {
                    let to = copies.join(e.copy.to_string());
                    let _ = std::fs::remove_file(&to);
                    if std::fs::copy(root.join(&**p), &to).is_err() {
                        e.copy = 0;
                        failed.fetch_add(1, Ordering::Relaxed);
                    }
                }
            });
        }
    });
    let failed = failed.into_inner();
    cover.missing += failed;
    cover.copied -= failed;
    cover.files -= failed;
    // An index that would say the same is not written again.
    let same = !changed
        && old.len() == tree.len()
        && tree.iter().all(|(p, e)| {
            e.kind == Kind::File
                || old
                    .get(p)
                    .is_some_and(|o| (o.kind, o.mode, &o.link) == (e.kind, e.mode, &e.link))
        });
    if !same {
        save(&tree, &index)?;
    }

    let pending = home.join("pending");
    private_dir(&pending)?;
    let name = format!("{taken}-{}", std::process::id());
    let lock = locked(&pending.join(format!("{name}.lock")))?;
    let folder = pending.join(name);
    std::fs::create_dir(&folder)?;
    link_or_copy(&index, &folder.join("before"))?;
    let mut about = about;
    about["root"] = json!(root.to_string_lossy());
    std::fs::write(folder.join("about.json"), about.to_string())?;
    if changed {
        drop_unnamed(&pending, &folder, &copies, &tree);
    }
    drop(alone);
    Ok((
        Held {
            folder,
            lock: Some(lock),
        },
        cover,
    ))
}

/// Removes copies the index does not name, when no other run may need them.
fn drop_unnamed(pending: &Path, mine: &Path, copies: &Path, tree: &Tree) {
    let others = std::fs::read_dir(pending)
        .into_iter()
        .flatten()
        .flatten()
        .any(|e| e.path() != mine && e.path().is_dir());
    if others {
        return;
    }
    let named: BTreeSet<u64> = tree.values().map(|e| e.copy).collect();
    for e in std::fs::read_dir(copies).into_iter().flatten().flatten() {
        let n = e.file_name().to_str().and_then(|n| n.parse().ok());
        if n.is_none_or(|n: u64| !named.contains(&n)) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

impl Held {
    /// The command has ended: what it did becomes a run that can be undone.
    pub fn settle(mut self, home: &Path, failed: bool) -> io::Result<Report> {
        let home = &home.canonicalize()?;
        let report = settle(home, &self.folder, failed);
        self.lock = None;
        let _ = std::fs::remove_file(self.folder.with_extension("lock"));
        report
    }
}

/// Runs whose `ahsare do` was killed before it could compare are settled by the next one
/// that looks.
pub fn settle_ended(home: &Path) {
    let Ok(home) = home.canonicalize() else {
        return;
    };
    let mut names: Vec<PathBuf> = std::fs::read_dir(home.join("pending"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    names.sort();
    for folder in names {
        let lock = folder.with_extension("lock");
        // A guarded session holds it from one process to the next: it ends it itself.
        let of = super::about(&folder);
        let age =
            nanos(std::time::SystemTime::now()) / 1_000_000_000 - of["at"].as_i64().unwrap_or(0);
        if of["guard"].is_string() && age < GUARD_AGE {
            continue;
        }
        let Ok(f) = File::open(&lock) else {
            continue;
        };
        if f.try_lock().is_err() {
            continue; // it runs still
        }
        // Between the look and the lock its own process may have done it.
        if folder.is_dir() {
            let _ = settle(&home, &folder, true);
        }
        drop(f);
        if !folder.is_dir() {
            let _ = std::fs::remove_file(lock);
        }
    }
}

fn same_bytes(a: &Path, b: &Path) -> bool {
    use std::io::Read;
    let (Ok(mut a), Ok(mut b)) = (File::open(a), File::open(b)) else {
        return false;
    };
    let (mut x, mut y) = (vec![0; 1 << 16], vec![0; 1 << 16]);
    loop {
        let Ok(n) = a.read(&mut x) else {
            return false;
        };
        if n == 0 {
            return matches!(b.read(&mut y), Ok(0));
        }
        if b.read_exact(&mut y[..n]).is_err() || x[..n] != y[..n] {
            return false;
        }
    }
}

/// Compares the folder with what was held and writes the difference as a run.
fn settle(home: &Path, folder: &Path, failed: bool) -> io::Result<Report> {
    let mut about = super::about(folder);
    let root = PathBuf::from(about["root"].as_str().unwrap_or_default());
    let before = load(&folder.join("before"))
        .ok_or_else(|| io::Error::other("what was held before the command cannot be read"))?;
    let store = store_of(home, &root);
    let alone = locked(&store.join("lock"))?;
    let (now, _) = walk(&root, home);
    let copy = |e: &Entry| store.join("copies").join(e.copy.to_string());

    // The log is read from its end when it is undone: new things go first, then folders come
    // back, then what lay in them, and last who may do what with it.
    let (mut modes, mut files, mut dirs, mut new) = (vec![], vec![], vec![], vec![]);
    let mut kept: Vec<(PathBuf, u64)> = Vec::new();
    for (p, b) in &before {
        let at = root.join(p);
        let n = now.get(p).filter(|n| n.kind == b.kind);
        let changed = match (b.kind, n) {
            (_, None) => true,
            (Kind::Dir, Some(_)) => false,
            (Kind::Link, Some(n)) => n.link != b.link,
            (Kind::File, Some(n)) => {
                if b.copy == 0 {
                    (b.len, b.mtime) != (n.len, n.mtime)
                } else {
                    !(b.safe && b.same_time(n)) && (b.len != n.len || !same_bytes(&copy(b), &at))
                }
            }
        };
        if !changed {
            if n.is_some_and(|n| n.mode != b.mode) && b.kind != Kind::Link {
                modes.push(Step::Mode {
                    path: at,
                    mode: b.mode,
                });
            }
            continue;
        }
        match b.kind {
            Kind::Dir => {
                if cfg!(unix) {
                    modes.push(Step::Mode {
                        path: at.clone(),
                        mode: b.mode,
                    });
                }
                dirs.push(Step::DirGone(at));
            }
            Kind::Link => files.push(Step::LinkGone {
                path: at,
                to: b.link.clone().into(),
            }),
            Kind::File if b.copy == 0 => files.push(Step::Lost(at)),
            Kind::File => {
                kept.push((copy(b), b.len));
                files.push(Step::Replaced {
                    path: at,
                    blob: PathBuf::new(),
                });
            }
        }
    }
    let mut whole: Vec<&PathBuf> = Vec::new();
    for (p, n) in &now {
        let was = before.get(p);
        if whole.last().is_some_and(|w| p.starts_with(w))
            || was.is_some_and(|b| b.kind == n.kind && (n.kind != Kind::Link || b.link == n.link))
        {
            continue;
        }
        if n.kind == Kind::Dir {
            whole.push(p);
            // A folder that is new as a whole goes, and comes back, in one move.
            new.push(Step::Moved {
                from: PathBuf::new(),
                to: root.join(p),
            });
        } else {
            new.push(Step::Created(root.join(p)));
        }
    }
    dirs.reverse();

    if let Some(last) = about["runs_before"].as_u64() {
        let steps: Vec<Step> = [&modes, &files, &dirs, &new]
            .into_iter()
            .flatten()
            .cloned()
            .collect();
        if told_already(home, &root, last, &steps) {
            drop(alone);
            std::fs::remove_dir_all(folder)?;
            return Ok(Report::default());
        }
    }
    if let Some(a) = about.as_object_mut() {
        for k in ["root", "runs_before", "guard", "calls"] {
            a.remove(k);
        }
    }
    begin(Mode::Journal, home.to_path_buf(), about, true);
    let written = with(|s| -> io::Result<()> {
        let Some(s) = s else {
            return Ok(());
        };
        let mut kept = kept.into_iter();
        for mut step in modes.into_iter().chain(files).chain(dirs).chain(new) {
            match &mut step {
                Step::Replaced { blob, .. } => {
                    *blob = s.blob()?;
                    if let Some((from, len)) = kept.next() {
                        link_or_copy(&from, blob)?;
                        s.copied += len;
                    }
                }
                Step::Moved { from, .. } => *from = s.blob()?,
                _ => {}
            }
            s.log(step)?;
        }
        Ok(())
    });
    let report = finish(failed, false);
    drop(alone);
    written?;
    std::fs::remove_dir_all(folder)?;
    Ok(report)
}

/// Ahsare's own runs inside a guarded call (`ahsare undo`, `ahsare script.py`) have logs of
/// their own. Whether those tell all that `steps` tells; if not, they are marked as part of
/// the larger run, so that `undo` does not take the same change back twice.
fn told_already(home: &Path, root: &Path, last: u64, steps: &[Step]) -> bool {
    let inner: Vec<(PathBuf, BTreeSet<PathBuf>)> = super::kept(home)
        .into_iter()
        .filter(|(n, _)| *n > last)
        .map(|(_, f)| (touched(&steps_of(&f), home), f))
        .filter(|(t, f)| {
            let a = super::about(f);
            a["guarded"] != json!(true)
                && a["plan"] != json!(true)
                && !t.is_empty()
                && t.iter().all(|p| p.starts_with(root))
        })
        .map(|(t, f)| (f, t))
        .collect();
    if inner.is_empty() || steps.is_empty() {
        return false;
    }
    let told = touched(steps, home)
        .iter()
        .filter(|p| !p.as_os_str().is_empty())
        .all(|p| {
            inner
                .iter()
                .any(|(_, t)| t.iter().any(|q| p.starts_with(q)))
        });
    if !told {
        for (f, _) in &inner {
            let _ = set_about(f, "inside", json!(true));
        }
    }
    told
}

// ---- a session of an agent: one process before each call, another after it ----

fn guarded(home: &Path, session: &str) -> Vec<(PathBuf, Json)> {
    let mut all: Vec<(PathBuf, Json)> = std::fs::read_dir(home.join("pending"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .map(|p| (super::about(&p), p))
        .filter(|(a, _)| a["guard"].as_str() == Some(session))
        .map(|(a, p)| (p, a))
        .collect();
    all.sort_by(|a, b| a.0.cmp(&b.0));
    all
}

fn session_lock(home: &Path, session: &str) -> io::Result<File> {
    let pending = home.join("pending");
    private_dir(&pending)?;
    locked(&pending.join(format!("session-{}.lock", blake(session.as_bytes()))))
}

/// Before call `id` of `session`: `root` is held, unless another call of the session that
/// has not ended holds it. Calls that overlap are one run.
pub fn open_call(
    home: &Path,
    root: &Path,
    limit: u64,
    session: &str,
    id: &str,
    label: &str,
    mut about: Json,
) -> io::Result<()> {
    private_dir(home)?;
    let (home, root) = (&home.canonicalize()?, &root.canonicalize()?);
    let one = session_lock(home, session)?;
    let call = json!([id, label]);
    let open = guarded(home, session)
        .into_iter()
        .find(|(_, a)| a["root"].as_str() == Some(&*root.to_string_lossy()));
    if let Some((folder, mut a)) = open {
        if let Some(calls) = a["calls"].as_array_mut() {
            calls.push(call.clone());
        }
        if let Some(all) = a["labels"].as_array_mut() {
            all.push(json!(label));
        }
        std::fs::write(folder.join("about.json"), a.to_string())?;
    } else {
        about["guard"] = json!(session);
        about["guarded"] = json!(true);
        about["calls"] = json!([call]);
        about["labels"] = json!([label]);
        about["runs_before"] = json!(super::kept(home).last().map_or(0, |(n, _)| *n));
        hold(home, root, limit, about)?;
    }
    drop(one);
    Ok(())
}

/// After call `id`, or at the end of a turn (`None`: every call): when no call is open any
/// more, what they did becomes a run.
pub fn close_call(home: &Path, session: &str, id: Option<&str>) -> io::Result<Vec<Report>> {
    let home = &home.canonicalize()?;
    let one = session_lock(home, session)?;
    let mut out = Vec::new();
    for (folder, mut a) in guarded(home, session) {
        let mut left = 0;
        if let (Some(id), Some(calls)) = (id, a["calls"].as_array_mut()) {
            let had = calls.len();
            calls.retain(|c| c[0].as_str() != Some(id));
            left = calls.len();
            if left == had {
                continue; // a call of another folder
            }
        }
        if left == 0 {
            let labels: Vec<&str> = a["labels"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Json::as_str)
                .collect();
            let program: String = labels.join(" | ").chars().take(300).collect();
            a["program"] = json!(program);
            if let Some(a) = a.as_object_mut() {
                a.remove("labels");
            }
        }
        std::fs::write(folder.join("about.json"), a.to_string())?;
        if left == 0 {
            out.push(settle(home, &folder, false)?);
            let _ = std::fs::remove_file(folder.with_extension("lock"));
        }
    }
    drop(one);
    if id.is_none() {
        let name = format!("session-{}.lock", blake(session.as_bytes()));
        let _ = std::fs::remove_file(home.join("pending").join(name));
    }
    Ok(out)
}

/// The names, sizes and times of all a folder holds: tells whether someone changed it since,
/// without reading it.
pub(super) fn tree_stat(path: &Path) -> String {
    let (tree, _) = walk(path, Path::new(""));
    let mut all = String::new();
    for (p, e) in tree {
        let (len, time) = match e.kind {
            Kind::File => (e.len, e.mtime),
            _ => (0, 0),
        };
        all.push_str(&format!("{}\0{len}\0{time}\0{}\0", p.display(), e.link));
    }
    format!("stat:{}", blake(all.as_bytes()))
}
