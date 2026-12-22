//! `ahsare verify`: one command that checks a program, runs it on a set of cases and says in
//! one JSON record whether every case passed. It replaces chains like
//! `check && run > out && cmp expected out`, whose result depends on the caller reading every
//! exit code. The record and the exit code never disagree: exit 0 exactly when `ok` is true.
//!
//! Each case runs in a new, empty directory (with the files the case provides), in its own
//! process, under a time limit. A case ends in one of these statuses:
//!
//! * `passed`;
//! * `timeout`: stopped after `timeout_ms`;
//! * `nonzero_exit`: the program failed, and the case expected it to succeed;
//! * `missing_error`: the case expected an error and the program succeeded;
//! * `wrong_error`: the program failed with a message that does not contain `error`;
//! * `wrong_stdout`: the output differs (the first differing line is shown);
//! * `unexpected_stderr`: the output is right but the program wrote to stderr;
//! * `expected_unreadable`: the case's `stdout_file` could not be read;
//! * `setup_failed`: the case's files could not be written, or the program could not start;
//! * `build_failed`: `--engine native` could not compile the program.

use crate::commands::{write_report_atomically, CliError, Result};
use serde_json::{json, Value as Json};
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Version of the `verify` record; it changes when a field changes meaning.
pub use ahsare_lang::VERIFY_REPORT_VERSION;

/// Time limit of one case unless the case or `--timeout-ms` sets another.
pub const DEFAULT_TIMEOUT_MS: u64 = 10_000;

/// At most this much of a program's stderr is kept per case.
const STDERR_KEEP: usize = 2_000;

/// Which engine runs the cases.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Engine {
    /// `ahsare run --no-return-value` in a child process.
    Interpreter,
    /// `ahsare build` once, then the native binary for every case.
    Native,
}

impl Engine {
    fn name(self) -> &'static str {
        match self {
            Engine::Interpreter => "interpreter",
            Engine::Native => "native",
        }
    }

    /// Parses `--engine`.
    pub fn parse(text: &str) -> Option<Engine> {
        match text {
            "interpreter" => Some(Engine::Interpreter),
            "native" => Some(Engine::Native),
            _ => None,
        }
    }
}

/// Options of `ahsare verify`.
#[derive(Clone, Debug)]
pub struct VerifyOptions {
    /// The cases file (`{"cases": [...]}`).
    pub cases: String,
    /// The engine that runs the cases.
    pub engine: Engine,
    /// Time limit per case (a case's own `timeout_ms` wins).
    pub timeout_ms: u64,
    /// An earlier full `verify` record: print only the cases whose result changed.
    pub since: Option<String>,
    /// Also write the full record there, so the next `--since` has a baseline.
    pub save_report: Option<String>,
}

/// One case as read from the cases file.
struct Case {
    name: String,
    files: Vec<(String, String)>,
    stdout: std::result::Result<String, String>,
    error: Option<String>,
    timeout_ms: u64,
}

fn hex16(h: blake3::Hash) -> String {
    h.to_hex()[..16].to_string()
}

/// Whether `name` is a plain relative path that stays inside the case directory.
fn safe_relative(name: &str) -> bool {
    let p = Path::new(name);
    !name.is_empty()
        && p.components()
            .all(|c| matches!(c, Component::Normal(_)) || matches!(c, Component::CurDir))
}

