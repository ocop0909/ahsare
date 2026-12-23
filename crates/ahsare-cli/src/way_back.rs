//! `ahsare plan`, `apply`, `undo`, `redo`, `history` and `atomic` (docs/DESIGN_V68.md): what
//! a program does to files, seen before it is done and taken back after it. `resume`
//! (docs/DESIGN_V72.md): a failed run, mended and gone on with.

use crate::commands::{CliError, Result};
use ahsare_lang::disk::{self, Mode, Report};
use serde_json::json;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};

const PLAIN: u8 = 0;
const PLAN: u8 = 1;
const ATOMIC: u8 = 2;
const RESUME: u8 = 3;
/// `ahsare why`: a plan whose answer is where a line came from.
const WHY: u8 = 4;

/// How the run of this process treats the disk.
static WAY: AtomicU8 = AtomicU8::new(PLAIN);
/// The text of the line `why` is asked about.
static OF: std::sync::OnceLock<String> = std::sync::OnceLock::new();
static ALL: AtomicBool = AtomicBool::new(false);
static COMMANDS: AtomicBool = AtomicBool::new(false);
static JSON: AtomicBool = AtomicBool::new(false);
/// The run `resume` was asked for by number; 0: the last one.
static WHICH: AtomicU64 = AtomicU64::new(0);

/// Takes `plan` / `atomic` and their options off the command line; what is left is the run.
pub fn take_way(args: &mut Vec<String>) {
    let way = match args.get(1).map(String::as_str) {
        Some("plan") => PLAN,
        Some("atomic") => ATOMIC,
        Some("resume") => RESUME,
        Some("why") => WHY,
        _ => return,
    };
    WAY.store(way, Ordering::Relaxed);
    args.remove(1);
    while let Some(a) = args.get(1) {
        match a.as_str() {
            "--of" if way == WHY && args.len() > 2 => {
                let _ = OF.set(args.remove(2));
            }
            "--all" if way == WHY => ALL.store(true, Ordering::Relaxed),
            "--commands" if way == PLAN || way == WHY => COMMANDS.store(true, Ordering::Relaxed),
            "--json" if way == PLAN => JSON.store(true, Ordering::Relaxed),
            n if way == RESUME && n.parse::<u64>().is_ok() => {
                WHICH.store(n.parse().unwrap_or(0), Ordering::Relaxed)
            }
            _ => break,
        }
        args.remove(1);
    }
    match args.get(1).map(String::as_str) {
        None => {
            let word = match way {
                RESUME => "resume",
                WHY => "why",
                _ => "plan",
            };
            eprintln!("Error: name the program: ahsare {word} <file>, ahsare {word} py - <<'EOF'");
            std::process::exit(1);
        }
        // A file whatever its name ends in; `-`, `-c` and `py` are read as always.
        Some("-" | "-c" | "py" | "run") => {}
        Some(_) => args.insert(1, "run".into()),
    }
}

/// `ahsare why`: the line asked about, if one was named.
pub fn asked() -> Option<Option<&'static str>> {
    (WAY.load(Ordering::Relaxed) == WHY).then(|| OF.get().map(String::as_str))
}

/// `ahsare why <program>` (docs/DESIGN_V73.md). The program runs as a plan does: it touches
/// no file.
pub fn cmd_why(bundle: &ahsare_lang::SourceBundle, of: Option<&str>) -> Result<()> {
    let (run, answer) = ahsare_lang::run_and_ask(&bundle.source, of, ALL.load(Ordering::Relaxed));
    let _ = disk::finish(true, true);
    if let Some(e) = &run.error {
        eprintln!(
            "{}\n",
            bundle.format_repair(e, run.error_line, run.fault.as_ref())
        );
    }
    match answer {
        Ok(text) => {
            print!("{text}");
            Ok(())
        }
        Err(why) => Err(CliError::InvalidArgs(format!("why: {why}"))),
    }
}

pub fn active() -> bool {
    WAY.load(Ordering::Relaxed) != PLAIN
}

/// Where runs are kept.
fn home() -> Option<PathBuf> {
    let set = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty());
    if let Some(dir) = set("AHSARE_UNDO_DIR") {
        return Some(dir.into());
    }
    if let Some(dir) = set("XDG_DATA_HOME").or_else(|| set("LOCALAPPDATA")) {
        return Some(PathBuf::from(dir).join("ahsare").join("runs"));
    }
    set("HOME").map(|h| PathBuf::from(h).join(".local/share/ahsare/runs"))
}

