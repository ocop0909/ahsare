//! What a program asked of the world and what it was answered, in order (docs/DESIGN_V72.md).
//!
//! Every way out of a program goes through [`around`]: files, other programs, the clock, the
//! keyboard. While a run is kept (`disk.rs`), each question is written down with its answer.
//! When the run fails, `ahsare resume` runs the mended program from its first line: as long
//! as it asks what the run before asked, it is given the answers of that run, and nothing is
//! done twice. From the first question that is another, or whose answer may be out of date,
//! everything is done for real, on a disk that is taken back to where it stood at that point.

use crate::error::LangError;
use crate::value::{List, Value};
use serde_json::{json, Value as Json};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Questions one run may keep. A longer one is resumed up to here.
const MOST: usize = 100_000;
/// Bytes of answers one run may keep.
const MOST_BYTES: usize = 64 << 20;
/// A longer text read from a file is read again when it is asked for.
const LONG_TEXT: usize = 256 << 10;

/// What a question is about, which decides what its answer is worth later.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ask {
    /// Something on the disk: good as long as nobody changed it since.
    Look,
    /// A change of the disk by the program itself: done already.
    Change,
    /// Another program: done already, whatever it did.
    Command,
    /// The clock, the keyboard, the start of a random row: what was said stays said.
    Told,
    /// Where the program stands (`os.chdir`): done again, for the process is a new one.
    Stand,
}

#[derive(Clone, Debug)]
struct Entry {
    ask: Ask,
    hash: String,
    /// `subprocess.run ["git", "clone", ..]`: for people.
    text: String,
    answer: Result<Answer, String>,
    /// Steps the journal had when the answer was given.
    steps: usize,
    at: f64,
    took: f64,
}

#[derive(Clone, Debug)]
enum Answer {
    Value(Value),
    /// Too long to keep: ask again.
    Again,
}

#[derive(Default)]
struct Tape {
    /// Written down, or being given back.
    entries: Vec<Entry>,
    /// How many of `entries` came from the run before and were given back.
    given: usize,
    /// `Some`: the run before is being given back; the time it ended.
    back: Option<f64>,
    /// Changes given back since the last command: what is done again when the disk is taken
    /// back to that command.
    since: Vec<(String, Vec<Value>, usize)>,
    /// Entries written to the file already.
    written: usize,
    bytes: usize,
    full: bool,
    /// Said once, when the run goes on by itself.
    note: Option<String>,
    /// Commands of the run before that are past the point where it went on.
    left: Vec<String>,
    /// The mended program is another one before its first command: it was stopped.
    refused: Option<String>,
}

static TAPE: Mutex<Option<Tape>> = Mutex::new(None);

fn with<T>(f: impl FnOnce(&mut Option<Tape>) -> T) -> T {
    f(&mut TAPE.lock().unwrap_or_else(|e| e.into_inner()))
}

fn seconds(t: SystemTime) -> f64 {
    t.duration_since(UNIX_EPOCH)
        .unwrap_or(Duration::ZERO)
        .as_secs_f64()
}

/// Starts writing down.
pub(crate) fn begin() {
    with(|t| *t = Some(Tape::default()));
}

pub(crate) fn end() {
    with(|t| *t = None);
}

// ---- values as JSON ----

fn to_json(v: &Value) -> Option<Json> {
    Some(match v {
        Value::Unit => Json::Null,
        Value::Bool(b) => json!(b),
        Value::Int(n) => json!(n),
        Value::Float(f) => json!({"f": f.to_bits().to_string()}),
        Value::Str(s) => json!(s.as_str()),
        Value::List(l) => {
            if let Some(data) = crate::pybytes::of(v) {
                let hex: String = data.iter().map(|b| format!("{b:02x}")).collect();
                return Some(json!({ "b": hex }));
            }
            let items = l.iter().map(|x| to_json(&x)).collect::<Option<Vec<_>>>()?;
            if l.is_tuple() {
                json!({ "t": items })
            } else {
                Json::Array(items)
            }
        }
        Value::Map(m) => {
            let pairs = m
                .iter()
                .map(|(k, x)| Some(json!([k.as_str(), to_json(x)?])))
                .collect::<Option<Vec<_>>>()?;
            json!({ "m": pairs })
        }
        _ => return None,
    })
}

