//! Running tool scripts (docs/DESIGN_V13.md): `ahsare run --tools`, `ahsare tools`, and the
//! gateway `ahsare mcp --tools`, an MCP server that shows a model two tools (`ahsare_tools`,
//! `ahsare_run`) in place of every tool of the servers behind it.
//!
//! The gateway runs each script in a process of its own (`ahsare run --tool-pipe --sandbox`),
//! which has no file access, no tools file and an empty environment: a `tool` call there is a
//! line to the gateway, which holds the servers and the policy and writes the answer back.
//! So what a server's entry in the tools file carries (a command, keys in `env`) never
//! reaches the process that runs model-written code, and a script that hangs or runs out of
//! memory takes only that process with it.

use crate::commands::{CliError, Result};
use crate::tape::Tape;
use crate::tools::{plan_json, plan_lines, read_plan, Change, ToolSet, Writes};
use ahsare_lang::{SourceBundle, ToolError};
use serde_json::{json, Value as J};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Instant;

/// What a model needs to write a tool script, on one screen. `ahsare tools --guide` prints
/// it and the gateway sends it with the tool list. Its program is run by the command-line
/// tests against `ahsare mcp --demo` and prints what the page says.
pub const TOOL_SCRIPT_GUIDE: &str = include_str!("tool_script_guide.md");

/// What `ahsare tools --guide` adds for whoever runs scripts from a shell (the gateway does
/// the same by itself, so its guide leaves this out).
const SHELL_GUIDE: &str = "- From a shell: `ahsare run --tools t.json --record run.tape s.ahs` also keeps every answer in `run.tape`. After you change the script, `ahsare run --replay run.tape s.ahs` runs it against those answers without asking the servers; add `--tools t.json` and only what the tape lacks is asked.\n";

/// The options of a run with tools.
#[derive(Clone, Debug, Default)]
pub struct ToolRun {
    /// The tools file (`--tools`, else `AHSARE_TOOLS`).
    pub config: Option<PathBuf>,
    /// `--sandbox`: no file built-ins and no imports.
    pub sandbox: bool,
    /// `--writes allow|plan|deny`, over the tools file's own choice.
    pub writes: Option<Writes>,
    /// `--plan <file>`: where a plan run writes its plan.
    pub plan_out: Option<PathBuf>,
    /// `--apply <file>`: the approved plan this run carries out.
    pub apply: Option<PathBuf>,
    /// `--tool-pipe`: the gateway is on the other end of stdin and stdout.
    pub pipe: bool,
    pub show_return: bool,
    /// `--record <file>`: where the run's calls and answers are written (docs/DESIGN_V17.md).
    pub record: Option<PathBuf>,
    /// `--replay <file>`: the tape the run takes its answers from. Without a tools file no
    /// server is started and a call the tape does not hold stops the run.
    pub replay: Option<PathBuf>,
}

fn load(file_path: &str, sandbox: bool) -> Result<SourceBundle> {
    if !sandbox {
        return crate::commands::load_program(file_path);
    }
    let path = Path::new(file_path);
    if !path.exists() {
        return Err(CliError::FileNotFound(file_path.to_string()));
    }
    let text = std::fs::read_to_string(path)?;
    ahsare_lang::bundle_from(path, text, &mut |_| {
        Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "this run has no file access (sandbox), so it cannot import",
        ))
    })
    .map_err(|e| CliError::Diagnostic(e.format_diagnostic()))
}

fn error_text(bundle: &SourceBundle, run: &ahsare_lang::ProgramRun) -> Option<String> {
    run.error.as_ref().map(|e| {
        if crate::commands::plain_errors() {
            bundle.format_diagnostic_at(e, run.error_line)
        } else {
            bundle.format_repair(e, run.error_line, run.fault.as_ref())
        }
    })
}