fn need_home() -> Result<PathBuf> {
    home().ok_or_else(|| {
        CliError::InvalidArgs("no folder to keep runs in: set AHSARE_UNDO_DIR".into())
    })
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Before the program runs. `AHSARE_UNDO=0` keeps nothing of a plain run.
pub fn begin(program: &str) {
    let way = WAY.load(Ordering::Relaxed);
    let off = std::env::var("AHSARE_UNDO").is_ok_and(|v| v == "0");
    if way == PLAIN && off {
        return;
    }
    let Some(home) = home() else {
        if way != PLAIN {
            eprintln!("Error: no folder to keep the plan in: set AHSARE_UNDO_DIR");
            std::process::exit(1);
        }
        return;
    };
    let mode = if way == PLAN || way == WHY {
        Mode::Plan
    } else {
        Mode::Journal
    };
    let folder = std::env::current_dir().unwrap_or_default();
    let about = json!({"program": program, "at": now(), "folder": folder.to_string_lossy()});
    if way == RESUME {
        let which = Some(WHICH.load(Ordering::Relaxed)).filter(|n| *n > 0);
        if let Err(e) = disk::resume(home, which, about) {
            eprintln!("Error: resume: {e}");
            std::process::exit(1);
        }
        return;
    }
    disk::begin(mode, home, about, COMMANDS.load(Ordering::Relaxed));
    if way == PLAIN {
        disk::keep_answers();
    }
}

/// A path as it is shown: from the current folder where it lies in it.
fn shown(path: &str) -> String {
    let here = std::env::current_dir()
        .and_then(|d| d.canonicalize())
        .unwrap_or_default();
    let shown = match std::path::Path::new(path).strip_prefix(&here) {
        Ok(p) if !p.as_os_str().is_empty() => p.to_string_lossy().into_owned(),
        _ => path.to_string(),
    };
    if !cfg!(windows) {
        return shown;
    }
    let shown = shown.replace('\\', "/");
    shown.strip_prefix("//?/").unwrap_or(&shown).to_string()
}

fn lines(changes: &[(&'static str, String, String)], most: usize) -> String {
    let mut out = String::new();
    for (kind, path, detail) in changes.iter().take(most) {
        let sign = match *kind {
            "new" => "+",
            "removed" => "-",
            "moved" => ">",
            "lost" => "!",
            _ => "~",
        };
        let detail = match *kind {
            "moved" => format!("  from {}", shown(detail)),
            "lost" => "  no copy was kept (over 1 GiB)".to_string(),
            _ if detail.is_empty() => String::new(),
            _ => format!("  {detail}"),
        };
        out.push_str(&format!("  {sign} {}{detail}\n", shown(path)));
    }
    if changes.len() > most {
        out.push_str(&format!("  … and {} more\n", changes.len() - most));
    }
    out
}

fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

/// After the program ran and its output was shown. A plan is printed; what a failed run
/// means for the files is given back, to stand behind the error.
pub fn finish(failed: bool) -> Option<String> {
    let way = WAY.load(Ordering::Relaxed);
    let (resumed, kept) = disk::answers(failed);
    if let Some(note) = resumed {
        eprintln!("{note}");
    }
    let report = disk::finish(failed, way == ATOMIC);
    // `ahsare resume` takes the program again, mended.
    let go_on = kept.map(|(n, took)| {
        format!(
            "   = resume: {} ({took:.1} s) need not run again: mend the program, then `ahsare resume <program>`",
            count(n, "command")
        )
    });
    let undo = |report: &Report| {
        (failed && !report.changes.is_empty()).then(|| {
            format!(
                "   = undo: the program had made {} to files before it stopped; `ahsare undo {}` takes them back",
                count(report.changes.len(), "change"),
                report.id.unwrap_or(0)
            )
        })
    };
    match way {
        PLAN => {
            show_plan(&report, failed);
            None
        }
        ATOMIC if failed => {
            let mut note =
                "atomic: the program failed, and its changes to files are taken back".to_string();
            if !report.commands.is_empty() {
                note.push_str("\natomic: what these did is not: ");
                note.push_str(&report.commands.join("; "));
            }
            Some(note)
        }
        _ => match (undo(&report), go_on) {
            (Some(u), Some(g)) => Some(format!("{u}\n{g}")),
            (u, g) => u.or(g),
        },
    }
}

fn show_plan(r: &Report, failed: bool) {
    use std::io::Write;
    if JSON.load(Ordering::Relaxed) {
        let changes: Vec<_> = r
            .changes
            .iter()
            .map(|(k, p, d)| json!({"kind": k, "path": p, "detail": d}))
            .collect();
        println!(
            "{}",
            json!({"plan": r.id, "failed": failed, "changes": changes, "not_run": r.held, "run": r.commands})
        );
    } else {
        println!(
            "--- plan{}: {}, nothing on the disk is touched",
            r.id.map(|i| format!(" {i}")).unwrap_or_default(),
            count(r.changes.len(), "change")
        );
        print!("{}", lines(&r.changes, 200));
        for h in &r.held {
            println!("  ? {h}  (another program: not started)");
        }
        for c in &r.commands {
            println!("  ! {c}  (another program: it ran, on the real disk)");
        }
        match r.id {
            _ if failed => {
                println!("The program stopped with an error: this is what it had done by then.")
            }
            Some(id) if r.held.is_empty() => println!("Carry it out: ahsare apply {id}"),
            _ => {}
        }
    }
    let _ = std::io::stdout().flush();
}

/// `[id] [--force]`.
fn options(command: &str, args: &[String]) -> Result<(Option<u64>, bool)> {
    let (mut id, mut force) = (None, false);
    for a in args {
        match a.as_str() {
            "--force" if command == "undo" => force = true,
            n if id.is_none() && n.parse::<u64>().is_ok() => id = n.parse().ok(),
            other => {
                return Err(CliError::InvalidArgs(format!(
                    "unexpected argument '{other}' for '{command}': it takes the number of a run (`ahsare history`)"
                )))
            }
        }
    }
    Ok((id, force))
}

fn here() -> serde_json::Value {
    json!({"at": now(), "folder": std::env::current_dir().unwrap_or_default().to_string_lossy()})
}

pub fn cmd_undo(args: &[String], redo: bool) -> Result<()> {
    let (id, force) = options(if redo { "redo" } else { "undo" }, args)?;
    let (id, report) =
        disk::undo(&need_home()?, id, force, redo, here()).map_err(CliError::InvalidArgs)?;
    println!(
        "{} {id}: {}",
        if redo { "redone" } else { "undone" },
        count(report.changes.len(), "change")
    );
    print!("{}", lines(&report.changes, 40));
    let ran = disk::history(&need_home()?)
        .into_iter()
        .find(|k| k.id == id)
        .and_then(|k| k.about["commands"].as_array().cloned())
        .unwrap_or_default();
    if !redo && !ran.is_empty() {
        let names: Vec<_> = ran.iter().filter_map(|c| c.as_str()).take(5).collect();
        println!(
            "Not undone: what other programs did that it started: {}",
            names.join("; ")
        );
    }
    Ok(())
}

pub fn cmd_apply(args: &[String]) -> Result<()> {
    let (id, _) = options("apply", args)?;
    let (id, report) = disk::apply(&need_home()?, id, here()).map_err(CliError::InvalidArgs)?;
    println!(
        "applied {id}: {} (`ahsare undo` takes them back)",
        count(report.changes.len(), "change")
    );
    print!("{}", lines(&report.changes, 40));
    Ok(())
}

pub fn cmd_history(args: &[String]) -> Result<()> {
    let home = need_home()?;
    if args.first().is_some_and(|a| a == "clear") {
        if home.is_dir() {
            std::fs::remove_dir_all(&home)?;
        }
        println!("No runs are kept now.");
        return Ok(());
    }
    let (id, _) = options("history", args)?;
    let runs = disk::history(&home);
    if runs.is_empty() {
        println!("No run that is kept changed a file.");
    }
    for r in runs.iter().filter(|r| id.is_none_or(|i| i == r.id)) {
        let ago = now().saturating_sub(r.about["at"].as_u64().unwrap_or(0));
        let ago = match ago {
            0..=99 => format!("{ago}s"),
            100..=5999 => format!("{}m", ago / 60),
            6000..=172_799 => format!("{}h", ago / 3600),
            _ => format!("{}d", ago / 86_400),
        };
        let state = if r.plan {
            match r.about["applied"].as_u64() {
                Some(n) => format!("plan, applied as {n}"),
                None => "plan".into(),
            }
        } else if r.undone {
            "undone".into()
        } else if r.about["ended"].is_null() {
            "was stopped before its end".into()
        } else {
            count(r.changes.len(), "change")
        };
        println!(
            "{:>4}  {ago:>4} ago  {}  ({state})",
            r.id,
            r.about["program"].as_str().unwrap_or("?")
        );
        if id.is_some() {
            print!("{}", lines(&r.changes, 500));
        }
    }
    Ok(())
}