/// Reads and validates the cases file. The returned hash covers the file and every
/// `stdout_file` it names, so a changed expectation changes the execution id.
fn read_cases(
    path: &str,
    default_timeout: u64,
) -> std::result::Result<(Vec<Case>, String), String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read '{path}': {e}"))?;
    let doc: Json =
        serde_json::from_str(&text).map_err(|e| format!("'{path}' is not JSON: {e}"))?;
    let items = doc["cases"]
        .as_array()
        .ok_or_else(|| format!("'{path}' has no \"cases\" list"))?;
    if items.is_empty() {
        return Err(format!("'{path}' lists no cases"));
    }
    let base = Path::new(path)
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default();
    let mut hasher = blake3::Hasher::new();
    hasher.update(text.as_bytes());
    let mut cases = Vec::new();
    let mut names = std::collections::HashSet::new();
    for (i, item) in items.iter().enumerate() {
        let name = item["name"]
            .as_str()
            .map(str::to_string)
            .unwrap_or_else(|| format!("case {}", i + 1));
        if !names.insert(name.clone()) {
            return Err(format!("two cases are named '{name}'"));
        }
        let mut files = Vec::new();
        if let Some(map) = item["files"].as_object() {
            for (file, content) in map {
                let content = content
                    .as_str()
                    .ok_or_else(|| format!("case '{name}': file '{file}' must be a string"))?;
                if !safe_relative(file) {
                    return Err(format!(
                        "case '{name}': file '{file}' must be a relative path inside the case directory"
                    ));
                }
                files.push((file.clone(), content.to_string()));
            }
        } else if !item["files"].is_null() {
            return Err(format!("case '{name}': \"files\" must be an object"));
        }
        let stdout = match (item["stdout"].as_str(), item["stdout_file"].as_str()) {
            (Some(s), None) => Ok(s.to_string()),
            (None, Some(f)) => {
                let full = base.join(f);
                match std::fs::read(&full) {
                    Ok(bytes) => {
                        hasher.update(&bytes);
                        String::from_utf8(bytes)
                            .map_err(|_| format!("'{}' is not UTF-8", full.display()))
                    }
                    Err(e) => Err(format!("cannot read '{}': {e}", full.display())),
                }
            }
            (None, None) if item["error"].is_string() => Ok(String::new()),
            _ => {
                return Err(format!(
                    "case '{name}' needs exactly one of \"stdout\" and \"stdout_file\""
                ))
            }
        };
        let error = match &item["error"] {
            Json::Null => None,
            Json::String(s) => Some(s.clone()),
            _ => return Err(format!("case '{name}': \"error\" must be a string")),
        };
        let timeout_ms = match &item["timeout_ms"] {
            Json::Null => default_timeout,
            v => v.as_u64().filter(|n| *n > 0).ok_or_else(|| {
                format!("case '{name}': \"timeout_ms\" must be a positive integer")
            })?,
        };
        cases.push(Case {
            name,
            files,
            stdout,
            error,
            timeout_ms,
        });
    }
    Ok((cases, hex16(hasher.finalize())))
}

/// `\r\n` read as `\n`, so the same output compares equal on Windows and elsewhere.
fn normal(text: &str) -> String {
    text.replace("\r\n", "\n")
}

/// The first line where `expected` and `actual` differ (1-based), with both lines.
fn first_difference(expected: &str, actual: &str) -> Json {
    let (e, a): (Vec<&str>, Vec<&str>) =
        (expected.split('\n').collect(), actual.split('\n').collect());
    let n = e.len().max(a.len());
    for i in 0..n {
        let (x, y) = (e.get(i), a.get(i));
        if x != y {
            return json!({
                "line": i + 1,
                "expected": x.map_or(Json::Null, |s| json!(s)),
                "actual": y.map_or(Json::Null, |s| json!(s)),
            });
        }
    }
    Json::Null
}

/// Output of one process run under a time limit.
struct Ran {
    stdout: String,
    stderr: String,
    code: Option<i32>,
    timed_out: bool,
    ms: u128,
}

/// How long the output of a finished or stopped program is still read. A process the program
/// started may keep its pipes open; it must not hold `verify` beyond its time limit.
const DRAIN_GRACE: Duration = Duration::from_millis(500);

/// Reads `pipe` into a shared buffer, so what arrived can be taken without waiting for EOF.
fn reader<R: Read + Send + 'static>(
    mut pipe: R,
) -> (
    std::sync::Arc<std::sync::Mutex<Vec<u8>>>,
    std::thread::JoinHandle<()>,
) {
    let buf = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = std::sync::Arc::clone(&buf);
    let handle = std::thread::spawn(move || {
        let mut chunk = [0u8; 8192];
        while let Ok(n) = pipe.read(&mut chunk) {
            if n == 0 {
                break;
            }
            if let Ok(mut b) = sink.lock() {
                b.extend_from_slice(&chunk[..n]);
            }
        }
    });
    (buf, handle)
}

