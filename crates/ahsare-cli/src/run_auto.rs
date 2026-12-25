//! `ahsare run`: the built program answers when it can, the interpreter when it cannot
//! (docs/DESIGN_V14.md).
//!
//! * A program built before, from exactly this source by exactly this `ahsare`, is in the
//!   cache: it runs, and what it printed is shown.
//! * Otherwise the interpreter starts at once. A program still running after
//!   [`HOT_AFTER_MS`] is worth building: a second process builds it into the cache, the built
//!   program then runs beside the interpreter, and the first of the two to finish is shown.
//!   A program that ends sooner than that never meets the C compiler.
//! * A kept program that is still running after [`HEDGE_AFTER_MS`] gets the interpreter beside
//!   it, and again the first to finish is shown: should a built program ever be the slower
//!   of the two, the command is not.
//! * Only a built program that ends without an error is shown. After any other end the
//!   interpreter's result is printed, error report included, so a run reads the same
//!   whichever engine did the work. That is why a program with a lasting effect
//!   (`file_write`) is never handed over: it would have that effect twice.
//!
//! Both engines keep what the program prints until it ends (the interpreter always has), so
//! nothing is shown twice and nothing is shown out of order.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use ahsare_lang::SourceBundle;

use crate::commands::{load_program, report_run, CliError, Result, RunOptions};

/// A program that has run this long on the interpreter is built in the background.
const HOT_AFTER_MS: u64 = 100;
/// A program that ran a fifth of that (20 ms) is worth building once it is run a second time
/// unchanged.
const WORTH_PART: u32 = 5;
/// A kept program still running after this long has the interpreter started beside it.
const HEDGE_AFTER_MS: u64 = 1000;
/// A lock or temporary file older than this was left by a build that died.
const STALE_BUILD: Duration = Duration::from_secs(15 * 60);
/// How long "this machine has no C compiler" is believed before it is asked again.
const NO_COMPILER_FOR: Duration = Duration::from_secs(10 * 60);
/// A program that could not be built is tried again after this long.
const REFUSAL_FOR: Duration = Duration::from_secs(30 * 24 * 60 * 60);
/// Proved lines that no run has asked for in this long are worked out again when needed.
const PROOFS_FOR: Duration = Duration::from_secs(30 * 24 * 60 * 60);
/// The cache keeps at most this many built programs and this many bytes.
const MAX_ENTRIES: usize = 300;
const MAX_BYTES: u64 = 512 * 1024 * 1024;

/// Which engine `ahsare run` uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Engine {
    /// The built program when there is one and it may answer, the interpreter otherwise.
    Auto,
    /// `--interp`: the interpreter.
    Interpreter,
    /// `--native`: build if needed, then run the built program and nothing else.
    Native,
}

/// `--no-contracts` was given: the built program is another program then.
static CONTRACTS_OFF: AtomicBool = AtomicBool::new(false);

/// `--no-contracts`: neither engine checks the `requires` / `ensures` lines.
pub fn set_contracts_checked(checked: bool) {
    ahsare_lang::set_contracts_checked(checked);
    CONTRACTS_OFF.store(!checked, Ordering::SeqCst);
}

fn contracts_checked() -> bool {
    !CONTRACTS_OFF.load(Ordering::SeqCst)
}

/// `--all-checks` was given: lines that are proved keep their run-time check.
static PROOFS_OFF: AtomicBool = AtomicBool::new(false);

/// Whether the contract and loop lines that `ahsare prove` proves are left unchecked when
/// the program runs (they are, unless `--all-checks` is given).
pub fn set_proofs_used(used: bool) {
    PROOFS_OFF.store(!used, Ordering::SeqCst);
}

fn proofs_used() -> bool {
    !PROOFS_OFF.load(Ordering::SeqCst)
}

/// Loads a program that is about to run or be built. From here on the language leaves out
/// the checks of proved lines (unless `--all-checks`), and it is handed the proved lines an
/// earlier run of the same text kept, so that this run does not prove them again. Loading
/// itself parses the program once to find its imports; nothing is proved for that.
pub(crate) fn load_for_run(file_path: &str) -> Result<SourceBundle> {
    ahsare_lang::set_proved_skipped(false);
    let bundle = load_program(file_path)?;
    use_proofs(&bundle);
    Ok(bundle)
}

/// The second half of [`load_for_run`], for a program that was loaded another way.
pub(crate) fn use_proofs(bundle: &SourceBundle) {
    if !proofs_used() || !contracts_checked() {
        return;
    }
    let known = Entry::of(&bundle.source)
        .and_then(|(entry, _)| std::fs::read_to_string(entry.proved()).ok());
    ahsare_lang::set_proved_known(known);
    ahsare_lang::set_proved_skipped(true);
}