/// `ahsare run` with any of `--tools`, `--sandbox`, `--plan`, `--apply`, `--writes`,
/// `--tool-pipe`.
pub fn cmd_run_tools(file_path: &str, opts: ToolRun) -> Result<()> {
    if opts.pipe {
        return run_piped(file_path);
    }
    let bundle = load(file_path, opts.sandbox)?;
    let tape = match &opts.replay {
        Some(path) => Some(Tape::read(path).map_err(CliError::InvalidArgs)?),
        None => None,
    };
    let mut set = match (&opts.config, &tape) {
        (Some(config), _) => ToolSet::load(config).map_err(CliError::InvalidArgs)?,
        // A tape alone: its tools and its answers, and no server.
        (None, Some(tape)) => {
            if opts.record.is_some() {
                return Err(CliError::InvalidArgs(
                    "`--record` with `--replay` needs the servers for what the tape does not hold: `--tools <config.json>`"
                        .into(),
                ));
            }
            ToolSet::offline(tape)
        }
        (None, None) => {
            if opts.plan_out.is_some()
                || opts.apply.is_some()
                || opts.writes.is_some()
                || opts.record.is_some()
            {
                return Err(CliError::InvalidArgs(
                    "`--plan`, `--apply`, `--writes` and `--record` need a tools file: `--tools <config.json>`"
                        .into(),
                ));
            }
            // `--sandbox` alone: a run without file access and without tools.
            ahsare_lang::set_file_access(false);
            let run = ahsare_lang::run_source(&bundle.source);
            ahsare_lang::set_file_access(true);
            return finish(&bundle, &run, opts.show_return);
        }
    };
    if let (Some(tape), Some(path)) = (&tape, &opts.replay) {
        set.replay_from(tape, path.display().to_string());
    }
    if opts.record.is_some() {
        set.record();
    }
    if let Some(w) = opts.writes {
        set.writes = w;
    }
    if let Ok(sites) = ahsare_lang::tool_call_sites(&bundle.source) {
        let problems = set.validate(&sites);
        if !problems.is_empty() {
            return Err(CliError::Diagnostic(unfit(&problems)));
        }
    }
    let approved = match &opts.apply {
        Some(path) => {
            let text = std::fs::read_to_string(path).map_err(|e| {
                CliError::InvalidArgs(format!("cannot read the plan `{}`: {e}", path.display()))
            })?;
            Some(read_plan(&text, &bundle.source).map_err(CliError::InvalidArgs)?)
        }
        None => None,
    };
    let applying = approved.is_some();
    set.begin_run(approved);
    let set = Rc::new(RefCell::new(set));
    let started = Instant::now();
    {
        let set = set.clone();
        ahsare_lang::set_tool_host(Some(Box::new(move |name, args| {
            set.borrow_mut().call(name, args)
        })));
    }
    if set.borrow().limits.parallel > 1 {
        let set = set.clone();
        ahsare_lang::set_tool_lookahead(Some(Box::new(move |name, calls, after| {
            let after = after
                .as_ref()
                .map(|(first, firsts)| (*first, firsts.as_slice()));
            set.borrow_mut().announce(name, &calls, after);
        })));
    }
    ahsare_lang::set_file_access(!opts.sandbox);
    let run = ahsare_lang::run_source(&bundle.source);
    ahsare_lang::set_tool_host(None);
    ahsare_lang::set_tool_lookahead(None);
    ahsare_lang::set_file_access(true);
    let set = set.borrow();
    let result = finish(&bundle, &run, opts.show_return);
    if !set.planned.is_empty() {
        eprintln!(
            "planned, NOT carried out: {} change(s)\n{}",
            set.planned.len(),
            plan_lines(&set.planned, 20).trim_end()
        );
        match (&opts.plan_out, result.is_ok()) {
            (Some(out), true) => {
                let text = plan_json(&bundle.source, &set.planned).to_string();
                std::fs::write(out, text)?;
                eprintln!(
                    "the plan is in `{}`; carry it out with `--apply {}`",
                    out.display(),
                    out.display()
                );
            }
            (Some(_), false) => eprintln!("the run failed, so no plan was written"),
            (None, _) => eprintln!(
                "write the plan with `--plan <file>` and carry it out with `--apply <file>`, or run with `--writes allow`"
            ),
        }
    }
    if applying && result.is_ok() && set.unapplied() > 0 {
        eprintln!(
            "note: {} approved change(s) were not reached by this run",
            set.unapplied()
        );
    }
    eprintln!("tools: {}", set.summary(started.elapsed()));
    if let Some(path) = &opts.record {
        // A run that failed is recorded too: its answers are what a fixed script needs.
        let tape = set.recorded();
        tape.write(path).map_err(CliError::InvalidArgs)?;
        eprintln!(
            "recorded: {} call(s) in `{}`; `ahsare run --replay {} <file.ahs>` answers from it without the servers",
            tape.calls.len(),
            path.display(),
            path.display()
        );
    }
    result
}

