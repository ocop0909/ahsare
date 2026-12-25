//! `ahsare plan`, `apply`, `undo`, `redo`, `history` and `atomic` (docs/DESIGN_V68.md): what
//! a program does to files, seen before it is done and taken back after it. `resume`
//! (docs/DESIGN_V72.md): a failed run, mended and gone on with.

use crate::commands::{CliError, Result};
use ahsare_lang::disk::{self, whole, Mode, Report};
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

pub(crate) fn need_home() -> Result<PathBuf> {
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
    whole::settle_ended(&need_home()?);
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
    whole::settle_ended(&home);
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

/// The folder `ahsare do` holds: the project (the nearest folder with `.git`), or the current
/// folder where there is none.
pub(crate) fn project(here: &std::path::Path) -> Result<PathBuf> {
    let here = here.canonicalize()?;
    let root = here
        .ancestors()
        .find(|d| d.join(".git").exists())
        .unwrap_or(&here)
        .to_path_buf();
    let own = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .and_then(|h| PathBuf::from(h).canonicalize().ok());
    if root.parent().is_none() || own.is_some_and(|h| h.starts_with(&root)) {
        return Err(CliError::InvalidArgs(format!(
            "do: {} is not one project but everything of yours: run it in the project's folder, or name the folder with `--in`",
            shown(&root.to_string_lossy())
        )));
    }
    Ok(root)
}

/// Bytes of a folder that are held.
fn limit() -> u64 {
    std::env::var("AHSARE_DO_LIMIT_MB")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .map_or(whole::HOLD_LIMIT, |mb| mb << 20)
}

/// `ahsare do [--in DIR] <command>...` (docs/DESIGN_V92.md): the command runs as it would
/// without it, and what it did to the folder is kept as a run that `ahsare undo` takes back.
/// One argument is a line for the shell.
pub fn cmd_do(args: &[String]) -> Result<()> {
    let mut args = args;
    let mut root = None;
    loop {
        match args {
            [a, dir, rest @ ..] if a == "--in" => {
                root = Some(PathBuf::from(dir).canonicalize().map_err(|e| {
                    CliError::InvalidArgs(format!("do: the folder '{dir}' cannot be held: {e}"))
                })?);
                args = rest;
            }
            [a, rest @ ..] if a == "--" => {
                args = rest;
                break;
            }
            _ => break,
        }
    }
    let Some((first, rest)) = args.split_first() else {
        return Err(CliError::InvalidArgs(
            "name the command: ahsare do rm -rf build, ahsare do \"make && make install\"".into(),
        ));
    };
    let root = match root {
        Some(r) => r,
        None => project(&std::env::current_dir()?)?,
    };
    let limit = limit();
    let home = need_home()?;
    let about = json!({
        "program": format!("do {}", args.join(" ")),
        "at": now(),
        "folder": std::env::current_dir().unwrap_or_default().to_string_lossy(),
    });
    let (held, cover) = whole::hold(&home, &root, limit, about).map_err(|e| {
        CliError::InvalidArgs(format!(
            "do: the command was not started, its folder cannot be held: {e}"
        ))
    })?;
    if cover.copied > 1000 {
        eprintln!(
            "ahsare do: copied {} files of {}; the next time only those that change",
            cover.copied,
            shown(&cover.root.to_string_lossy())
        );
    }
    if cover.missing > 0 {
        eprintln!(
            "ahsare do: {} not held and will not come back (past {} MB, or not readable)",
            if cover.missing == 1 {
                "1 file is".to_string()
            } else {
                format!("{} files are", cover.missing)
            },
            limit >> 20
        );
    }
    let mut command = if rest.is_empty() && first.contains(char::is_whitespace) {
        let mut c = std::process::Command::new(if cfg!(windows) { "cmd" } else { "/bin/sh" });
        c.arg(if cfg!(windows) { "/C" } else { "-c" }).arg(first);
        c
    } else {
        let mut c = std::process::Command::new(first);
        c.args(rest);
        c
    };
    // A run inside this one keeps no journal of its own: this one has it all.
    let status = command.env("AHSARE_UNDO", "0").status();
    let failed = !status.as_ref().is_ok_and(|s| s.success());
    let report = held.settle(&home, failed).map_err(|e| {
        CliError::InvalidArgs(format!("do: what the command did could not be kept: {e}"))
    })?;
    if let Some(id) = report.id {
        let n = |k: &[&str]| report.changes.iter().filter(|c| k.contains(&c.0)).count();
        let lost = n(&["lost"]);
        eprintln!(
            "ahsare do: {} new, {} changed, {} removed; `ahsare undo {id}` takes it back{}",
            n(&["new", "moved"]),
            n(&["changed"]),
            n(&["removed"]),
            if lost > 0 {
                format!(", but for {}", count(lost, "file"))
            } else {
                String::new()
            }
        );
    }
    let status = status
        .map_err(|e| CliError::InvalidArgs(format!("do: '{first}' could not be started: {e}")))?;
    #[cfg(unix)]
    let code = {
        use std::os::unix::process::ExitStatusExt;
        status
            .code()
            .unwrap_or_else(|| 128 + status.signal().unwrap_or(1))
    };
    #[cfg(not(unix))]
    let code = status.code().unwrap_or(1);
    if code == 0 {
        Ok(())
    } else {
        std::process::exit(code)
    }
}

/// The events of Claude Code the guard listens to, and whether they are of a tool.
const EVENTS: [(&str, bool); 6] = [
    ("PreToolUse", true),
    ("PostToolUse", true),
    ("PostToolUseFailure", true),
    ("UserPromptSubmit", false),
    ("Stop", false),
    ("SessionEnd", false),
];
const GUARDED_TOOLS: &str = "Bash|PowerShell|Edit|Write|NotebookEdit";

/// `ahsare guard claude [--user] [--off]` (docs/DESIGN_V93.md): from now on every command and
/// edit of Claude Code in this project (or in all of them) can be taken back.
pub fn cmd_guard(args: &[String]) -> Result<()> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    if words == ["hook"] {
        // An agent's work never waits for, or fails with, what only watches it.
        if let Err(e) = guard_hook() {
            eprintln!("ahsare guard: {e}");
        }
        return Ok(());
    }
    let (mut user, mut off) = (false, false);
    let Some((&"claude", rest)) = words.split_first() else {
        return Err(CliError::InvalidArgs(
            "name the agent: ahsare guard claude [--user] [--off]".into(),
        ));
    };
    for w in rest {
        match *w {
            "--user" => user = true,
            "--off" => off = true,
            other => {
                return Err(CliError::InvalidArgs(format!(
                    "unexpected argument '{other}' for 'guard claude': it takes --user and --off"
                )))
            }
        }
    }
    let folder = if user {
        std::env::var_os("CLAUDE_CONFIG_DIR")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME")
                    .or_else(|| std::env::var_os("USERPROFILE"))
                    .map(|h| PathBuf::from(h).join(".claude"))
            })
            .ok_or_else(|| CliError::InvalidArgs("guard: no home folder is known".into()))?
    } else {
        project(&std::env::current_dir()?)?.join(".claude")
    };
    let file = folder.join(if user {
        "settings.json"
    } else {
        "settings.local.json"
    });
    let mut settings: serde_json::Value = match std::fs::read_to_string(&file) {
        Ok(t) if t.trim().is_empty() => json!({}),
        Ok(t) => serde_json::from_str(&t).map_err(|e| {
            CliError::InvalidArgs(format!(
                "guard: {} is not valid JSON and is left as it is: {e}",
                file.display()
            ))
        })?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => json!({}),
        Err(e) => return Err(e.into()),
    };
    let odd = || {
        CliError::InvalidArgs(format!(
            "guard: the hooks in {} are not in the form Claude Code reads; the file is left as it is",
            file.display()
        ))
    };
    if !settings.is_object() || !(settings["hooks"].is_null() || settings["hooks"].is_object()) {
        return Err(odd());
    }
    let me = std::env::current_exe()?
        .to_string_lossy()
        .replace('\\', "/");
    let mut hooks = settings["hooks"].as_object().cloned().unwrap_or_default();
    for (event, of_tool) in EVENTS {
        let mut all = match hooks.remove(event) {
            None => Vec::new(),
            Some(serde_json::Value::Array(a)) => a,
            Some(_) => return Err(odd()),
        };
        // What an earlier `guard` wrote.
        all.retain(|entry| {
            !entry["hooks"].as_array().is_some_and(|h| {
                h.iter().any(|h| {
                    h["command"]
                        .as_str()
                        .is_some_and(|c| c.ends_with(" guard hook"))
                })
            })
        });
        if !off {
            let run = json!([{"type": "command", "command": format!("\"{me}\" guard hook"), "timeout": 60}]);
            all.push(if of_tool {
                json!({"matcher": GUARDED_TOOLS, "hooks": run})
            } else {
                json!({"hooks": run})
            });
        }
        if !all.is_empty() {
            hooks.insert(event.into(), all.into());
        }
    }
    if hooks.is_empty() {
        if let Some(s) = settings.as_object_mut() {
            s.remove("hooks");
        }
    } else {
        settings["hooks"] = hooks.into();
    }
    std::fs::create_dir_all(&folder)?;
    let text = serde_json::to_string_pretty(&settings)
        .map_err(|e| CliError::InvalidArgs(e.to_string()))?;
    std::fs::write(&file, text + "\n")?;
    let place = shown(&file.to_string_lossy());
    if off {
        println!("Claude Code is not guarded any more ({place}).");
    } else {
        println!(
            "Guarded: what Claude Code does to {} can be taken back, from its next session on ({place}).\n  ahsare history    what each call changed\n  ahsare undo [N]   take the last one, or call N, back\n  ahsare guard claude{} --off",
            if user { "your projects" } else { "this project" },
            if user { " --user" } else { "" }
        );
    }
    Ok(())
}