/// Keeps the proved lines the language worked out while it parsed the program, if it did.
fn keep_proofs(bundle: &SourceBundle) {
    let Some(found) = ahsare_lang::take_proved_found() else {
        return;
    };
    keep_found(bundle, found);
}

/// Keeps proved lines worked out for this text.
fn keep_found(bundle: &SourceBundle, found: String) {
    keep_found_for(&bundle.source, found);
}

fn keep_found_for(source: &str, found: String) {
    let Some((entry, _)) = Entry::of(source) else {
        return;
    };
    if create_cache_dir(&entry.dir).is_err() {
        return;
    }
    // Not `.proved` until the rename: a reader counting proved files must not see one half
    // written (the cache sweep clears any `tmp-` file that is left).
    let temp = entry
        .dir
        .join(format!("tmp-{}-{}.part", entry.key, std::process::id()));
    if std::fs::write(&temp, found).is_ok() && std::fs::rename(&temp, entry.proved()).is_err() {
        let _ = std::fs::remove_file(&temp);
    }
}

/// `AHSARE_NATIVE`: `0` (also `off`, `no`) keeps `ahsare run` on the interpreter; `eager`
/// builds before the first run instead of beside it.
fn native_setting() -> String {
    std::env::var("AHSARE_NATIVE")
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase()
}

fn millis(variable: &str, default: u64) -> Duration {
    let ms = std::env::var(variable)
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .unwrap_or(default);
    Duration::from_millis(ms)
}

/// `AHSARE_NATIVE_AFTER_MS` moves the first threshold (for tests).
fn hot_after() -> Duration {
    millis("AHSARE_NATIVE_AFTER_MS", HOT_AFTER_MS)
}

/// `AHSARE_NATIVE_HEDGE_MS` moves the wait before the interpreter joins a kept program.
fn hedge_after() -> Duration {
    millis("AHSARE_NATIVE_HEDGE_MS", HEDGE_AFTER_MS)
}

/// `AHSARE_RUN_TRACE=1`: one line on stderr saying which engine answered and why.
fn trace(engine: &str, how: &str) {
    if std::env::var_os("AHSARE_RUN_TRACE").is_some_and(|v| !v.is_empty() && v != "0") {
        eprintln!("ahsare: run engine={engine} {how}");
    }
}

/// `ahsare run <file>`.
pub fn cmd_run(file_path: &str, opts: RunOptions, engine: Engine) -> Result<()> {
    if engine == Engine::Auto && !crate::way_back::active() {
        crate::hand_over::allow(file_path);
    }
    let bundle = load_for_run(file_path).inspect_err(|e| {
        if let crate::commands::CliError::Diagnostic(text) = e {
            let told = text.lines().next().unwrap_or("");
            let told = told.strip_prefix("error: ").unwrap_or(told);
            let source = crate::commands::source_text(file_path);
            crate::hand_over::consider(told, None, false, &source);
        }
    })?;
    crate::way_back::begin(file_path);
    if let Some(of) = crate::way_back::asked() {
        return crate::way_back::cmd_why(&bundle, of);
    }
    let setting = native_setting();
    let engine = match engine {
        Engine::Auto if matches!(setting.as_str(), "0" | "off" | "no" | "false") => {
            Engine::Interpreter
        }
        other => other,
    };
    match engine {
        Engine::Interpreter => interpret(&bundle, opts, "reason=asked"),
        Engine::Native => run_native_only(file_path, &bundle, opts),
        Engine::Auto => run_auto(file_path, &bundle, opts, setting == "eager"),
    }
}

fn interpret(bundle: &SourceBundle, opts: RunOptions, how: &str) -> Result<()> {
    trace("interpreter", how);
    let run = run_on_interpreter(bundle);
    report_run(bundle, &run, opts)
}