fn unfit(problems: &[String]) -> String {
    let mut text = String::new();
    for p in problems {
        text.push_str(&format!("error: {p}\n"));
    }
    text.push_str("nothing ran: these calls do not fit the tools");
    text
}

/// Prints what a run printed and turns its error into the command's.
fn finish(bundle: &SourceBundle, run: &ahsare_lang::ProgramRun, show_return: bool) -> Result<()> {
    for log in &run.stdout {
        println!("{log}");
    }
    if let Some(text) = error_text(bundle, run) {
        return Err(CliError::Diagnostic(text));
    }
    if show_return && run.return_value != ahsare_lang::Value::Unit {
        println!(
            "Return value: {}",
            crate::commands::format_observable_value(&run.return_value)
        );
    }
    Ok(())
}

/// The gateway's side of a script: every `tool` call is one line out and one line back, and
/// the last line is the run's whole output.
fn run_piped(file_path: &str) -> Result<()> {
    let out = |v: J| {
        let mut stdout = std::io::stdout().lock();
        let _ = writeln!(stdout, "{v}");
        let _ = stdout.flush();
    };
    let bundle = match load(file_path, true) {
        Ok(b) => b,
        Err(e) => {
            out(json!({"done": true, "stdout": [], "error": e.to_string()}));
            return Ok(());
        }
    };
    ahsare_lang::set_tool_host(Some(Box::new(move |name, args| {
        let gone = || ToolError {
            message: "the host of this run went away".into(),
            fatal: true,
        };
        {
            let mut stdout = std::io::stdout().lock();
            writeln!(stdout, "{}", json!({"tool": name, "args": args})).map_err(|_| gone())?;
            stdout.flush().map_err(|_| gone())?;
        }
        let mut line = String::new();
        match std::io::stdin().lock().read_line(&mut line) {
            Ok(n) if n > 0 => {}
            _ => return Err(gone()),
        }
        let answer: J = serde_json::from_str(&line).map_err(|_| gone())?;
        if let Some(ok) = answer.get("ok").and_then(J::as_str) {
            return Ok(ok.to_string());
        }
        Err(ToolError {
            message: answer
                .get("err")
                .and_then(J::as_str)
                .unwrap_or("no answer")
                .to_string(),
            fatal: answer.get("fatal").and_then(J::as_bool).unwrap_or(true),
        })
    })));
    // The reads a loop is about to make go to the gateway as a line that needs no answer.
    ahsare_lang::set_tool_lookahead(Some(Box::new(move |name, calls, after| {
        let line = match after {
            Some((first, firsts)) => {
                json!({"ahead": name, "calls": calls, "after": first, "after_calls": firsts})
            }
            None => json!({"ahead": name, "calls": calls}),
        };
        let mut stdout = std::io::stdout().lock();
        let _ = writeln!(stdout, "{line}");
        let _ = stdout.flush();
    })));
    ahsare_lang::set_file_access(false);
    let run = ahsare_lang::run_source(&bundle.source);
    ahsare_lang::set_tool_host(None);
    ahsare_lang::set_tool_lookahead(None);
    out(json!({
        "done": true,
        "stdout": run.stdout,
        "error": error_text(&bundle, &run).unwrap_or_default(),
    }));
    Ok(())
}

fn config_path(given: Option<&str>) -> Result<PathBuf> {
    match given {
        Some(p) => Ok(PathBuf::from(p)),
        None => std::env::var_os("AHSARE_TOOLS")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .ok_or_else(|| {
                CliError::InvalidArgs(
                    "no tools file: give one (`ahsare tools <config.json>`) or set AHSARE_TOOLS"
                        .into(),
                )
            }),
    }
}