fn from_json(j: &Json) -> Option<Value> {
    Some(match j {
        Json::Null => Value::Unit,
        Json::Bool(b) => Value::Bool(*b),
        Json::Number(n) => Value::Int(n.as_i64()?),
        Json::String(s) => Value::Str(crate::Text::from(s.as_str())),
        Json::Array(items) => Value::list(items.iter().map(from_json).collect::<Option<_>>()?),
        Json::Object(o) => {
            if let Some(f) = o.get("f") {
                Value::Float(f64::from_bits(f.as_str()?.parse().ok()?))
            } else if let Some(b) = o.get("b") {
                let digits = b.as_str()?.as_bytes();
                let data = digits
                    .chunks(2)
                    .map(|two| u8::from_str_radix(std::str::from_utf8(two).ok()?, 16).ok())
                    .collect::<Option<Vec<u8>>>()?;
                crate::pybytes::value(&data)
            } else if let Some(t) = o.get("t") {
                let items = t.as_array()?.iter().map(from_json).collect::<Option<_>>()?;
                Value::List(List::new(items).into_tuple(true))
            } else {
                let mut m = crate::Dict::new();
                for pair in o.get("m")?.as_array()? {
                    m.insert(pair.get(0)?.as_str()?, from_json(pair.get(1)?)?);
                }
                Value::map(m)
            }
        }
    })
}

fn size_of(v: &Value) -> usize {
    match v {
        Value::Str(s) => s.len() + 16,
        Value::List(l) => l.iter().map(|x| size_of(&x)).sum::<usize>() + 16,
        Value::Map(m) => m.iter().map(|(k, x)| k.len() + size_of(x)).sum::<usize>() + 16,
        _ => 16,
    }
}

fn hash_of(op: &str, args: &[Value]) -> String {
    let mut h = blake3::Hasher::new();
    h.update(op.as_bytes());
    for a in args {
        h.update(b"\0");
        match a {
            // The texts of long writes are not turned into JSON for this.
            Value::Str(s) => h.update(s.as_bytes()),
            other => h.update(to_json(other).unwrap_or_default().to_string().as_bytes()),
        };
    }
    h.finalize().to_hex()[..24].to_string()
}

fn text_of(op: &str, args: &[Value]) -> String {
    let mut out = match args.first() {
        Some(Value::Str(s)) => s.to_string(),
        Some(Value::List(l)) => {
            let words: Vec<String> = l.iter().map(|w| w.to_string()).collect();
            words.join(" ")
        }
        _ => String::new(),
    };
    if out.chars().count() > 80 {
        out = out.chars().take(79).chain(['…']).collect();
    }
    let out = out.replace('\n', " ");
    if op == "run" {
        out
    } else {
        format!("{op} {out}").trim_end().to_string()
    }
}

impl Entry {
    fn to_json(&self) -> Json {
        let answer = match &self.answer {
            Ok(Answer::Value(v)) => json!({ "v": to_json(v) }),
            Ok(Answer::Again) => json!({}),
            Err(e) => json!({ "e": e }),
        };
        json!({
            "ask": match self.ask {
                Ask::Look => "look",
                Ask::Change => "change",
                Ask::Command => "command",
                Ask::Told => "told",
                Ask::Stand => "stand",
            },
            "hash": self.hash, "text": self.text, "answer": answer,
            "steps": self.steps, "at": self.at, "took": self.took,
        })
    }