/// Runs the program on the interpreter and keeps the lines the run proved.
///
/// When the proved lines of this text are not kept yet, proving them can take far longer
/// than the program (half a second against a few milliseconds on a small input). Then the
/// program also runs with every check, beside the run that proves first: a check of a proved
/// line never fails, so both give the same output, and the first of them to end well is
/// shown (the run with every check only when it ended without an error). Not for a program
/// whose effects a second run would repeat ([`ahsare_lang::proof_race_allowed`]).
fn run_on_interpreter(bundle: &SourceBundle) -> ahsare_lang::ProgramRun {
    // `ahsare run` exits after this run (see `cmd_run`).
    ahsare_lang::set_run_ends_process(true);
    let known = Entry::of(&bundle.source).is_some_and(|(entry, _)| entry.proved().is_file());
    if known
        || !proofs_used()
        || !contracts_checked()
        || !ahsare_lang::proof_race_allowed(&bundle.source)
    {
        let run = ahsare_lang::run_source(&bundle.source);
        keep_proofs(bundle);
        return run;
    }
    let (sender, results) = mpsc::channel::<(bool, ahsare_lang::ProgramRun, Option<String>)>();
    for checked in [true, false] {
        let sender = sender.clone();
        let source = bundle.source.clone();
        let spawned = std::thread::Builder::new()
            .name(if checked { "checked" } else { "proving" }.into())
            .stack_size(ahsare_lang::stack::PROFILE_STACK_BYTES)
            .spawn(move || {
                ahsare_lang::stack::declare_stack(ahsare_lang::stack::PROFILE_STACK_BYTES);
                ahsare_lang::set_contracts_checked(true);
                ahsare_lang::set_proved_known(None);
                ahsare_lang::set_proved_skipped(!checked);
                ahsare_lang::set_run_ends_process(true);
                let run = ahsare_lang::run_source(&source);
                let found = ahsare_lang::take_proved_found();
                let _ = sender.send((checked, run, found));
            });
        if spawned.is_err() {
            let run = ahsare_lang::run_source(&bundle.source);
            keep_proofs(bundle);
            return run;
        }
    }
    drop(sender);
    let mut proving = None;
    while let Ok((checked, run, found)) = results.recv() {
        if checked {
            if run.error.is_none() && run.exit_status.unwrap_or(0) == 0 {
                // The proofs are still worth keeping for the next run of this text (on a
                // larger input, say): a process of its own works them out.
                spawn_prover(&bundle.source);
                return run;
            }
        } else {
            proving = Some((run, found));
            break;
        }
    }
    match proving {
        Some((run, found)) => {
            if let Some(found) = found {
                keep_found(bundle, found);
            }
            run
        }
        None => {
            let run = ahsare_lang::run_source(&bundle.source);
            keep_proofs(bundle);
            run
        }
    }
}

// ------------------------------------------------------------------------------------ cache

/// Where the built form of one program lives.
struct Entry {
    dir: PathBuf,
    key: String,
}

/// The cache directory: `AHSARE_CACHE_DIR`, or the per-user cache directory of the system.
fn cache_root() -> Option<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty());
    if let Some(dir) = var("AHSARE_CACHE_DIR") {
        return Some(PathBuf::from(dir));
    }
    let base = if cfg!(windows) {
        var("LOCALAPPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|h| PathBuf::from(h).join("Library").join("Caches"))
    } else {
        var("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| var("HOME").map(|h| PathBuf::from(h).join(".cache")))
    };
    base.map(|b| b.join("ahsare").join("run"))
}

/// Creates the cache directory, for this user alone where the system has such a thing.
fn create_cache_dir(dir: &Path) -> std::io::Result<()> {
    if dir.is_dir() {
        return Ok(());
    }
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(dir)
}

/// What tells two `ahsare` executables apart: a built program is only ever reused by the
/// executable that built it, so a new version never runs what an old one compiled.
fn executable_stamp() -> Option<(PathBuf, String)> {
    let exe = std::env::current_exe().ok()?;
    let meta = std::fs::metadata(&exe).ok()?;
    let modified = meta
        .modified()
        .ok()?
        .duration_since(SystemTime::UNIX_EPOCH)
        .ok()?;
    Some((
        exe,
        format!(
            "{} {} {}.{:09}",
            crate::commands::version_line(),
            meta.len(),
            modified.as_secs(),
            modified.subsec_nanos()
        ),
    ))
}

impl Entry {
    fn of(source: &str) -> Option<(Entry, PathBuf)> {
        let dir = cache_root()?;
        let (exe, stamp) = executable_stamp()?;
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"ahsare run cache 1\0");
        hasher.update(stamp.as_bytes());
        hasher.update(&[0, u8::from(contracts_checked())]);
        hasher.update(&[0, u8::from(proofs_used())]);
        hasher.update(source.as_bytes());
        let key = hasher.finalize().to_hex()[..32].to_string();
        Some((Entry { dir, key }, exe))
    }

    fn file(&self, ext: &str) -> PathBuf {
        self.dir.join(format!("{}.{ext}", self.key))
    }

    /// The built program.
    fn program(&self) -> PathBuf {
        self.file(if cfg!(windows) { "exe" } else { "bin" })
    }

    /// Why the built program may not answer for the interpreter (or could not be built).
    fn refusal(&self) -> PathBuf {
        self.file("no")
    }

    /// Left by a run that took a while on the interpreter but ended before the program was
    /// worth building: the next run of the same text builds at once.
    fn seen(&self) -> PathBuf {
        self.file("seen")
    }

    /// The contract and loop lines of this program that are proved, so that they are proved
    /// once and not at every run.
    fn proved(&self) -> PathBuf {
        self.file("proved")
    }

    /// Present while some process builds this program.
    fn lock(&self) -> PathBuf {
        self.file("lock")
    }

    fn refused(&self) -> Option<String> {
        let path = self.refusal();
        if !younger_than(&path, REFUSAL_FOR) {
            return None;
        }
        std::fs::read_to_string(path).ok()
    }

    fn being_built(&self) -> bool {
        younger_than(&self.lock(), STALE_BUILD)
    }
}