/// One event of Claude Code, as JSON on standard input.
fn guard_hook() -> Result<()> {
    use std::io::Read;
    let mut text = String::new();
    std::io::stdin().read_to_string(&mut text)?;
    let event: serde_json::Value = serde_json::from_str(&text)
        .map_err(|e| CliError::InvalidArgs(format!("the event cannot be read: {e}")))?;
    if std::env::var("AHSARE_UNDO").is_ok_and(|v| v == "0") {
        return Ok(());
    }
    let word = |v: &serde_json::Value| v.as_str().unwrap_or_default().to_string();
    let (name, session, id) = (
        word(&event["hook_event_name"]),
        word(&event["session_id"]),
        word(&event["tool_use_id"]),
    );
    let home = need_home()?;
    match name.as_str() {
        "PreToolUse" => {
            let cwd = PathBuf::from(word(&event["cwd"]));
            let input = &event["tool_input"];
            let what = ["command", "file_path", "notebook_path"]
                .iter()
                .find_map(|k| input[*k].as_str())
                .unwrap_or_default();
            let label: String = format!("{}: {what}", word(&event["tool_name"]))
                .replace('\n', " ")
                .chars()
                .take(120)
                .collect();
            whole::open_call(
                &home,
                &project(&cwd)?,
                limit(),
                &session,
                &id,
                &label,
                json!({"at": now(), "folder": cwd.to_string_lossy()}),
            )?;
        }
        "PostToolUse" | "PostToolUseFailure" => {
            for r in whole::close_call(&home, &session, Some(&id))? {
                let gone = r.changes.iter().filter(|c| c.0 == "removed").count();
                let Some(run) = r.id.filter(|_| gone > 0) else {
                    continue;
                };
                // Only what removed something is worth the agent's tokens.
                let note = format!(
                    "ahsare: this removed {}; if that was not meant, `ahsare undo {run}` takes it back",
                    count(gone, "path")
                );
                println!(
                    "{}",
                    json!({"hookSpecificOutput": {"hookEventName": name, "additionalContext": note}})
                );
            }
        }
        _ if home.is_dir() => {
            whole::close_call(&home, &session, None)?;
        }
        _ => {}
    }
    Ok(())
}