/// `ahsare tools [--guide] [<config.json>] [words...]`.
pub fn cmd_tools(args: &[String]) -> Result<()> {
    if args.iter().any(|a| a == "--guide") {
        print!("{TOOL_SCRIPT_GUIDE}{SHELL_GUIDE}");
        return Ok(());
    }
    let (config, words) = match args.first() {
        Some(first) if first.ends_with(".json") || Path::new(first).is_file() => {
            (config_path(Some(first))?, &args[1..])
        }
        _ => (config_path(None)?, args),
    };
    let mut set = ToolSet::load(&config).map_err(CliError::InvalidArgs)?;
    let text = set
        .listing(&words.join(" "))
        .map_err(CliError::InvalidArgs)?;
    print!("{text}");
    if !text.ends_with('\n') {
        println!();
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------
// The gateway.

struct Gateway {
    set: ToolSet,
    /// Plans of earlier runs by id: the code and the changes it planned.
    plans: BTreeMap<String, (String, Vec<Change>)>,
    runs: u64,
    /// The code of the last run. A run of other code is given the reads earlier runs made
    /// (docs/DESIGN_V17.md); the same code again asks the servers again.
    last_code: Option<blake3::Hash>,
}

fn text_result(text: String, is_error: bool) -> J {
    json!({"content": [{"type": "text", "text": text}], "isError": is_error})
}

fn cap(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_string();
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!(
        "{}\n… output cut at {max} bytes ({} more): print less, or filter and summarise in the script",
        &text[..end],
        text.len() - end
    )
}

impl Gateway {
    fn tools_list() -> J {
        json!({"tools": [
            {
                "name": "ahsare_tools",
                "description": "Lists the tools a script can call, one line each: `server.tool {arg: Type, optional?: Type}  # what it does`. Give `query` words to see the matching tools in full (argument notes, result). Call once before the first ahsare_run.",
                "inputSchema": {"type": "object", "properties": {
                    "query": {"type": "string", "description": "Words that must appear in a tool's name or description; empty lists every tool."}}},
                "annotations": {"readOnlyHint": true}
            },
            {
                "name": "ahsare_run",
                "description": "Runs an Ahsare script that calls the tools as functions, `tool(\"server.name\", {\"key\": value})`, and returns only what the script prints. Use it instead of many separate tool calls: loop, filter and add up in the script and print the answer. Tools that change something are only planned on the first run: the result lists them with a plan id; call again with the same code and `apply` to carry out exactly those changes. A script you changed does not ask again for what a run just read: fix it and run it again.",
                "inputSchema": {"type": "object", "required": ["code"], "properties": {
                    "code": {"type": "string", "description": "The script."},
                    "apply": {"type": "string", "description": "The plan id an earlier run of the same code returned."},
                    "fresh": {"type": "boolean", "description": "true: ask the servers for everything again, also for what an earlier run read in the last minutes."}}}
            }
        ]})
    }

    fn call(&mut self, name: &str, args: &J) -> J {
        match name {
            "ahsare_tools" => {
                let query = args.get("query").and_then(J::as_str).unwrap_or("");
                match self.set.listing(query) {
                    Ok(list) if query.trim().is_empty() => text_result(
                        format!("{TOOL_SCRIPT_GUIDE}\n## The tools\n\n{list}"),
                        false,
                    ),
                    Ok(list) => text_result(list, false),
                    Err(e) => text_result(e, true),
                }
            }
            "ahsare_run" => {
                let Some(code) = args.get("code").and_then(J::as_str) else {
                    return text_result("`code` is missing".into(), true);
                };
                let apply = args
                    .get("apply")
                    .and_then(J::as_str)
                    .filter(|a| !a.is_empty());
                let fresh = args.get("fresh").and_then(J::as_bool).unwrap_or(false);
                let (text, is_error) = self.run(code, apply, fresh);
                text_result(text, is_error)
            }
            other => text_result(format!("no tool `{other}` here"), true),
        }
    }

    fn run(&mut self, code: &str, apply: Option<&str>, fresh: bool) -> (String, bool) {
        if let Ok(sites) = ahsare_lang::tool_call_sites(code) {
            let problems = self.set.validate(&sites);
            if !problems.is_empty() {
                return (unfit(&problems), true);
            }
        }
        let approved = match apply {
            None => None,
            Some(id) => match self.plans.get(id) {
                Some((planned_code, changes)) if planned_code == code => Some(changes.clone()),
                Some(_) => {
                    return (
                        format!("plan `{id}` was made from other code; run this code without `apply` for a new plan"),
                        true,
                    )
                }
                None => {
                    return (
                        format!("there is no plan `{id}` (plans last as long as this server runs); run the code without `apply` for a new plan"),
                        true,
                    )
                }
            },
        };
        let applying = approved.is_some();
        let approved_len = approved.as_ref().map_or(0, Vec::len);
        self.set.begin_run(approved);
        // Reads of earlier runs are given to a run of other code: the script was reworked.
        // The same code again means "look again", and a run that carries out a plan must
        // see the servers as they are now.
        let code_hash = blake3::hash(code.as_bytes());
        self.set
            .reuse_reads(!fresh && !applying && self.last_code != Some(code_hash));
        self.last_code = Some(code_hash);
        self.runs += 1;
        let started = Instant::now();
        let outcome = self.run_child(code);
        let limit = self.set.limits.max_output_bytes;
        let (stdout, error) = match outcome {
            Ok(done) => done,
            Err(stop) => (String::new(), stop),
        };
        let failed = !error.is_empty();
        let mut text = cap(&stdout, limit);
        if failed {
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
            text.push_str(&cap(&error, 6000));
        }
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        if text.is_empty() {
            text.push_str("(the script printed nothing: `print(value)` what you need; a line that is only a `tool(..)` call prints nothing)\n");
        }
        if applying {
            text.push_str(&format!(
                "--- {} of {approved_len} approved change(s) made ---\n",
                self.set.applied
            ));
        } else if !self.set.planned.is_empty() {
            text.push_str(&format!(
                "--- planned, NOT carried out: {} change(s) ---\n{}",
                self.set.planned.len(),
                plan_lines(&self.set.planned, 20)
            ));
            if failed {
                text.push_str("The run failed, so there is no plan to apply.\n");
            } else {
                let body = plan_json(code, &self.set.planned).to_string();
                let id = format!("p{}", &blake3::hash(body.as_bytes()).to_hex()[..10]);
                self.plans
                    .insert(id.clone(), (code.to_string(), self.set.planned.clone()));
                text.push_str(&format!(
                    "To carry them out, call ahsare_run again with the same code and \"apply\": \"{id}\".\n"
                ));
            }
        }
        text.push_str(&format!("[{}]", self.set.summary(started.elapsed())));
        (text, failed)
    }

    /// Runs `code` in a process of its own and answers its tool calls. `Ok`: what it printed
    /// and its error text (empty when it ended well). `Err`: why it was stopped.
    fn run_child(&mut self, code: &str) -> std::result::Result<(String, String), String> {
        let dir =
            std::env::temp_dir().join(format!("ahsare-run-{}-{}", std::process::id(), self.runs));
        std::fs::create_dir_all(&dir).map_err(|e| format!("cannot make a work directory: {e}"))?;
        let script = dir.join("script.ahs");
        let cleanup = |dir: &Path| {
            let _ = std::fs::remove_dir_all(dir);
        };
        if let Err(e) = std::fs::write(&script, code) {
            cleanup(&dir);
            return Err(format!("cannot write the script: {e}"));
        }
        let exe = std::env::current_exe().map_err(|e| format!("cannot find this program: {e}"))?;
        let mut cmd = Command::new(exe);
        // The script is named by its bare name, so an error report shows `script.ahs:3` and
        // not where this machine keeps its temporary files.
        cmd.args([
            "run",
            "--no-return-value",
            "--tool-pipe",
            "--sandbox",
            "script.ahs",
        ])
        .current_dir(&dir)
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
        // Windows needs this one to start any process.
        if let Some(root) = std::env::var_os("SystemRoot") {
            cmd.env("SystemRoot", root);
        }
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                cleanup(&dir);
                return Err(format!("cannot start the run: {e}"));
            }
        };
        let mut stdin = child.stdin.take().expect("piped stdin");
        let stdout = child.stdout.take().expect("piped stdout");
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        let budget = self.set.limits.run_timeout;
        let deadline = Instant::now() + budget;
        let result = loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let line = match rx.recv_timeout(left) {
                Ok(line) => line,
                Err(RecvTimeoutError::Timeout) => {
                    break Err(format!(
                        "error: the script was stopped after {} s (`ahsare.run_timeout_s` in the tools file); what it had printed is lost",
                        budget.as_secs()
                    ))
                }
                Err(RecvTimeoutError::Disconnected) => {
                    break Err(
                        "error: the run ended without a result (out of memory, or a crash)".into(),
                    )
                }
            };
            let Ok(msg) = serde_json::from_str::<J>(&line) else {
                continue;
            };
            if msg.get("done").is_some() {
                let printed = msg
                    .get("stdout")
                    .and_then(J::as_array)
                    .map(|lines| {
                        lines
                            .iter()
                            .filter_map(J::as_str)
                            .collect::<Vec<_>>()
                            .join("\n")
                    })
                    .unwrap_or_default();
                let error = msg
                    .get("error")
                    .and_then(J::as_str)
                    .unwrap_or("")
                    .to_string();
                break Ok((printed, error));
            }
            if let (Some(name), Some(calls)) = (
                msg.get("ahead").and_then(J::as_str),
                msg.get("calls").and_then(J::as_array),
            ) {
                let texts = |list: &[J]| -> Vec<String> {
                    list.iter()
                        .filter_map(J::as_str)
                        .map(str::to_string)
                        .collect()
                };
                let calls = texts(calls);
                let firsts = msg
                    .get("after_calls")
                    .and_then(J::as_array)
                    .map(|l| texts(l));
                let after = match (msg.get("after").and_then(J::as_str), &firsts) {
                    (Some(first), Some(firsts)) => Some((first, firsts.as_slice())),
                    _ => None,
                };
                self.set.announce(name, &calls, after);
                continue;
            }
            let (Some(name), Some(args)) = (
                msg.get("tool").and_then(J::as_str),
                msg.get("args").and_then(J::as_str),
            ) else {
                continue;
            };
            let answer = match self.set.call(name, args) {
                Ok(json_text) => json!({ "ok": json_text }),
                Err(e) => json!({"err": e.message, "fatal": e.fatal}),
            };
            if writeln!(stdin, "{answer}")
                .and_then(|()| stdin.flush())
                .is_err()
            {
                break Err("error: the run ended without a result".into());
            }
        };
        let _ = child.kill();
        let _ = child.wait();
        cleanup(&dir);
        result
    }

    fn handle(&mut self, line: &str) -> Option<String> {
        let reply = |id: &J, result: J| {
            Some(json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string())
        };
        let fail = |id: &J, code: i64, message: &str| {
            Some(
                json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
                    .to_string(),
            )
        };
        let Ok(msg) = serde_json::from_str::<J>(line) else {
            return fail(&J::Null, -32700, "Parse error");
        };
        let method = msg.get("method").and_then(J::as_str)?;
        // A message without an id is a notification: nothing is answered.
        let id = msg.get("id")?;
        let params = msg.get("params").cloned().unwrap_or(J::Null);
        match method {
            "initialize" => {
                let version = params
                    .get("protocolVersion")
                    .and_then(J::as_str)
                    .unwrap_or("2025-06-18");
                reply(
                    id,
                    json!({
                        "protocolVersion": version,
                        "capabilities": {"tools": {}},
                        "serverInfo": {"name": "ahsare-tools", "version": env!("CARGO_PKG_VERSION")},
                        "instructions": format!(
                            "The tools of {} are reached through scripts: call ahsare_tools once to see them and how a script is written, then ahsare_run.",
                            self.set.server_names().join(", ")
                        ),
                    }),
                )
            }
            "ping" => reply(id, json!({})),
            "tools/list" => reply(id, Self::tools_list()),
            "tools/call" => {
                let Some(name) = params.get("name").and_then(J::as_str) else {
                    return fail(id, -32602, "missing tool name");
                };
                let args = params.get("arguments").cloned().unwrap_or(json!({}));
                let result = self.call(name, &args);
                reply(id, result)
            }
            _ => fail(id, -32601, "Method not found"),
        }
    }
}

/// `ahsare mcp --tools <config.json>`: serves the gateway on stdin and stdout.
pub fn cmd_gateway(config: Option<&str>) -> Result<()> {
    let config = config_path(config)?;
    let set = ToolSet::load(&config).map_err(CliError::InvalidArgs)?;
    let mut gateway = Gateway {
        set,
        plans: BTreeMap::new(),
        runs: 0,
        last_code: None,
    };
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        if let Some(answer) = gateway.handle(&line) {
            writeln!(stdout, "{answer}")?;
            stdout.flush()?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_output_is_cut_on_a_character_boundary() {
        assert_eq!(cap("short", 10), "short");
        let cut = cap("ağaç ağaç ağaç", 2);
        assert!(cut.starts_with("a\n… output cut at 2 bytes"), "{cut}");
    }
}