fn age(path: &Path) -> Option<Duration> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    Some(
        SystemTime::now()
            .duration_since(modified)
            .unwrap_or(Duration::ZERO),
    )
}

fn younger_than(path: &Path, limit: Duration) -> bool {
    age(path).is_some_and(|a| a < limit)
}

fn no_compiler_marker(dir: &Path) -> PathBuf {
    dir.join("no-c-compiler")
}

/// Removes its file when the build ends, however it ends.
struct LockGuard(PathBuf);

impl Drop for LockGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Builds the program into the cache. `Ok(())` when the built program is there afterwards
/// (this call or another process made it); `Err` says why it is not.
///
/// With `strict` (`--native`) a program is built even when it may not answer for the
/// interpreter; the refusal is still recorded, so plain `ahsare run` leaves it alone.
fn build_into_cache(
    file_path: &str,
    bundle: &SourceBundle,
    entry: &Entry,
    strict: bool,
) -> std::result::Result<(), String> {
    let program = entry.program();
    if program.is_file() && (strict || entry.refused().is_none()) {
        return Ok(());
    }
    create_cache_dir(&entry.dir).map_err(|e| format!("cannot create the cache directory: {e}"))?;
    let lock = entry.lock();
    if !younger_than(&lock, STALE_BUILD) {
        let _ = std::fs::remove_file(&lock);
    }
    let _guard = match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&lock)
    {
        Ok(_) => LockGuard(lock),
        // Another process is building it: wait for that build.
        Err(_) => {
            while entry.being_built() {
                std::thread::sleep(Duration::from_millis(20));
            }
            return if program.is_file() {
                Ok(())
            } else {
                Err(entry
                    .refused()
                    .unwrap_or_else(|| "another build of this program failed".into()))
            };
        }
    };

    let refusal = ahsare_lang::native_run_refusal(&bundle.source);
    if let Some(reason) = &refusal {
        let _ = std::fs::write(entry.refusal(), reason);
        if !strict {
            return Err(reason.clone());
        }
    }
    let temp = entry.dir.join(format!(
        "tmp-{}-{}.{}",
        entry.key,
        std::process::id(),
        if cfg!(windows) { "exe" } else { "bin" }
    ));
    // Only `ahsare run` uses this program: built for a short build, as fast to run.
    ahsare_lang::set_quick_native_build(true);
    let built = ahsare_lang::compile_general_native(&bundle.source, file_path, &temp);
    // What the C compiler leaves beside an executable built with debug information.
    for extra in ["bin.dSYM", "pdb", "ilk"] {
        let path = temp.with_extension(extra);
        if path.is_dir() {
            let _ = std::fs::remove_dir_all(path);
        } else {
            let _ = std::fs::remove_file(path);
        }
    }
    match built {
        Ok(_) => {
            let moved = std::fs::rename(&temp, &program);
            if moved.is_err() && !program.is_file() {
                let _ = std::fs::remove_file(&temp);
                return Err("cannot move the built program into the cache".into());
            }
            let _ = std::fs::remove_file(&temp);
            let _ = std::fs::remove_file(entry.seen());
            if refusal.is_none() {
                let _ = std::fs::remove_file(entry.refusal());
            }
            prune(&entry.dir);
            Ok(())
        }
        Err(e) => {
            let _ = std::fs::remove_file(&temp);
            let text = bundle.format_diagnostic(&e);
            if text.contains("Failed to invoke `clang`") {
                // Nothing about this program: the machine has no C compiler (for now).
                let _ = std::fs::write(no_compiler_marker(&entry.dir), "");
            } else if refusal.is_none() {
                let _ = std::fs::write(entry.refusal(), &text);
            }
            Err(text)
        }
    }
}