/// Stops the program and, on Unix, every process it started (they share its process group).
fn stop(child: &mut std::process::Child) {
    #[cfg(unix)]
    {
        let _ = Command::new("kill")
            .args(["-KILL", &format!("-{}", child.id())])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn run_limited(mut cmd: Command, dir: &Path, timeout: Duration) -> std::io::Result<Ran> {
    let started = Instant::now();
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let mut child = cmd
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let (out, out_thread) = reader(child.stdout.take().expect("piped"));
    let (err, err_thread) = reader(child.stderr.take().expect("piped"));
    let mut timed_out = false;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break Some(status);
        }
        if started.elapsed() >= timeout {
            timed_out = true;
            stop(&mut child);
            break None;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    let drained = Instant::now();
    while !(out_thread.is_finished() && err_thread.is_finished()) && drained.elapsed() < DRAIN_GRACE
    {
        std::thread::sleep(Duration::from_millis(5));
    }
    let take = |b: &std::sync::Arc<std::sync::Mutex<Vec<u8>>>| {
        b.lock()
            .map(|v| String::from_utf8_lossy(&v).into_owned())
            .unwrap_or_default()
    };
    Ok(Ran {
        stdout: take(&out),
        stderr: take(&err),
        code: status.and_then(|s| s.code()),
        timed_out,
        ms: started.elapsed().as_millis(),
    })
}

/// A new empty directory for one case or build.
fn fresh_dir(tag: &str) -> std::io::Result<PathBuf> {
    static COUNTER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("ahsare-verify-{}-{tag}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

fn kept_stderr(text: &str) -> String {
    let text = normal(text);
    if text.len() <= STDERR_KEEP {
        return text;
    }
    let mut end = STDERR_KEEP;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &text[..end])
}

/// Runs one case and returns its record.
fn run_case(case: &Case, program: &[String]) -> Json {
    let mut record = json!({ "name": case.name, "timeout_ms": case.timeout_ms });
    let fail = |mut r: Json, status: &str, detail: Json| {
        r["status"] = json!(status);
        if !detail.is_null() {
            r["detail"] = detail;
        }
        r
    };
    let expected = match &case.stdout {
        Ok(s) => normal(s),
        Err(why) => return fail(record, "expected_unreadable", json!(why)),
    };
    let dir = match fresh_dir("case") {
        Ok(d) => d,
        Err(e) => return fail(record, "setup_failed", json!(e.to_string())),
    };
    for (name, content) in &case.files {
        let path = dir.join(name);
        let written = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&path, content));
        if let Err(e) = written {
            let _ = std::fs::remove_dir_all(&dir);
            return fail(
                record,
                "setup_failed",
                json!(format!("cannot write '{name}': {e}")),
            );
        }
    }
    let mut cmd = Command::new(&program[0]);
    // A case runs in a folder made for it: nobody takes that back.
    cmd.env("AHSARE_UNDO", "0");
    cmd.args(&program[1..]);
    let ran = run_limited(cmd, &dir, Duration::from_millis(case.timeout_ms));
    let _ = std::fs::remove_dir_all(&dir);
    let ran = match ran {
        Ok(r) => r,
        Err(e) => return fail(record, "setup_failed", json!(format!("cannot start: {e}"))),
    };
    record["duration_ms"] = json!(ran.ms);
    record["exit_code"] = ran.code.map_or(Json::Null, |c| json!(c));
    let stdout = normal(&ran.stdout);
    let stderr = kept_stderr(&ran.stderr);
    if ran.timed_out {
        return fail(record, "timeout", Json::Null);
    }
    let succeeded = ran.code == Some(0);
    match (&case.error, succeeded) {
        (None, false) => {
            record["stderr"] = json!(stderr);
            return fail(record, "nonzero_exit", Json::Null);
        }
        (Some(want), true) => return fail(record, "missing_error", json!(want)),
        (Some(want), false) if !ran.stderr.contains(want.as_str()) => {
            record["stderr"] = json!(stderr);
            return fail(record, "wrong_error", json!(want));
        }
        _ => {}
    }
    if stdout != expected {
        return fail(record, "wrong_stdout", first_difference(&expected, &stdout));
    }
    if case.error.is_none() && !ran.stderr.is_empty() {
        record["stderr"] = json!(stderr);
        return fail(record, "unexpected_stderr", Json::Null);
    }
    record["status"] = json!("passed");
    record
}

/// The record of a case without what changes between identical runs.
fn comparable(case: &Json) -> Json {
    let mut c = case.clone();
    if let Some(obj) = c.as_object_mut() {
        obj.remove("duration_ms");
    }
    c
}

/// The change since an earlier full record of the same program: only cases whose result
/// changed carry details; cases that still fail the same way are listed by name.
fn diff(previous: &Json, current: &Json) -> std::result::Result<Json, String> {
    if previous["kind"] != "verify" {
        return Err(
            "it is not a full verify record (kind \"verify\"); save one with --save-report".into(),
        );
    }
    if previous["verify_report_version"] != json!(VERIFY_REPORT_VERSION) {
        return Err(format!(
            "it has verify_report_version {}, this ahsare writes {VERIFY_REPORT_VERSION}",
            previous["verify_report_version"]
        ));
    }
    if previous["file"] != current["file"] {
        return Err(format!(
            "it is the record of {}, not of {}",
            previous["file"], current["file"]
        ));
    }
    let before: Vec<Json> = previous["cases"].as_array().cloned().unwrap_or_default();
    let find = |name: &Json| before.iter().find(|c| &c["name"] == name);
    let (mut changed, mut still_failing, mut still_passing) = (Vec::new(), Vec::new(), 0);
    for case in current["cases"].as_array().into_iter().flatten() {
        match find(&case["name"]) {
            Some(old) if comparable(old) == comparable(case) => {
                if case["status"] == "passed" {
                    still_passing += 1;
                } else {
                    still_failing.push(case["name"].clone());
                }
            }
            Some(old) => changed.push(json!({ "before": old["status"], "now": case })),
            None => changed.push(json!({ "before": Json::Null, "now": case })),
        }
    }
    let removed: Vec<Json> = before
        .iter()
        .filter(|old| {
            !current["cases"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|c| c["name"] == old["name"])
        })
        .map(|old| old["name"].clone())
        .collect();
    let check_changed = previous["check"]["report_id"] != current["check"]["report_id"];
    Ok(json!({
        "kind": "verify_diff",
        "verify_report_version": VERIFY_REPORT_VERSION,
        "ahsare_version": current["ahsare_version"],
        "file": current["file"],
        "ok": current["ok"],
        "previous_execution_id": previous["execution_id"],
        "execution_id": current["execution_id"],
        "source_changed": previous["source_id"] != current["source_id"],
        "check": if check_changed { current["check"].clone() } else { json!({ "unchanged": true, "ok": current["check"]["ok"] }) },
        "counts": current["counts"],
        "changed": changed,
        "still_failing": still_failing,
        "still_passing": still_passing,
        "removed": removed,
    }))
}

/// The command that runs the program for one case, and a directory to clean up afterwards.
fn program_command(
    file: &Path,
    engine: Engine,
) -> std::result::Result<(Vec<String>, Option<PathBuf>), String> {
    let exe = std::env::current_exe().map_err(|e| format!("cannot find the ahsare binary: {e}"))?;
    let exe = exe.display().to_string();
    let file = file.display().to_string();
    match engine {
        Engine::Interpreter => Ok((
            // `--interp`: this engine is the interpreter, whatever `ahsare run` would pick.
            vec![
                exe,
                "run".into(),
                "--interp".into(),
                file,
                "--no-return-value".into(),
            ],
            None,
        )),
        Engine::Native => {
            let dir = fresh_dir("build").map_err(|e| e.to_string())?;
            let bin = dir.join(if cfg!(windows) {
                "program.exe"
            } else {
                "program"
            });
            let mut cmd = Command::new(&exe);
            cmd.args(["build", &file, "-o", &bin.display().to_string()]);
            let built =
                run_limited(cmd, &dir, Duration::from_secs(300)).map_err(|e| e.to_string())?;
            if built.code != Some(0) {
                let _ = std::fs::remove_dir_all(&dir);
                return Err(kept_stderr(&format!("{}{}", built.stderr, built.stdout)));
            }
            Ok((vec![bin.display().to_string()], Some(dir)))
        }
    }
}

/// `ahsare verify <file.ahs> --cases <cases.json>`: prints the JSON record (or the change since
/// `--since`) and fails exactly when `ok` is false.
pub fn cmd_verify(file_path: &str, opts: &VerifyOptions) -> Result<()> {
    let file = Path::new(file_path);
    if !file.exists() {
        return Err(CliError::FileNotFound(file_path.to_string()));
    }
    let absolute = std::fs::canonicalize(file)?;
    let absolute = PathBuf::from(
        absolute
            .display()
            .to_string()
            .trim_start_matches(r"\\?\")
            .to_string(),
    );
    let check = ahsare_lang::check_report_file_with(file, &ahsare_lang::CheckOptions::default());
    let source_id = check["source_id"].clone();
    let mut record = json!({
        "kind": "verify",
        "verify_report_version": VERIFY_REPORT_VERSION,
        "ahsare_version": env!("CARGO_PKG_VERSION"),
        "commit": env!("AHSARE_GIT_COMMIT"),
        "file": file_path,
        "source_id": source_id,
        "engine": opts.engine.name(),
        "platform": format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH),
        "newlines": "CRLF is read as LF on both sides",
        "check": {
            "ok": check["ok"],
            "report_id": check["report_id"],
            "counts": check["counts"],
        },
    });
    let mut failure: Option<String> = None;
    match read_cases(&opts.cases, opts.timeout_ms) {
        Err(why) => {
            record["error"] = json!(why);
            record["cases"] = json!([]);
            failure = Some(why);
        }
        Ok((cases, cases_id)) => {
            let mut h = blake3::Hasher::new();
            for part in [
                source_id.as_str().unwrap_or(""),
                env!("CARGO_PKG_VERSION"),
                env!("AHSARE_GIT_COMMIT"),
                opts.engine.name(),
                record["platform"].as_str().unwrap_or(""),
                &cases_id,
                &opts.timeout_ms.to_string(),
            ] {
                h.update(&(part.len() as u64).to_le_bytes());
                h.update(part.as_bytes());
            }
            record["cases_id"] = json!(format!("cases-{cases_id}"));
            record["execution_id"] = json!(format!("execution-{}", hex16(h.finalize())));
            if check["ok"] != true {
                record["check"]["diagnostics"] = check["diagnostics"].clone();
                record["cases"] = json!([]);
                record["skipped"] = json!("the static check failed; no case was run");
            } else {
                match program_command(&absolute, opts.engine) {
                    Err(why) => {
                        record["cases"] = json!(cases
                            .iter()
                            .map(|c| json!({ "name": c.name, "status": "build_failed", "detail": why }))
                            .collect::<Vec<_>>());
                    }
                    Ok((program, cleanup)) => {
                        record["cases"] = json!(cases
                            .iter()
                            .map(|c| run_case(c, &program))
                            .collect::<Vec<_>>());
                        if let Some(dir) = cleanup {
                            let _ = std::fs::remove_dir_all(dir);
                        }
                    }
                }
            }
        }
    }
    let list: Vec<Json> = record["cases"].as_array().cloned().unwrap_or_default();
    let passed = list.iter().filter(|c| c["status"] == "passed").count();
    record["counts"] =
        json!({ "cases": list.len(), "passed": passed, "failed": list.len() - passed });
    let ok = failure.is_none() && check["ok"] == true && !list.is_empty() && passed == list.len();
    record["ok"] = json!(ok);

    let mut baseline: Option<(String, Vec<u8>)> = None;
    let shown = match &opts.since {
        None => record.clone(),
        Some(old) => {
            let text = std::fs::read_to_string(old)
                .map_err(|_| CliError::FileNotFound(old.to_string()))?;
            baseline = Some((old.clone(), text.clone().into_bytes()));
            let previous: Json = serde_json::from_str(&text).map_err(|e| {
                CliError::InvalidArgs(format!("'{old}' is not a verify record: {e}"))
            })?;
            diff(&previous, &record).map_err(|why| {
                CliError::InvalidArgs(format!("cannot compare with '{old}': {why}"))
            })?
        }
    };
    if let Some(path) = &opts.save_report {
        if crate::publish::same_file(Path::new(path), file) {
            return Err(CliError::InvalidArgs(format!(
                "--save-report '{path}' is the program itself; choose another file"
            )));
        }
        let full = serde_json::to_string_pretty(&record).expect("JSON values serialize") + "\n";
        let expected = baseline
            .as_ref()
            .filter(|(old, _)| crate::publish::same_file(Path::new(old), Path::new(path)))
            .map(|(_, bytes)| bytes.as_slice());
        write_report_atomically(Path::new(path), &full, expected, None)
            .map_err(|e| CliError::InvalidArgs(format!("cannot write '{path}': {e}")))?;
    }
    println!(
        "{}",
        serde_json::to_string_pretty(&shown).expect("JSON values serialize")
    );
    if ok {
        Ok(())
    } else if let Some(why) = failure {
        Err(CliError::InvalidArgs(why))
    } else if check["ok"] != true {
        Err(CliError::Diagnostic(format!(
            "verify failed for '{file_path}': the static check failed, no case was run (see the JSON record)"
        )))
    } else {
        Err(CliError::Diagnostic(format!(
            "verify failed for '{file_path}': {passed} of {} cases passed (see the JSON record)",
            list.len()
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    fn case(stdout: &str, error: Option<&str>, timeout_ms: u64) -> Case {
        Case {
            name: "c".into(),
            files: vec![("in.txt".into(), "data".into())],
            stdout: Ok(stdout.into()),
            error: error.map(str::to_string),
            timeout_ms,
        }
    }

    #[cfg(unix)]
    fn sh(script: &str) -> Vec<String> {
        vec!["sh".into(), "-c".into(), script.into()]
    }

    /// Statuses no Ahsare program can produce on purpose, checked with a shell as the program.
    #[cfg(unix)]
    #[test]
    fn stderr_timeouts_and_case_files_are_judged_apart() {
        let r = run_case(&case("x\n", None, 5_000), &sh("echo x; echo warn >&2"));
        assert_eq!(r["status"], "unexpected_stderr", "{r}");
        assert_eq!(r["stderr"], "warn\n");
        let started = Instant::now();
        // `sleep` runs as a child of the shell and holds the output pipes open.
        let r = run_case(&case("", None, 200), &sh("sleep 5; echo late"));
        assert_eq!(r["status"], "timeout", "{r}");
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "{:?}",
            started.elapsed()
        );
        // A program that ends while a process it started still holds the pipes is not held up.
        let started = Instant::now();
        let r = run_case(
            &case("early\n", None, 5_000),
            &sh("echo early; (sleep 5 &)"),
        );
        assert_eq!(r["status"], "passed", "{r}");
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "{:?}",
            started.elapsed()
        );
        // The case's files are there, in a directory of its own, and nothing else is.
        let r = run_case(
            &case("data\n", None, 5_000),
            &sh("cat in.txt; echo; ls | wc -l | tr -d ' '"),
        );
        assert_eq!(r["status"], "wrong_stdout", "{r}");
        assert_eq!(
            r["detail"],
            json!({ "line": 2, "expected": "", "actual": "1" })
        );
        let r = run_case(
            &case("", Some("boom"), 5_000),
            &sh("echo other >&2; exit 3"),
        );
        assert_eq!(r["status"], "wrong_error", "{r}");
        assert_eq!(r["exit_code"], 3);
        let r = run_case(&case("", Some("boom"), 5_000), &sh("true"));
        assert_eq!(r["status"], "missing_error", "{r}");
        let r = run_case(&case("", None, 5_000), &sh("echo boom >&2; exit 1"));
        assert_eq!(r["status"], "nonzero_exit", "{r}");
        let r = run_case(&case("ok\r\n", None, 5_000), &sh("printf 'ok\\r\\n'"));
        assert_eq!(r["status"], "passed", "{r}");
        let missing = Case {
            stdout: Err("cannot read 'x'".into()),
            ..case("", None, 5_000)
        };
        assert_eq!(
            run_case(&missing, &sh("true"))["status"],
            "expected_unreadable"
        );
        let r = run_case(&case("", None, 5_000), &["/no/such/program".to_string()]);
        assert_eq!(r["status"], "setup_failed", "{r}");
    }

    #[test]
    fn case_files_stay_inside_their_directory() {
        assert!(safe_relative("in.txt"));
        assert!(safe_relative("data/in.txt"));
        assert!(!safe_relative("../in.txt"));
        assert!(!safe_relative("/etc/passwd"));
        assert!(!safe_relative(""));
    }

    #[test]
    fn the_first_difference_names_its_line() {
        assert_eq!(
            first_difference("a\nb\n", "a\nc\n"),
            json!({ "line": 2, "expected": "b", "actual": "c" })
        );
        assert_eq!(
            first_difference("a\n", "a\nextra\n"),
            json!({ "line": 2, "expected": "", "actual": "extra" })
        );
        assert_eq!(first_difference("a\n", "a\n"), Json::Null);
        assert_eq!(normal("a\r\nb\r\n"), "a\nb\n");
    }
}