    fn from_json(j: &Json) -> Option<Entry> {
        let a = &j["answer"];
        Some(Entry {
            ask: match j["ask"].as_str()? {
                "look" => Ask::Look,
                "change" => Ask::Change,
                "command" => Ask::Command,
                "told" => Ask::Told,
                "stand" => Ask::Stand,
                _ => return None,
            },
            hash: j["hash"].as_str()?.to_string(),
            text: j["text"].as_str()?.to_string(),
            answer: match (a.get("v"), a.get("e")) {
                (Some(v), _) => Ok(Answer::Value(from_json(v)?)),
                (_, Some(e)) => Err(e.as_str()?.to_string()),
                _ => Ok(Answer::Again),
            },
            steps: j["steps"].as_u64()? as usize,
            at: j["at"].as_f64()?,
            took: j["took"].as_f64()?,
        })
    }

    /// Whether it is a command that did not do what it was for.
    fn failed(&self) -> bool {
        match &self.answer {
            Err(_) => true,
            Ok(Answer::Value(Value::List(l))) if self.ask == Ask::Command => {
                l.first() != Some(Value::Int(0))
            }
            _ => false,
        }
    }
}

// ---- the questions ----

/// The last time anything about the path changed; `None` when nothing is there.
fn changed_at(p: &Path) -> Option<f64> {
    let m = std::fs::metadata(p).ok()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Some(m.ctime() as f64 + m.ctime_nsec() as f64 / 1e9)
    }
    #[cfg(not(unix))]
    {
        m.modified().ok().map(seconds)
    }
}

/// Whether what is at `p` is as the run before left it. `found`: it saw something there.
fn as_it_was(p: &Path, found: bool, since: f64) -> bool {
    match changed_at(p) {
        Some(at) => at <= since,
        // Not there now: it was not then, or the run took it away itself.
        None => {
            !found || {
                let up = p.parent().filter(|u| !u.as_os_str().is_empty());
                changed_at(up.unwrap_or(Path::new("."))).is_some_and(|at| at <= since)
            }
        }
    }
}

/// The names an answer of `listdir` holds.
fn names_in(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::Str(s) => out.push(s.to_string()),
        Value::List(l) => l.iter().for_each(|x| names_in(&x, out)),
        _ => {}
    }
}

/// Whether a folder lists what it listed, but for what the run before put into it later.
fn lists_the_same(dir: &Path, was: &Value, since: f64) -> bool {
    if changed_at(dir).is_some_and(|at| at <= since) {
        return true;
    }
    let mut before = Vec::new();
    names_in(was, &mut before);
    let Ok(now) = std::fs::read_dir(dir) else {
        return false;
    };
    let now: Vec<String> = now
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    before.iter().all(|n| now.contains(n))
        && now
            .iter()
            .filter(|n| !before.contains(n))
            .all(|n| changed_at(&dir.join(n)).is_some_and(|at| at <= since))
}

/// The files a question is about, as far as it names them.
fn named(args: &[Value]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut take = |v: &Value| {
        if let Value::Str(s) = v {
            if !s.is_empty() && s.len() < 4096 {
                out.push(PathBuf::from(s.as_str()));
            }
        }
    };
    for a in args.iter().take(1) {
        match a {
            Value::List(l) => l.iter().for_each(|x| take(&x)),
            other => take(other),
        }
    }
    out
}

/// Whether the answer the run before got is still the answer.
fn still_true(e: &Entry, args: &[Value], ended: f64) -> bool {
    match e.ask {
        Ask::Told | Ask::Change | Ask::Stand => true,
        // Nobody touched it since; and a text that was not kept must not have been changed
        // by the run itself after it read it.
        Ask::Look => {
            let since = match e.answer {
                Ok(Answer::Again) => e.at,
                _ => ended,
            };
            let found = !matches!(
                e.answer,
                Err(_) | Ok(Answer::Value(Value::Bool(false) | Value::Unit))
            );
            named(args).iter().all(|p| match &e.answer {
                Ok(Answer::Value(v @ Value::List(_)))
                    if e.text.starts_with("listdir") || e.text.starts_with("split_dir") =>
                {
                    lists_the_same(p, v, since)
                }
                _ => as_it_was(p, found, since),
            })
        }
        // A file the command was given by name (`python3 step.py`) may be what was mended.
        Ask::Command => named(args)
            .iter()
            .filter(|p| p.is_file())
            .all(|p| changed_at(p).is_none_or(|at| at <= ended)),
    }
}