/// Keeps the cache small: what dead builds left, old refusals, and the oldest built programs
/// once there are too many.
fn prune(dir: &Path) {
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    let mut programs: Vec<(Duration, u64, PathBuf)> = Vec::new();
    for item in read.flatten() {
        let path = item.path();
        let name = item.file_name().to_string_lossy().into_owned();
        let Some(age) = age(&path) else { continue };
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        if name.starts_with("tmp-") || ext == "lock" {
            if age > STALE_BUILD {
                if path.is_dir() {
                    let _ = std::fs::remove_dir_all(&path);
                } else {
                    let _ = std::fs::remove_file(&path);
                }
            }
        } else if ext == "no" || ext == "seen" {
            if age > REFUSAL_FOR {
                let _ = std::fs::remove_file(&path);
            }
        } else if ext == "proved" {
            if age > PROOFS_FOR {
                let _ = std::fs::remove_file(&path);
            }
        } else if ext == "bin" || ext == "exe" {
            let bytes = item.metadata().map(|m| m.len()).unwrap_or(0);
            programs.push((age, bytes, path));
        }
    }
    // Youngest first; everything past the limits goes.
    programs.sort_by_key(|p| p.0);
    let (mut count, mut bytes) = (0usize, 0u64);
    for (_, size, path) in programs {
        count += 1;
        bytes += size;
        if count > MAX_ENTRIES || bytes > MAX_BYTES {
            let _ = std::fs::remove_file(&path);
            let _ = std::fs::remove_file(path.with_extension("no"));
        }
    }
}

/// How many builds are going on in the cache right now.
fn builds_under_way(dir: &Path) -> usize {
    let Ok(read) = std::fs::read_dir(dir) else {
        return 0;
    };
    read.flatten()
        .filter(|item| {
            let path = item.path();
            path.extension().is_some_and(|e| e == "lock") && younger_than(&path, STALE_BUILD)
        })
        .count()
}

/// The hidden command a run starts to build a program beside itself:
/// `ahsare __build-cache [--no-contracts] <file.ahs>`. It prints nothing.
pub fn cmd_build_cache(file_path: &str) -> Result<()> {
    let bundle = load_for_run(file_path)?;
    let Some((entry, _)) = Entry::of(&bundle.source) else {
        return Ok(());
    };
    let _ = build_into_cache(file_path, &bundle, &entry, false);
    keep_proofs(&bundle);
    Ok(())
}

/// `ahsare __prove-cache`: works out the proved lines of the program on standard input and
/// keeps them, as a run that proves them would. Started by [`run_on_interpreter`].
pub fn cmd_prove_cache() -> Result<()> {
    let mut source = String::new();
    if std::io::stdin().read_to_string(&mut source).is_err() {
        return Ok(());
    }
    if let Some(found) = ahsare_lang::proved_lines_text(&source) {
        keep_found_for(&source, found);
    }
    Ok(())
}

/// Starts [`cmd_prove_cache`] as a process of its own, handing it the joined source. It
/// outlives this one; nothing waits for it.
fn spawn_prover(source: &str) {
    if Entry::of(source).is_none() {
        return;
    }
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let mut cmd = Command::new(exe);
    cmd.arg("__prove-cache")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    in_background(&mut cmd);
    if let Ok(mut child) = cmd.spawn() {
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(source.as_bytes());
        }
    }
}

/// Starts [`cmd_build_cache`] as a process of its own. It outlives this one when the
/// interpreter finishes first, and the next run finds the built program.
fn spawn_builder(exe: &Path, file_path: &str) -> Option<Child> {
    let mut cmd = Command::new(exe);
    cmd.arg("__build-cache");
    if !contracts_checked() {
        cmd.arg("--no-contracts");
    }
    if !proofs_used() {
        cmd.arg("--all-checks");
    }
    cmd.arg(file_path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    in_background(&mut cmd);
    cmd.spawn().ok()
}

/// A process that works for a later run (building, proving) runs at the lowest priority,
/// and so does the C compiler it starts: while the interpreter answers this run on every
/// core, it does not wait for them (docs/DESIGN_V146.md).
fn in_background(cmd: &mut Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        extern "C" {
            fn setpriority(which: std::os::raw::c_int, who: u32, prio: std::os::raw::c_int)
                -> std::os::raw::c_int;
        }
        // SAFETY: between fork and exec only `setpriority`, a plain system call, runs; on
        // its failure the process keeps the priority it has.
        unsafe {
            cmd.pre_exec(|| {
                // PRIO_PROCESS, this process (its one thread), the lowest priority.
                setpriority(0, 0, 19);
                Ok(())
            });
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW: no console of its own; IDLE_PRIORITY_CLASS, which the processes
        // it starts take too.
        cmd.creation_flags(0x0800_0000 | 0x0000_0040);
    }
}

// -------------------------------------------------------------------------- built programs

/// Standard input read ahead for a program that reads it (see `run_auto`).
static STDIN_COPY: std::sync::OnceLock<Arc<Vec<u8>>> = std::sync::OnceLock::new();

/// Whether the program may read standard input: `input()` or `sys.stdin` in its text.
fn reads_stdin(source: &str) -> bool {
    source.contains("stdin") || source.contains("input(")
}

/// The built program with the program's own command line (`sys.argv`, its first item the
/// file as the interpreter shows it) and, with `stdin`, this process's standard input;
/// without it, a copy read ahead or none.
fn built_command(program: &Path, opts: RunOptions, stdin: bool) -> Command {
    let mut cmd = Command::new(program);
    cmd.env(
        ahsare_lang::SHOW_RETURN_ENV,
        if opts.show_return { "1" } else { "0" },
    );
    // A built program ends itself when this process is gone (stopped by a time limit, say).
    cmd.env(ahsare_lang::PARENT_PID_ENV, std::process::id().to_string());
    if let Some(argv) = ahsare_lang::program_args_now() {
        if let Some((first, rest)) = argv.split_first() {
            cmd.env("AHSARE_ARGV0", first);
            cmd.args(rest);
        }
    }
    cmd.stdin(if stdin {
        Stdio::inherit()
    } else if STDIN_COPY.get().is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    });
    cmd
}

/// Gives a built program started with a piped standard input the copy read ahead.
/// What was read of standard input for the engines to share.
pub(crate) fn stdin_copy() -> Option<Vec<u8>> {
    STDIN_COPY.get().map(|bytes| bytes.to_vec())
}

fn feed_stdin(child: &mut Child) {
    if let (Some(mut pipe), Some(bytes)) = (child.stdin.take(), STDIN_COPY.get()) {
        let bytes = Arc::clone(bytes);
        std::thread::spawn(move || {
            let _ = pipe.write_all(&bytes);
        });
    }
}

fn show(stdout: &[u8]) {
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(stdout);
    let _ = out.flush();
}

/// `ahsare run --native`: the built program and nothing else. Its output is the program's
/// own, as it comes; an error is the built program's one line.
fn run_native_only(file_path: &str, bundle: &SourceBundle, opts: RunOptions) -> Result<()> {
    let Some((entry, _)) = Entry::of(&bundle.source) else {
        return Err(CliError::Diagnostic(
            "error: --native: no cache directory to build into (set AHSARE_CACHE_DIR)".into(),
        ));
    };
    let how = if entry.program().is_file() {
        "cache=hit"
    } else {
        "cache=built"
    };
    if let Err(reason) = build_into_cache(file_path, bundle, &entry, true) {
        let reason = reason.strip_prefix("error: ").unwrap_or(&reason);
        return Err(CliError::Diagnostic(format!(
            "error: --native: this program cannot be built: {reason}"
        )));
    }
    trace("native", how);
    let status = built_command(&entry.program(), opts, true)
        .status()
        .map_err(CliError::Io)?;
    if !status.success() {
        std::process::exit(status.code().unwrap_or(1));
    }
    Ok(())
}

// ------------------------------------------------------------------------------- automatic

fn run_auto(file_path: &str, bundle: &SourceBundle, opts: RunOptions, eager: bool) -> Result<()> {
    let Some((entry, exe)) = Entry::of(&bundle.source) else {
        return interpret(bundle, opts, "reason=no-cache-directory");
    };
    if entry.refused().is_some() {
        return interpret(bundle, opts, "reason=not-handed-over");
    }
    if reads_stdin(&bundle.source) {
        use std::io::IsTerminal;
        // Someone types the lines: one engine reads them, as they come.
        if std::io::stdin().is_terminal() {
            return interpret(bundle, opts, "reason=reads-a-terminal");
        }
        // Piped or from a file: read once, and both engines are given the same bytes.
        let mut bytes = Vec::new();
        if std::io::stdin().lock().read_to_end(&mut bytes).is_err() {
            return interpret(bundle, opts, "reason=stdin-unreadable");
        }
        ahsare_lang::set_program_stdin(Some(bytes.clone()));
        let _ = STDIN_COPY.set(Arc::new(bytes));
    }
    let program = entry.program();
    let mut how = "cache=hit";
    if eager && !program.is_file() {
        how = "cache=built";
        if build_into_cache(file_path, bundle, &entry, false).is_err() {
            return interpret(bundle, opts, "reason=not-built");
        }
    }
    if program.is_file() {
        return run_kept(bundle, program, opts, how);
    }
    if younger_than(&no_compiler_marker(&entry.dir), NO_COMPILER_FOR) {
        return interpret(bundle, opts, "reason=no-c-compiler");
    }
    let hot = if entry.seen().is_file() {
        Duration::ZERO
    } else {
        hot_after()
    };
    race(file_path, bundle, opts, entry, exe, hot)
}