/// The mended program looks at something the run before did not look at. What it would have
/// seen then, if that can be told: the look comes in between, and the run before is given
/// back from the same place on (docs/DESIGN_V99.md).
fn looked_then(t: &Tape, op: &str, args: &[Value]) -> Option<bool> {
    let only_there = op == "exists";
    let (steps, at) = match t.given.checked_sub(1) {
        Some(k) => (t.entries[k].steps, t.entries[k].at),
        None => (0, t.entries.first().map_or(0.0, |e| e.at - e.took)),
    };
    let paths = named(args);
    if paths.is_empty() || op.starts_with("listdir") || op.starts_with("split_dir") {
        return None;
    }
    let mut then = true;
    for p in &paths {
        match crate::disk::since(p, steps) {
            // As it is now, if nobody else changed it either.
            crate::disk::Since::Nothing if as_it_was(p, p.exists(), at) => {
                then = then && p.exists();
            }
            crate::disk::Since::Was(there) if only_there => then = then && there,
            _ => return None,
        }
    }
    Some(then)
}

/// Asks the world by `ask`, or gives the answer the run before got.
pub(crate) fn around(
    kind: Ask,
    op: &str,
    args: &[Value],
    ask: impl FnOnce() -> Result<Value, LangError>,
) -> Result<Value, LangError> {
    enum Next {
        Ask,
        Again,
        Given(Result<Value, LangError>),
    }
    crate::why::outside(&text_of(op, args));
    if with(|t| t.is_none()) {
        return ask();
    }
    let hash = hash_of(op, args);
    let next = with(|slot| {
        let Some(t) = slot.as_mut() else {
            return Next::Ask;
        };
        let Some(ended) = t.back else {
            return Next::Ask;
        };
        let Some(e) = t.entries.get(t.given) else {
            go_on(t);
            return Next::Ask;
        };
        if e.hash != hash || e.ask != kind || !still_true(e, args, ended) {
            if kind == Ask::Look && e.hash != hash {
                if let Some(then) = looked_then(t, op, args) {
                    return if op == "exists" {
                        Next::Given(Ok(Value::Bool(then)))
                    } else {
                        Next::Again
                    };
                }
            }
            let is_command = |e: &Entry| e.ask == Ask::Command;
            if !t.entries[..t.given].iter().any(is_command) {
                if let Some(first) = t.entries[t.given..].iter().find(|e| is_command(e)) {
                    // Going on would do again what the run before has done.
                    t.refused = Some(first.text.clone());
                    return Next::Given(Err(LangError::RuntimeError(format!(
                        "{}1",
                        crate::pyrt::EXIT_PREFIX
                    ))));
                }
            }
            go_on(t);
            return Next::Ask;
        }
        let e = e.clone();
        t.given += 1;
        match kind {
            Ask::Command => t.since.clear(),
            Ask::Change | Ask::Stand => t.since.push((op.to_string(), args.to_vec(), e.steps)),
            _ => {}
        }
        if kind == Ask::Stand {
            return Next::Again;
        }
        match e.answer {
            Ok(Answer::Value(v)) => Next::Given(Ok(v)),
            Ok(Answer::Again) => Next::Again,
            Err(m) => Next::Given(Err(LangError::RuntimeError(m))),
        }
    });
    match next {
        Next::Given(answer) => return answer,
        Next::Again => return ask(),
        Next::Ask => {}
    }
    if with(|t| t.as_ref().is_none_or(|t| t.full)) {
        return ask();
    }
    let begun = std::time::Instant::now();
    let answer = ask();
    let took = begun.elapsed().as_secs_f64();
    let kept = match &answer {
        Ok(v) if matches!(op, "read" | "read_b" | "file_read") && size_of(v) > LONG_TEXT => {
            Ok(Answer::Again)
        }
        Ok(v) => Ok(Answer::Value(v.clone())),
        Err(LangError::RuntimeError(m)) => Err(m.clone()),
        // An error of another kind ends the run: nothing comes after it.
        Err(_) => return answer,
    };
    let entry = Entry {
        ask: kind,
        hash,
        text: text_of(op, args),
        steps: crate::disk::steps(),
        at: seconds(SystemTime::now()),
        took,
        answer: kept,
    };
    if kind == Ask::Command {
        // What is written from here on is copied anew, so the disk can come back to here.
        crate::disk::settle();
    }
    with(|slot| {
        let Some(t) = slot.as_mut() else { return };
        t.bytes += match &entry.answer {
            Ok(Answer::Value(v)) => size_of(v),
            _ => 0,
        } + 120;
        t.entries.push(entry);
        if t.entries.len() >= MOST || t.bytes >= MOST_BYTES {
            t.full = true;
        }
        // A command may have taken long, and the next line may be the end of the run.
        if kind == Ask::Command {
            write(t);
        }
    });
    answer
}