/// A kept program answers. It is shown when it ends without an error; when it ends any other
/// way the interpreter says which error, and where. While it runs longer than
/// [`HEDGE_AFTER_MS`] the interpreter runs beside it and the first to finish is shown.
fn run_kept(
    bundle: &SourceBundle,
    program: PathBuf,
    opts: RunOptions,
    how: &'static str,
) -> Result<()> {
    let shared = Arc::new(Race::new());
    let (failed, wait) = mpsc::channel::<()>();
    let spawned = {
        let shared = Arc::clone(&shared);
        std::thread::Builder::new()
            .name("built".into())
            .spawn(move || {
                // Returns only when the built program did not end cleanly (or lost).
                run_built(&shared, &program, opts, how);
                let _ = failed.send(());
            })
    };
    if spawned.is_err() {
        return interpret(bundle, opts, "reason=no-thread");
    }
    match wait.recv_timeout(hedge_after()) {
        Err(mpsc::RecvTimeoutError::Timeout) => {
            let run = run_on_interpreter(bundle);
            // Asked before the built program is told to stop: stopping it ends its thread
            // too, and that is not a failure of the built program.
            let why = match wait.try_recv() {
                Err(mpsc::TryRecvError::Empty) => "reason=finished-before-built-program",
                _ => "reason=built-program-failed",
            };
            shared.interpreter_finished();
            trace("interpreter", why);
            report_run(bundle, &run, opts)
        }
        _ => interpret(bundle, opts, "reason=built-program-failed"),
    }
}

/// What the interpreter (this thread) and the thread that builds share.
struct Race {
    /// Who shows the result: set once, by whoever finishes first.
    decided: Mutex<bool>,
    /// The interpreter has finished: nothing more is to be started.
    cancelled: AtomicBool,
    /// The built program while it runs.
    child: Mutex<Option<Child>>,
}

impl Race {
    fn new() -> Race {
        Race {
            decided: Mutex::new(false),
            cancelled: AtomicBool::new(false),
            child: Mutex::new(None),
        }
    }