/// The run before is given back up to here; from now on everything is done for real.
fn go_on(t: &mut Tape) {
    t.back = None;
    let given = t.given;
    let left = t.entries.split_off(given);
    t.left = left
        .iter()
        .filter(|e| e.ask == Ask::Command)
        .map(|e| e.text.clone())
        .collect();
    t.written = 0;
    // The disk as it stood after the last command, and the changes since then once more.
    let since = std::mem::take(&mut t.since);
    let base = t
        .entries
        .iter()
        .rev()
        .find(|e| e.ask == Ask::Command)
        .map_or(0, |e| e.steps);
    let here = t.entries.last().map_or(0, |e| e.steps);
    let mut lost = None;
    // A second change of one file since a command has no step of its own.
    let changed = left.iter().any(|e| e.ask == Ask::Change);
    if changed || crate::disk::steps() > here {
        lost = crate::disk::back_to(base).err().map(|e| e.to_string());
        for (op, args, _) in since {
            // What failed then fails again, and was answered.
            let _ = crate::pysys::again(&op, &args);
        }
        // The journal has these changes once more: the entries say where.
        let now = crate::disk::steps();
        for e in t.entries.iter_mut().rev() {
            if e.ask == Ask::Command {
                break;
            }
            e.steps = now;
        }
    }
    let done: Vec<&Entry> = t.entries.iter().filter(|e| e.ask == Ask::Command).collect();
    let took: f64 = t.entries.iter().map(|e| e.took).sum();
    let mut note = match done.len() {
        0 => {
            "resume: nothing of the run before could be used, so it ran from the start".to_string()
        }
        n => format!(
            "resume: {n} command{} of the run before {} not run again ({took:.1} s); the last: {}",
            if n == 1 { "" } else { "s" },
            if n == 1 { "was" } else { "were" },
            done[n - 1].text
        ),
    };
    if !t.left.is_empty() {
        note.push_str(&format!(
            "\nresume: what these did in the run before is not taken back: {}",
            t.left.join("; ")
        ));
    }
    if let Some(e) = lost {
        note.push_str(&format!(
            "\nresume: not every file could be taken back to that point: {e}"
        ));
    }
    t.note = Some(note);
}

/// The end of the program: what is to be said about the resume.
pub(crate) fn settled(failed: bool) -> Option<String> {
    with(|slot| {
        let t = slot.as_mut()?;
        if let Some(first) = &t.refused {
            return Some(format!(
                "resume: stopped, and nothing was changed: the program does something else before `{first}`, or a file it read there was changed, so that would run a second time. \
                 Put the lines up to it back as they were, or run the program without `resume` to do everything again"
            ));
        }
        if t.back.is_some() {
            if failed {
                // It stopped before it came to anything new: all of the run before is still
                // there for the next try.
                return Some(format!(
                    "resume: it stopped before the point where the run before did, after {} of {} steps; nothing was changed",
                    t.given,
                    t.entries.len()
                ));
            }
            // It ended before it asked anything new: what the run before did later goes.
            go_on(t);
        }
        t.note.take()
    })
}

/// Something this cannot follow (`with transaction():`, a folder of `tempfile`): the run is
/// resumed up to here at most.
pub(crate) fn stop() {
    with(|slot| {
        if let Some(t) = slot.as_mut() {
            if t.back.is_some() {
                go_on(t);
            }
            t.full = true;
        }
    });
}

fn write(t: &mut Tape) {
    use std::io::Write;
    let Some(folder) = crate::disk::folder() else {
        return;
    };
    let file = folder.join("tape.jsonl");
    let mut text = String::new();
    for e in &t.entries[t.written..] {
        text.push_str(&e.to_json().to_string());
        text.push('\n');
    }
    let fresh = t.written == 0;
    let done = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .append(!fresh)
        .truncate(fresh)
        .open(file)
        .and_then(|mut f| f.write_all(text.as_bytes()));
    if done.is_ok() {
        t.written = t.entries.len();
    }
}

/// What a failed run says about going on: the commands it need not run again and how long
/// they took. Writes down what is not yet.
pub(crate) fn failed() -> Option<(usize, f64)> {
    with(|slot| {
        let t = slot.as_mut()?;
        if t.back.is_some() {
            return None;
        }
        let end = end_of(&t.entries);
        let done = &t.entries[..end];
        let commands = done.iter().filter(|e| e.ask == Ask::Command).count();
        let took: f64 = done
            .iter()
            .filter(|e| e.ask == Ask::Command || e.text.starts_with("sleep"))
            .map(|e| e.took)
            .sum();
        if commands == 0 {
            return None;
        }
        write(t);
        Some((commands, took))
    })
}

/// A run that ended well can be gone on with too, by a longer program: it is written down
/// whole when it started another program.
pub(crate) fn ended_well() {
    with(|slot| {
        if let Some(t) = slot.as_mut() {
            if t.entries.iter().any(|e| e.ask == Ask::Command) {
                write(t);
            }
        }
    });
}

/// Where the run that is resumed goes on: before its last command when that one failed, and
/// before an error that ended it.
fn end_of(entries: &[Entry]) -> usize {
    let mut end = entries.len();
    if let Some(at) = entries.iter().rposition(|e| e.ask == Ask::Command) {
        if entries[at].failed() {
            return at;
        }
    }
    while end > 0 && entries[end - 1].answer.is_err() {
        end -= 1;
    }
    end
}

/// Reads the tape of the run kept in `folder` and starts to give it back.
/// `well`: that run came to its end, and all it did is given back.
pub(crate) fn resume(folder: &Path, well: bool) -> Result<(), String> {
    let text = std::fs::read_to_string(folder.join("tape.jsonl"))
        .map_err(|_| "it kept nothing to go on from (it started no other program)".to_string())?;
    let mut entries: Vec<Entry> = text
        .lines()
        .map_while(|l| Entry::from_json(&serde_json::from_str(l).ok()?))
        .collect();
    // Until when changes of files are the run's own, by the clock of the disk: what it wrote
    // last about itself. A run that was stopped wrote its journal until then.
    let ended = ["tape.jsonl", "log.jsonl", "about.json"]
        .iter()
        .filter_map(|f| {
            let m = std::fs::metadata(folder.join(f)).ok()?;
            m.modified().ok().map(seconds)
        })
        .fold(0.0, f64::max);
    if !well {
        let end = end_of(&entries);
        entries.truncate(end);
    }
    with(|slot| {
        *slot = Some(Tape {
            entries,
            back: Some(ended),
            ..Tape::default()
        })
    });
    Ok(())
}