    /// The interpreter has its result. Returns when that result is the one to show; when
    /// the built program finished first, its thread is printing and ends the process, and
    /// this call does not return.
    fn interpreter_finished(&self) {
        let mut decided = self.decided.lock().unwrap_or_else(|e| e.into_inner());
        if *decided {
            drop(decided);
            loop {
                std::thread::park();
            }
        }
        *decided = true;
        drop(decided);
        self.cancelled.store(true, Ordering::SeqCst);
        if let Some(child) = self
            .child
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_mut()
        {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn race(
    file_path: &str,
    bundle: &SourceBundle,
    opts: RunOptions,
    entry: Entry,
    exe: PathBuf,
    hot: Duration,
) -> Result<()> {
    let started = Instant::now();
    let seen = entry.seen();
    let cache_dir = entry.dir.clone();
    let shared = Arc::new(Race::new());
    let (finished, wait) = mpsc::channel::<()>();
    let spawned = {
        let shared = Arc::clone(&shared);
        let file_path = file_path.to_string();
        std::thread::Builder::new()
            .name("build".into())
            .spawn(move || build_and_run(&shared, &wait, &entry, &exe, &file_path, opts, hot))
    };

    let run = run_on_interpreter(bundle);
    let took = started.elapsed();

    if spawned.is_ok() {
        shared.interpreter_finished();
        let _ = finished.send(());
        // Long enough to gain from a built program, and the interpreter finished first: the
        // next run of the same text starts the build at once. (A build that was started
        // beside this run removes the note when it is done.)
        if took >= hot_after() / WORTH_PART && run.error.is_none() && !seen.is_file() {
            let _ = create_cache_dir(&cache_dir).and_then(|()| std::fs::write(&seen, ""));
        }
    }
    trace("interpreter", "reason=finished-first");
    report_run(bundle, &run, opts)
}

/// The other side of [`race`]: waits until the program has proved worth building, has it
/// built, runs the built program and, when that ends well before the interpreter has
/// finished, prints its output and ends the process.
fn build_and_run(
    shared: &Race,
    interpreter_finished: &mpsc::Receiver<()>,
    entry: &Entry,
    exe: &Path,
    file_path: &str,
    opts: RunOptions,
    hot: Duration,
) {
    if !matches!(
        interpreter_finished.recv_timeout(hot),
        Err(mpsc::RecvTimeoutError::Timeout)
    ) {
        return;
    }
    if entry.being_built() {
        while entry.being_built() && !shared.cancelled.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(20));
        }
    } else {
        // One build per two processors at a time: a harness that starts a hundred long
        // programs at once does not start a hundred C compilers.
        let room = std::thread::available_parallelism().map_or(1, |n| n.get() / 2);
        if builds_under_way(&entry.dir) >= room.max(1) {
            return;
        }
        let Some(mut builder) = spawn_builder(exe, file_path) else {
            return;
        };
        let _ = builder.wait();
    }
    let program = entry.program();
    if !program.is_file() || entry.refused().is_some() {
        return;
    }
    run_built(shared, &program, opts, "cache=built-beside");
}

/// Runs the built program. When it ends without an error, wrote nothing to stderr and the
/// interpreter has not finished before it, its output is printed and the process ends here.
/// Otherwise this returns and nothing was shown.
fn run_built(shared: &Race, program: &Path, opts: RunOptions, how: &str) {
    let (mut stdout, mut stderr) = {
        let mut slot = shared.child.lock().unwrap_or_else(|e| e.into_inner());
        if shared.cancelled.load(Ordering::SeqCst) {
            return;
        }
        let Ok(mut child) = built_command(program, opts, false)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
        else {
            return;
        };
        feed_stdin(&mut child);
        let pipes = (child.stdout.take(), child.stderr.take());
        *slot = Some(child);
        pipes
    };
    let errors = std::thread::spawn(move || {
        let mut text = Vec::new();
        if let Some(pipe) = stderr.as_mut() {
            let _ = pipe.read_to_end(&mut text);
        }
        text
    });
    let mut printed = Vec::new();
    let read = match stdout.as_mut() {
        Some(pipe) => pipe.read_to_end(&mut printed).is_ok(),
        None => false,
    };
    let errors = errors.join().unwrap_or_else(|_| vec![1]);
    let ended_well = shared
        .child
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_mut()
        .and_then(|c| c.wait().ok())
        .is_some_and(|s| s.success());
    if !(read && ended_well && errors.is_empty()) {
        return;
    }
    let mut decided = shared.decided.lock().unwrap_or_else(|e| e.into_inner());
    if *decided {
        return;
    }
    *decided = true;
    trace("native", how);
    show(&printed);
    // The interpreter is still at work on the same program; its answer is not needed.
    std::process::exit(0);
}

// --------------------------------------------------------------------------- `ahsare cache`

/// `ahsare cache`: where built programs are kept and how many; `ahsare cache clear` empties it.
pub fn cmd_cache(clear: bool) -> Result<()> {
    let Some(dir) = cache_root() else {
        println!(
            "No cache directory: set AHSARE_CACHE_DIR to have `ahsare run` keep built programs."
        );
        return Ok(());
    };
    let (mut count, mut bytes) = (0usize, 0u64);
    if let Ok(read) = std::fs::read_dir(&dir) {
        for item in read.flatten() {
            let path = item.path();
            if path.extension().is_some_and(|e| e == "bin" || e == "exe")
                && !item.file_name().to_string_lossy().starts_with("tmp-")
            {
                count += 1;
                bytes += item.metadata().map(|m| m.len()).unwrap_or(0);
            }
            if clear {
                if path.is_dir() {
                    let _ = std::fs::remove_dir_all(&path);
                } else {
                    let _ = std::fs::remove_file(&path);
                }
            }
        }
    }
    let size = format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0));
    if clear {
        println!(
            "Removed {count} built programs ({size}) from {}",
            dir.display()
        );
    } else {
        println!("Built programs kept for `ahsare run`: {count} ({size})");
        println!("Directory: {}", dir.display());
        println!("`ahsare cache clear` empties it; AHSARE_CACHE_DIR moves it; AHSARE_NATIVE=0 turns it off.");
    }
    Ok(())
}
