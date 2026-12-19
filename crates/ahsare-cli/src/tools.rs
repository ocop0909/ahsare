//! Tool scripts, the host side (docs/DESIGN_V13.md).
//!
//! A program calls a tool as `tool("server.name", {"key": value})`. This file is what answers:
//! it reads a tools file (the `mcpServers` layout MCP clients already use), starts the servers
//! a program names (MCP over stdio), checks every written-out call against the tools' own
//! descriptions before the program starts, and carries the calls out under a policy:
//!
//! * a limit on the number of calls and on the time and size of each;
//! * `reads` and changes: a tool is a read when its server says so (`readOnlyHint`) or the
//!   tools file lists it; every other tool changes something;
//! * what happens to a change: carried out (`allow`), refused (`deny`), or, by default,
//!   written down and not carried out (`plan`). A later run with the written plan (`--apply`)
//!   carries out exactly those changes, in that order, and stops at the first that differs.
//! * reads ahead (docs/DESIGN_V16.md): the program says which reads a loop is about to make,
//!   and a few of them are asked for at a time. An answer waits under the tool's name and
//!   the exact arguments and goes to the one call that has both, so the program sees what it
//!   would have seen one call after another; a change that is carried out throws away every
//!   answer that waits.
//! * tapes (docs/DESIGN_V17.md): a run's calls and answers can be recorded, and a later run
//!   can take its answers from the tape (see `tape.rs`). In the gateway the reads of an
//!   earlier run are kept for a short while and given to a run of other code.

use crate::tape::{Replay, Tape, TapeCall};
use ahsare_lang::{ArgKind, ToolCallSite, ToolError};
use serde_json::{json, Map, Value as J};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

/// What happens to a call of a tool that changes something.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Writes {
    /// It is carried out.
    Allow,
    /// It is written down and answers `()`; nothing leaves.
    Plan,
    /// It stops the run.
    Deny,
}

impl Writes {
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "allow" => Some(Self::Allow),
            "plan" => Some(Self::Plan),
            "deny" => Some(Self::Deny),
            _ => None,
        }
    }
}

/// The limits of one run.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Tool calls of one run.
    pub max_calls: usize,
    /// How long one call may take (and a server's start).
    pub call_timeout: Duration,
    /// The size of one result.
    pub max_result_bytes: usize,
    /// `ahsare_run`: how long one script may run.
    pub run_timeout: Duration,
    /// `ahsare_run`: how much of a script's output goes back.
    pub max_output_bytes: usize,
    /// How many reads may be on their way to the servers at once (1: one after another).
    pub parallel: usize,
    /// `ahsare_run`: how long the answer to a read is given to later runs of other code.
    pub reuse_reads: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_calls: 500,
            call_timeout: Duration::from_secs(60),
            max_result_bytes: 8 << 20,
            run_timeout: Duration::from_secs(120),
            max_output_bytes: 20_000,
            parallel: 8,
            reuse_reads: Duration::from_secs(120),
        }
    }
}

struct ServerCfg {
    command: String,
    args: Vec<String>,
    env: BTreeMap<String, String>,
    cwd: PathBuf,
    /// Patterns of the tools a program may call (`*` stands for any run of characters).
    allow: Vec<String>,
    /// Patterns of tools that only read, beside those the server marks so.
    reads: Vec<String>,
    /// Patterns of tools that change something even though the server marks them as reads.
    changes: Vec<String>,
    /// This server's own limit on reads at once, when it is lower than the run's.
    parallel: Option<usize>,
}

/// One tool of a started server.
#[derive(Clone, Debug)]
pub struct Tool {
    pub server: String,
    pub name: String,
    pub description: String,
    pub schema: J,
    pub output: Option<J>,
    pub read_only: bool,
}

impl Tool {
    pub fn full_name(&self) -> String {
        format!("{}.{}", self.server, self.name)
    }
}

struct Client {
    child: Child,
    stdin: ChildStdin,
    rx: Receiver<String>,
    next_id: u64,
    /// Requests sent ahead whose answers are still wanted.
    wanted: HashSet<u64>,
    /// Their answers that came while another request was waited for.
    early: HashMap<u64, Result<J, String>>,
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// One change a plan run wrote down, or an apply run may make.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub tool: String,
    pub args: J,
}

/// The servers of a tools file and the state of one run against them.
pub struct ToolSet {
    servers: BTreeMap<String, ServerCfg>,
    clients: BTreeMap<String, Client>,
    tools: BTreeMap<String, Vec<Tool>>,
    pub limits: Limits,
    pub writes: Writes,
    calls: usize,
    calls_by_server: BTreeMap<String, usize>,
    /// The changes a plan run wrote down.
    pub planned: Vec<Change>,
    /// Apply run: the approved changes, and how many of them were made.
    approved: Option<Vec<Change>>,
    pub applied: usize,
    /// Changes carried out in this run.
    pub changed: usize,
    /// The reads a program announced, by the tool's full name.
    ahead: BTreeMap<String, Batch>,
    ahead_seq: u64,
    /// The most reads that were on their way at once in this run.
    peak: usize,
    /// Reads that were asked for ahead and that no call took.
    unused: usize,
    /// The arguments of the last read of each tool that no loop announced.
    last_read: HashMap<String, J>,
    /// Reads that follow from the answer of an announced read, by that read's tool and
    /// arguments: sent as soon as the answer is in.
    followers: HashMap<(String, String), Vec<Follow>>,
    /// Tools whose announced reads a change cut short in this run: their loop changes
    /// something on every pass, so reading ahead in it only wastes reads.
    cut_short: HashSet<String>,
    /// No servers: the tools and every answer come from a tape.
    offline: bool,
    /// The tape this run takes answers from.
    replay: Option<Replay>,
    /// A change went to a server in this run, so what the tape holds was read before it.
    tape_stale: bool,
    /// The calls of this run with their answers, when the run is recorded.
    record: Option<Vec<TapeCall>>,
    /// Calls of this run that the tape answered.
    pub replayed: usize,
    /// Calls of this run that went to a server.
    pub sent: usize,
    /// The answers to the reads of earlier runs, by the tool's full name and its arguments.
    memo: HashMap<(String, String), Kept>,
    memo_bytes: usize,
    /// Whether this run takes answers from `memo`.
    reuse: bool,
    run_no: u64,
    /// Reads of this run that an earlier run's answer was given to, and the age of the
    /// oldest of those answers.
    pub reused: usize,
    reused_age: Duration,
}

/// The answer to a read, kept for later runs.
struct Kept {
    text: String,
    at: Instant,
    run: u64,
}

/// Most bytes of answers kept for later runs; past it everything kept is dropped.
const MAX_KEPT_BYTES: usize = 64 << 20;

/// One read that follows from another read's answer: its tool and its arguments, in which a
/// value of the answer is written `{"$answer": [keys]}`.
struct Follow {
    tool: Tool,
    template: J,
}

/// One announced read that is not sent yet.
struct Guess {
    /// The arguments as canonical JSON text: what a call is matched by.
    key: String,
    args: J,
}

/// One announced read that is on its way, or answered and not taken yet.
struct Flying {
    id: u64,
    seq: u64,
    deadline: Instant,
}

/// The reads one loop announced for one tool.
struct Batch {
    tool: Tool,
    queue: VecDeque<Guess>,
    flying: HashMap<String, Flying>,
    /// The run's call count when the program last made one of these reads.
    touched: usize,
    /// Most of these reads on their way at once. A loop's announced reads start at the
    /// whole window; pages that were only guessed from two calls start at one and double
    /// each time a guess is taken.
    cap: usize,
    /// Whether these reads follow from answers: they are sent in the order the answers
    /// come in, so one that was sent earlier is not one the loop has passed.
    follows: bool,
}

fn glob(pattern: &str, text: &str) -> bool {
    // `*` matches any run of characters; everything else matches itself.
    let (p, t): (Vec<char>, Vec<char>) = (pattern.chars().collect(), text.chars().collect());
    let (mut pi, mut ti, mut star, mut mark) = (0usize, 0usize, None, 0usize);
    while ti < t.len() {
        if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if pi < p.len() && p[pi] == t[ti] {
            pi += 1;
            ti += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|c| *c == '*')
}

fn str_list(v: Option<&J>, what: &str) -> Result<Vec<String>, String> {
    match v {
        None | Some(J::Null) => Ok(Vec::new()),
        Some(J::Array(items)) => items
            .iter()
            .map(|i| {
                i.as_str()
                    .map(str::to_string)
                    .ok_or_else(|| format!("{what} must be a list of texts"))
            })
            .collect(),
        Some(_) => Err(format!("{what} must be a list of texts")),
    }
}

fn pos_int(v: Option<&J>, what: &str) -> Result<Option<u64>, String> {
    match v {
        None | Some(J::Null) => Ok(None),
        Some(n) => match n.as_u64() {
            Some(n) if n > 0 => Ok(Some(n)),
            _ => Err(format!("{what} must be a whole number above 0")),
        },
    }
}

impl ToolSet {
    /// Reads a tools file. Nothing is started.
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("cannot read the tools file `{}`: {e}", path.display()))?;
        let dir = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        Self::from_text(&text, &dir).map_err(|e| format!("tools file `{}`: {e}", path.display()))
    }

    /// The tools file `text`; a server's relative `cwd` (and by default its working
    /// directory) is taken from `dir`.
    pub fn from_text(text: &str, dir: &Path) -> Result<Self, String> {
        let root: J = serde_json::from_str(text).map_err(|e| format!("not JSON: {e}"))?;
        let Some(list) = root.get("mcpServers").and_then(J::as_object) else {
            return Err("it needs an object `mcpServers` (the layout MCP clients use)".into());
        };
        let mut servers = BTreeMap::new();
        for (name, cfg) in list {
            if name.is_empty() || name.contains('.') || name.contains(char::is_whitespace) {
                return Err(format!(
                    "server name `{name}`: a name has no dot and no space (a tool is called `server.tool`)"
                ));
            }
            if cfg.get("url").is_some()
                || cfg
                    .get("type")
                    .and_then(J::as_str)
                    .is_some_and(|t| t != "stdio")
            {
                return Err(format!(
                    "server `{name}`: only servers started by a command (stdio) are supported"
                ));
            }
            let Some(command) = cfg.get("command").and_then(J::as_str) else {
                return Err(format!("server `{name}` needs a `command`"));
            };
            let args = str_list(cfg.get("args"), &format!("server `{name}`: `args`"))?;
            let mut env = BTreeMap::new();
            if let Some(e) = cfg.get("env").and_then(J::as_object) {
                for (k, v) in e {
                    let Some(v) = v.as_str() else {
                        return Err(format!("server `{name}`: `env.{k}` must be text"));
                    };
                    env.insert(k.clone(), v.to_string());
                }
            }
            let cwd = match cfg.get("cwd").and_then(J::as_str) {
                Some(c) => dir.join(c),
                None => dir.to_path_buf(),
            };
            let own = cfg.get("ahsare");
            let field = |key: &str| own.and_then(|o| o.get(key));
            let mut allow = str_list(field("allow"), &format!("server `{name}`: `ahsare.allow`"))?;
            if allow.is_empty() {
                allow.push("*".into());
            }
            servers.insert(
                name.clone(),
                ServerCfg {
                    command: command.to_string(),
                    args,
                    env,
                    cwd,
                    allow,
                    reads: str_list(field("reads"), &format!("server `{name}`: `ahsare.reads`"))?,
                    changes: str_list(
                        field("changes"),
                        &format!("server `{name}`: `ahsare.changes`"),
                    )?,
                    parallel: pos_int(
                        field("parallel"),
                        &format!("server `{name}`: `ahsare.parallel`"),
                    )?
                    .map(|n| n as usize),
                },
            );
        }
        let mut limits = Limits::default();
        let mut writes = Writes::Plan;
        if let Some(own) = root.get("ahsare") {
            if let Some(n) = pos_int(own.get("max_calls"), "`ahsare.max_calls`")? {
                limits.max_calls = n as usize;
            }
            if let Some(n) = pos_int(own.get("call_timeout_s"), "`ahsare.call_timeout_s`")? {
                limits.call_timeout = Duration::from_secs(n);
            }
            if let Some(n) = pos_int(own.get("run_timeout_s"), "`ahsare.run_timeout_s`")? {
                limits.run_timeout = Duration::from_secs(n);
            }
            if let Some(n) = pos_int(own.get("max_output_bytes"), "`ahsare.max_output_bytes`")? {
                limits.max_output_bytes = n as usize;
            }
            if let Some(n) = pos_int(own.get("parallel"), "`ahsare.parallel`")? {
                limits.parallel = n as usize;
            }
            match own.get("reuse_reads_s") {
                None | Some(J::Null) => {}
                Some(n) => match n.as_u64() {
                    Some(n) => limits.reuse_reads = Duration::from_secs(n),
                    None => {
                        return Err(
                            "`ahsare.reuse_reads_s` must be a whole number (0 switches it off)"
                                .into(),
                        )
                    }
                },
            }
            if let Some(w) = own.get("writes") {
                writes = w
                    .as_str()
                    .and_then(Writes::parse)
                    .ok_or("`ahsare.writes` is \"plan\", \"allow\" or \"deny\"")?;
            }
        }
        // `AHSARE_TOOLS_PARALLEL=1` asks one after another, whatever the tools file says.
        if let Some(n) = std::env::var("AHSARE_TOOLS_PARALLEL")
            .ok()
            .and_then(|v| v.trim().parse::<usize>().ok())
            .filter(|n| *n > 0)
        {
            limits.parallel = n;
        }
        limits.parallel = limits.parallel.min(MAX_PARALLEL);
        Ok(Self {
            servers,
            clients: BTreeMap::new(),
            tools: BTreeMap::new(),
            limits,
            writes,
            calls: 0,
            calls_by_server: BTreeMap::new(),
            planned: Vec::new(),
            approved: None,
            applied: 0,
            changed: 0,
            ahead: BTreeMap::new(),
            ahead_seq: 0,
            peak: 0,
            unused: 0,
            last_read: HashMap::new(),
            followers: HashMap::new(),
            cut_short: HashSet::new(),
            offline: false,
            replay: None,
            tape_stale: false,
            record: None,
            replayed: 0,
            sent: 0,
            memo: HashMap::new(),
            memo_bytes: 0,
            reuse: false,
            run_no: 0,
            reused: 0,
            reused_age: Duration::ZERO,
        })
    }

    /// A tool set without servers: the tools are the ones `tape` holds, and every call is
    /// answered from it (after [`ToolSet::replay_from`]).
    pub fn offline(tape: &Tape) -> Self {
        let mut set = Self::from_text(r#"{"mcpServers": {}}"#, Path::new("."))
            .expect("an empty tools file is valid");
        for tool in &tape.tools {
            set.tools
                .entry(tool.server.clone())
                .or_default()
                .push(tool.clone());
        }
        set.offline = true;
        set.limits.parallel = 1;
        if let Some(writes) = tape.writes {
            set.writes = writes;
        }
        set
    }

    /// This run takes its answers from `tape` (named `name` in messages). With servers,
    /// only reads are taken from it, and only until the run changes something.
    pub fn replay_from(&mut self, tape: &Tape, name: String) {
        self.replay = Some(Replay::new(tape, name));
    }

    /// This run's calls and answers are kept for [`ToolSet::recorded`].
    pub fn record(&mut self) {
        self.record = Some(Vec::new());
    }

    /// The tape of a recorded run: its calls, and the tools of the servers it started.
    pub fn recorded(&self) -> Tape {
        Tape {
            tools: self.tools.values().flatten().cloned().collect(),
            calls: self.record.clone().unwrap_or_default(),
            writes: Some(if self.approved.is_some() {
                Writes::Allow
            } else {
                self.writes
            }),
        }
    }

    /// Whether this run is given the answers earlier runs got for the same reads
    /// (`ahsare.reuse_reads_s` long). Asked for after [`ToolSet::begin_run`].
    pub fn reuse_reads(&mut self, on: bool) {
        self.reuse = on && !self.limits.reuse_reads.is_zero();
    }

    /// An earlier run's answer to this read, when this run takes such answers and it is
    /// young enough.
    fn kept(&self, full: &str, key: &str) -> Option<&Kept> {
        if !self.reuse {
            return None;
        }
        self.memo
            .get(&(full.to_string(), key.to_string()))
            .filter(|k| k.run != self.run_no && k.at.elapsed() <= self.limits.reuse_reads)
    }

    /// Whether a read is answered without a server: by the tape, or by an earlier run.
    fn answered_here(&self, full: &str, key: &str) -> bool {
        let taped = !self.tape_stale && self.replay.as_ref().is_some_and(|r| r.has(full, key));
        taped || self.kept(full, key).is_some()
    }

    pub fn server_names(&self) -> Vec<String> {
        if self.offline {
            return self.tools.keys().cloned().collect();
        }
        self.servers.keys().cloned().collect()
    }

    /// Starts a new run against the same servers: the counters and the plan start empty.
    pub fn begin_run(&mut self, approved: Option<Vec<Change>>) {
        self.calls = 0;
        self.calls_by_server.clear();
        self.planned.clear();
        self.approved = approved;
        self.applied = 0;
        self.changed = 0;
        self.forget_ahead();
        self.peak = 0;
        self.unused = 0;
        self.last_read.clear();
        self.cut_short.clear();
        self.tape_stale = false;
        self.replayed = 0;
        self.sent = 0;
        self.reuse = false;
        self.run_no += 1;
        self.reused = 0;
        self.reused_age = Duration::ZERO;
        if let Some(record) = &mut self.record {
            record.clear();
        }
        let ttl = self.limits.reuse_reads;
        self.memo.retain(|_, k| k.at.elapsed() <= ttl);
        self.memo_bytes = self.memo.values().map(|k| k.text.len()).sum();
    }

    /// How many approved changes an apply run has not made.
    pub fn unapplied(&self) -> usize {
        self.approved.as_ref().map_or(0, |a| a.len() - self.applied)
    }

    /// Starts `server` if it is not running and reads its tools.
    fn ensure(&mut self, server: &str) -> Result<(), String> {
        if self.tools.contains_key(server) {
            return Ok(());
        }
        if self.offline {
            return Err(format!("the tape has no server `{server}`"));
        }
        let cfg = self
            .servers
            .get(server)
            .ok_or_else(|| format!("no server `{server}` in the tools file"))?;
        let mut cmd = Command::new(&cfg.command);
        cmd.args(&cfg.args)
            .envs(&cfg.env)
            .current_dir(&cfg.cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        if std::env::var_os("AHSARE_TOOLS_DEBUG").is_some_and(|v| !v.is_empty() && v != "0") {
            cmd.stderr(Stdio::inherit());
        } else {
            cmd.stderr(Stdio::null());
        }
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("server `{server}`: cannot start `{}`: {e}", cfg.command))?;
        let stdin = child.stdin.take().expect("piped stdin");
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
        let mut client = Client {
            child,
            stdin,
            rx,
            next_id: 1,
            wanted: HashSet::new(),
            early: HashMap::new(),
        };
        let timeout = self.limits.call_timeout;
        let hello = json!({
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": {"name": "ahsare", "version": env!("CARGO_PKG_VERSION")}
        });
        client
            .request("initialize", hello, timeout)
            .map_err(|e| format!("server `{server}` did not start: {e}"))?;
        client
            .notify("notifications/initialized")
            .map_err(|e| format!("server `{server}`: {e}"))?;
        let mut found = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let params = match &cursor {
                Some(c) => json!({ "cursor": c }),
                None => json!({}),
            };
            let page = client
                .request("tools/list", params, timeout)
                .map_err(|e| format!("server `{server}`: listing its tools failed: {e}"))?;
            for t in page
                .get("tools")
                .and_then(J::as_array)
                .into_iter()
                .flatten()
            {
                let Some(name) = t.get("name").and_then(J::as_str) else {
                    continue;
                };
                if !cfg.allow.iter().any(|p| glob(p, name)) {
                    continue;
                }
                let hinted = t
                    .get("annotations")
                    .and_then(|a| a.get("readOnlyHint"))
                    .and_then(J::as_bool)
                    .unwrap_or(false);
                let read_only = (hinted || cfg.reads.iter().any(|p| glob(p, name)))
                    && !cfg.changes.iter().any(|p| glob(p, name));
                found.push(Tool {
                    server: server.to_string(),
                    name: name.to_string(),
                    description: t
                        .get("description")
                        .and_then(J::as_str)
                        .unwrap_or("")
                        .to_string(),
                    schema: t.get("inputSchema").cloned().unwrap_or(json!({})),
                    output: t.get("outputSchema").cloned().filter(|o| !o.is_null()),
                    read_only,
                });
            }
            cursor = page
                .get("nextCursor")
                .and_then(J::as_str)
                .filter(|c| !c.is_empty())
                .map(str::to_string);
            if cursor.is_none() || found.len() > 10_000 {
                break;
            }
        }
        found.sort_by(|a, b| a.name.cmp(&b.name));
        self.clients.insert(server.to_string(), client);
        self.tools.insert(server.to_string(), found);
        Ok(())
    }

    /// Every tool of every server (starts them all).
    pub fn all_tools(&mut self) -> Result<Vec<Tool>, String> {
        for name in self.server_names() {
            self.ensure(&name)?;
        }
        Ok(self.tools.values().flatten().cloned().collect())
    }

    /// The tool a program means by `name`: `server.tool`, or a bare tool name that only one
    /// server has. The error is the sentence a model reads.
    fn resolve(&mut self, name: &str) -> Result<Tool, String> {
        if let Some((server, tool)) = name.split_once('.') {
            if self.servers.contains_key(server) || self.tools.contains_key(server) {
                self.ensure(server)?;
                if let Some(t) = self.tools[server].iter().find(|t| t.name == tool) {
                    return Ok(t.clone());
                }
                return Err(self.unknown(name));
            }
        }
        let all = self.all_tools()?;
        let mut same: Vec<&Tool> = all.iter().filter(|t| t.name == name).collect();
        match same.len() {
            1 => Ok(same.remove(0).clone()),
            0 => Err(self.unknown(name)),
            _ => Err(format!(
                "`{name}` is a tool of {} servers; write {}",
                same.len(),
                same.iter()
                    .map(|t| format!("`{}`", t.full_name()))
                    .collect::<Vec<_>>()
                    .join(" or ")
            )),
        }
    }

    fn unknown(&mut self, name: &str) -> String {
        let all = self.all_tools().unwrap_or_default();
        let bare = name.rsplit('.').next().unwrap_or(name);
        let mut scored: Vec<(usize, &Tool)> = all
            .iter()
            .map(|t| {
                let d = distance(&t.full_name(), name).min(distance(&t.name, bare));
                (d, t)
            })
            .collect();
        scored.sort_by_key(|(d, t)| (*d, t.full_name()));
        let close: Vec<String> = scored
            .iter()
            .take_while(|(d, _)| *d <= 3.max(bare.chars().count() / 3))
            .take(3)
            .map(|(_, t)| format!("`{}`", signature(t)))
            .collect();
        if close.is_empty() {
            format!(
                "there is no tool `{name}`; `ahsare tools` lists the {} there are",
                all.len()
            )
        } else {
            format!("there is no tool `{name}`; closest: {}", close.join(", "))
        }
    }

    /// Compares the written-out calls of a program with the tools, before anything runs.
    /// Each answer is one sentence with its line.
    pub fn validate(&mut self, sites: &[ToolCallSite]) -> Vec<String> {
        let mut out = Vec::new();
        for site in sites {
            let Some(name) = &site.name else { continue };
            let tool = match self.resolve(name) {
                Ok(t) => t,
                Err(e) => {
                    out.push(format!("line {}: {e}", site.line));
                    continue;
                }
            };
            let Some(args) = &site.args else { continue };
            for problem in arg_problems(&tool, args) {
                out.push(format!("line {}: {problem}", site.line));
            }
        }
        out
    }

    /// Carries out one call of a running program.
    pub fn call(&mut self, name: &str, args_json: &str) -> Result<String, ToolError> {
        let mut asked = None;
        let answer = self.call_inner(name, args_json, &mut asked);
        if let (Some(record), Some((tool, args))) = (&mut self.record, asked) {
            // What a tool answered goes on the tape; what stopped the run does not.
            let answer = match &answer {
                Ok(text) => serde_json::from_str::<J>(text).ok().map(Ok),
                Err(e) if !e.fatal => Some(Err(e.message.clone())),
                Err(_) => None,
            };
            if let Some(answer) = answer {
                record.push(TapeCall { tool, args, answer });
            }
        }
        answer
    }

    /// [`ToolSet::call`]; `asked` is set to the tool and its arguments once the call is one a
    /// tool answers (a server, the tape or an earlier run), as opposed to one this host
    /// turned down or only planned.
    fn call_inner(
        &mut self,
        name: &str,
        args_json: &str,
        asked: &mut Option<(String, J)>,
    ) -> Result<String, ToolError> {
        let fatal = |message: String| ToolError {
            message,
            fatal: true,
        };
        let soft = |message: String| ToolError {
            message,
            fatal: false,
        };
        if self.calls >= self.limits.max_calls {
            return Err(fatal(format!(
                "the run made {} tool calls, which is its limit; ask a tool for more at a time, or raise `ahsare.max_calls` in the tools file",
                self.calls
            )));
        }
        let tool = self.resolve(name).map_err(soft)?;
        let args: J = serde_json::from_str(args_json)
            .map_err(|e| soft(format!("its arguments are not JSON: {e}")))?;
        let given: Vec<(String, ArgKind)> = args
            .as_object()
            .map(|m| {
                m.iter()
                    .map(|(k, v)| (k.clone(), kind_of_json(v)))
                    .collect()
            })
            .unwrap_or_default();
        if let Some(problem) = arg_problems(&tool, &given).into_iter().next() {
            return Err(soft(problem));
        }
        let full = tool.full_name();
        if !tool.read_only {
            if let Some(approved) = &self.approved {
                let next = approved.get(self.applied);
                let same = next.is_some_and(|c| c.tool == full && c.args == args);
                if !same {
                    return Err(fatal(match next {
                        Some(c) => format!(
                            "change {} of this run is `{full}` with {args}, but the approved plan has `{}` with {} there; nothing more was changed. Make a new plan",
                            self.applied + 1,
                            c.tool,
                            c.args
                        ),
                        None => format!(
                            "`{full}` with {args} is not in the approved plan, which has {} change(s); nothing more was changed. Make a new plan",
                            approved.len()
                        ),
                    }));
                }
                self.applied += 1;
            } else {
                match self.writes {
                    Writes::Allow => {}
                    Writes::Deny => {
                        return Err(fatal(format!(
                            "`{full}` changes something, and this run may only read"
                        )))
                    }
                    Writes::Plan => {
                        self.calls += 1;
                        self.planned.push(Change { tool: full, args });
                        return Ok("null".into());
                    }
                }
            }
        }
        let max = self.limits.max_result_bytes;
        let key = args.to_string();
        // Without servers every call is answered from the tape. With servers only reads
        // are, and only as long as this run has changed nothing: a change goes to its
        // server, and what the tape holds was read before it.
        if self.offline || (tool.read_only && !self.tape_stale) {
            if let Some(replay) = &mut self.replay {
                if let Some(answer) = replay.take(&full, &key) {
                    let answer = answer.clone();
                    self.calls += 1;
                    *self.calls_by_server.entry(tool.server.clone()).or_default() += 1;
                    self.replayed += 1;
                    *asked = Some((full, args));
                    return answer.map(|result| result.to_string()).map_err(soft);
                }
                if self.offline {
                    return Err(fatal(replay.missing(&full, &args)));
                }
            }
        }
        if self.offline {
            return Err(fatal(format!(
                "`{full}` cannot be asked: this run has no servers (give a tape with `--replay <file>` or a tools file with `--tools <config.json>`)"
            )));
        }
        if tool.read_only {
            if let Some(kept) = self.kept(&full, &key) {
                let (text, age) = (kept.text.clone(), kept.at.elapsed());
                self.calls += 1;
                *self.calls_by_server.entry(tool.server.clone()).or_default() += 1;
                self.reused += 1;
                self.reused_age = self.reused_age.max(age);
                *asked = Some((full, args));
                return Ok(text);
            }
        }
        self.calls += 1;
        *self.calls_by_server.entry(tool.server.clone()).or_default() += 1;
        if !self.clients.contains_key(&tool.server) {
            return Err(fatal(format!("server `{}` is not running", tool.server)));
        }
        if !tool.read_only {
            // What was read ahead was read before this change: none of it is given out.
            for (name, batch) in &self.ahead {
                if batch.cap == usize::MAX && !(batch.queue.is_empty() && batch.flying.is_empty()) {
                    self.cut_short.insert(name.clone());
                }
            }
            self.forget_ahead();
            // Neither is what the tape holds or what earlier runs read.
            self.tape_stale = true;
            self.memo.clear();
            self.memo_bytes = 0;
        }
        self.sent += 1;
        let answer = self.ask(&tool, &args);
        let result = match answer {
            Ok(r) => r,
            Err(RpcError::Remote(message)) => {
                *asked = Some((full, args));
                return Err(soft(message));
            }
            Err(RpcError::Gone(message)) => {
                // The server's state is unknown: it is stopped, and so is the run.
                self.forget_ahead();
                self.clients.remove(&tool.server);
                return Err(fatal(format!("`{full}`: {message}")));
            }
        };
        if !tool.read_only {
            self.changed += 1;
        }
        *asked = Some((full.clone(), args));
        let text = result_json(&result).map_err(soft)?;
        if text.len() > max {
            return Err(soft(format!(
                "its result is {} bytes, more than the {max} a call may return; ask for less (a filter, a page size)",
                text.len()
            )));
        }
        if tool.read_only && !self.limits.reuse_reads.is_zero() {
            if self.memo_bytes + text.len() > MAX_KEPT_BYTES {
                self.memo.clear();
                self.memo_bytes = 0;
            }
            if text.len() <= MAX_KEPT_BYTES {
                self.memo_bytes += text.len();
                let kept = Kept {
                    text: text.clone(),
                    at: Instant::now(),
                    run: self.run_no,
                };
                if let Some(old) = self.memo.insert((full, key), kept) {
                    self.memo_bytes -= old.text.len();
                }
            }
        }
        Ok(text)
    }

    /// How many reads of `tool` may be on their way at once.
    fn window(&self, tool: &Tool) -> usize {
        let own = self.servers.get(&tool.server).and_then(|s| s.parallel);
        own.map_or(self.limits.parallel, |n| n.min(self.limits.parallel))
    }

    /// A program says which reads a loop is about to make: `name` with each of `calls` (the
    /// text of a JSON object), in the loop's order. Nothing is sent before the program makes
    /// the first of them, and nothing here can fail a run.
    ///
    /// With `after`, the calls follow from the answers of another tool's calls (its name and
    /// its arguments, one for each call): each is kept until that answer is in.
    pub fn announce(&mut self, name: &str, calls: &[String], after: Option<(&str, &[String])>) {
        if self.limits.parallel <= 1 {
            return;
        }
        let Ok(tool) = self.resolve(name) else {
            return;
        };
        if !tool.read_only || self.window(&tool) <= 1 || self.cut_short.contains(&tool.full_name())
        {
            return;
        }
        if let Some((first, first_calls)) = after {
            self.announce_after(tool, calls, first, first_calls);
            return;
        }
        let full = tool.full_name();
        // A loop that starts again announces again: what is left of the last time is old.
        self.forget_batch(&full);
        let mut seen = HashSet::new();
        let mut queue = VecDeque::new();
        for text in calls.iter().take(MAX_ANNOUNCED) {
            let Ok(args) = serde_json::from_str::<J>(text) else {
                continue;
            };
            let Some(object) = args.as_object() else {
                continue;
            };
            let given: Vec<(String, ArgKind)> = object
                .iter()
                .map(|(k, v)| (k.clone(), kind_of_json(v)))
                .collect();
            if !arg_problems(&tool, &given).is_empty() {
                continue;
            }
            let key = args.to_string();
            // A read the tape or an earlier run answers is not asked for.
            if self.answered_here(&full, &key) {
                continue;
            }
            if seen.insert(key.clone()) {
                queue.push_back(Guess { key, args });
            }
        }
        if queue.is_empty() {
            return;
        }
        while self.ahead.len() >= MAX_BATCHES {
            let Some(oldest) = self.ahead.keys().next().cloned() else {
                break;
            };
            self.forget_batch(&oldest);
        }
        self.ahead.insert(
            full,
            Batch {
                tool,
                queue,
                flying: HashMap::new(),
                touched: self.calls,
                cap: usize::MAX,
                follows: false,
            },
        );
    }

    fn announce_after(
        &mut self,
        tool: Tool,
        calls: &[String],
        first: &str,
        first_calls: &[String],
    ) {
        let Ok(first) = self.resolve(first) else {
            return;
        };
        if !first.read_only || calls.len() != first_calls.len() {
            return;
        }
        let first = first.full_name();
        // A loop that starts again announces again.
        let full = tool.full_name();
        self.followers.retain(|(of, _), list| {
            *of != first || list.iter().all(|f| f.tool.full_name() != full)
        });
        for (text, first_text) in calls.iter().zip(first_calls).take(MAX_ANNOUNCED) {
            let (Ok(template), Ok(first_args)) = (
                serde_json::from_str::<J>(text),
                serde_json::from_str::<J>(first_text),
            ) else {
                continue;
            };
            let Some(object) = template.as_object() else {
                continue;
            };
            // What comes from the answer has no kind yet.
            let given: Vec<(String, ArgKind)> = object
                .iter()
                .map(|(k, v)| {
                    let kind = if v.get(ahsare_lang::ANSWER_KEY).is_some() {
                        ArgKind::Other
                    } else {
                        kind_of_json(v)
                    };
                    (k.clone(), kind)
                })
                .collect();
            if !arg_problems(&tool, &given).is_empty() {
                continue;
            }
            self.followers
                .entry((first.clone(), first_args.to_string()))
                .or_default()
                .push(Follow {
                    tool: tool.clone(),
                    template,
                });
        }
    }

    /// Sends the reads that follow from answers that are in and not taken yet.
    fn send_followers(&mut self) {
        if self.followers.is_empty() {
            return;
        }
        for client in self.clients.values_mut() {
            client.poll();
        }
        // The answers that are in, oldest request first.
        let mut ready: Vec<(u64, String, String, J)> = Vec::new();
        for (full, batch) in &self.ahead {
            let Some(client) = self.clients.get(&batch.tool.server) else {
                continue;
            };
            for (key, flying) in &batch.flying {
                if !self.followers.contains_key(&(full.clone(), key.clone())) {
                    continue;
                }
                if let Some(Ok(result)) = client.early.get(&flying.id) {
                    ready.push((flying.seq, full.clone(), key.clone(), result.clone()));
                }
            }
        }
        ready.sort_by_key(|r| r.0);
        let timeout = self.limits.call_timeout;
        for (_, full, key, result) in ready {
            let Some(follows) = self.followers.remove(&(full, key)) else {
                continue;
            };
            let Some(answer) = result_json(&result)
                .ok()
                .and_then(|text| serde_json::from_str::<J>(&text).ok())
            else {
                continue;
            };
            for follow in follows {
                let Some(args) = fill(&follow.template, &answer) else {
                    continue;
                };
                let window = self.window(&follow.tool);
                let in_flight: usize = self.ahead.values().map(|b| b.flying.len()).sum();
                let room = self.limits.max_calls.saturating_sub(self.calls) > in_flight;
                let name = follow.tool.full_name();
                let key = args.to_string();
                let calls = self.calls;
                let batch = self.ahead.entry(name).or_insert_with(|| Batch {
                    tool: follow.tool.clone(),
                    queue: VecDeque::new(),
                    flying: HashMap::new(),
                    touched: calls,
                    cap: usize::MAX,
                    follows: true,
                });
                if batch.flying.contains_key(&key) || batch.queue.iter().any(|g| g.key == key) {
                    continue;
                }
                let Some(client) = self.clients.get_mut(&follow.tool.server) else {
                    continue;
                };
                if !room || client.wanted.len() + 1 >= window {
                    // No room now: it goes out when the loop takes one of its kind.
                    batch.queue.push_back(Guess { key, args });
                    continue;
                }
                let params = json!({ "name": follow.tool.name, "arguments": args });
                let Ok(id) = client.post("tools/call", params) else {
                    continue;
                };
                client.wanted.insert(id);
                self.ahead_seq += 1;
                batch.flying.insert(
                    key,
                    Flying {
                        id,
                        seq: self.ahead_seq,
                        deadline: Instant::now() + timeout,
                    },
                );
            }
        }
    }

    /// Gives up the announced reads of one tool: answers that wait are thrown away.
    fn forget_batch(&mut self, full: &str) {
        let Some(batch) = self.ahead.remove(full) else {
            return;
        };
        self.unused += batch.flying.len();
        if let Some(client) = self.clients.get_mut(&batch.tool.server) {
            for flying in batch.flying.values() {
                client.wanted.remove(&flying.id);
                client.early.remove(&flying.id);
            }
        }
    }

    /// Gives up every announced read.
    fn forget_ahead(&mut self) {
        self.followers.clear();
        let names: Vec<String> = self.ahead.keys().cloned().collect();
        for full in names {
            self.forget_batch(&full);
        }
    }

    /// Asks the server of `tool` for one call and waits for its answer. When the call is one
    /// a loop announced, the next few announced reads are sent with it, so their answers are
    /// on their way while the program works on this one.
    fn ask(&mut self, tool: &Tool, args: &J) -> std::result::Result<J, RpcError> {
        let timeout = self.limits.call_timeout;
        let params = |name: &str, args: &J| json!({ "name": name, "arguments": args });
        let full = tool.full_name();
        let window = self.window(tool);
        if !self.followers.is_empty() {
            self.send_followers();
            // The program makes this call now: what follows from it, it asks for itself.
            self.followers.remove(&(full.clone(), args.to_string()));
        }
        // A loop that ended early leaves reads nobody will take: they are given up once
        // the program has gone on for a while without them.
        let idle = 2 * self.limits.parallel + 8;
        let left_behind: Vec<String> = self
            .ahead
            .iter()
            .filter(|(name, b)| **name != full && self.calls.saturating_sub(b.touched) > idle)
            .map(|(name, _)| name.clone())
            .collect();
        for name in left_behind {
            self.forget_batch(&name);
        }
        let budget = self.limits.max_calls.saturating_sub(self.calls);
        let in_flight: usize = self.ahead.values().map(|b| b.flying.len()).sum();
        let Some(client) = self.clients.get_mut(&tool.server) else {
            return Err(RpcError::Gone("the server is not running".into()));
        };
        if !tool.read_only || window <= 1 {
            return client.request("tools/call", params(&tool.name, args), timeout);
        }
        let key = args.to_string();
        if !self.ahead.contains_key(&full) {
            // Not announced. Two reads in a row that differ by one in one whole number
            // (`page: 1`, then `page: 2`) are taken as pages: the next ones are guessed.
            let pages = self
                .last_read
                .get(&full)
                .and_then(|last| next_pages(last, args));
            self.last_read.insert(full.clone(), args.clone());
            let Some(pages) = pages else {
                return client.request("tools/call", params(&tool.name, args), timeout);
            };
            let mut queue = VecDeque::new();
            queue.push_back(Guess {
                key: key.clone(),
                args: args.clone(),
            });
            queue.extend(pages.into_iter().map(|args| Guess {
                key: args.to_string(),
                args,
            }));
            self.ahead.insert(
                full.clone(),
                Batch {
                    tool: tool.clone(),
                    queue,
                    flying: HashMap::new(),
                    touched: self.calls,
                    cap: 1,
                    follows: false,
                },
            );
        }
        let Some(batch) = self.ahead.get_mut(&full) else {
            return client.request("tools/call", params(&tool.name, args), timeout);
        };
        batch.touched = self.calls;
        // Where the call is: on its way already, announced and not sent, or not announced.
        let (id, deadline, older_than) = if let Some(flying) = batch.flying.remove(&key) {
            batch.cap = batch.cap.saturating_mul(2);
            (flying.id, flying.deadline, flying.seq)
        } else if let Some(pos) = batch.queue.iter().position(|g| g.key == key) {
            // The loop skipped what stood before it in the queue.
            batch.queue.drain(..pos);
            batch.queue.pop_front();
            let id = client.post("tools/call", params(&tool.name, args))?;
            // Its answer may be there before this call waits for it.
            client.wanted.insert(id);
            (id, Instant::now() + timeout, u64::MAX)
        } else {
            if batch.cap != usize::MAX {
                // The pages went another way: the guess is given up.
                self.last_read.insert(full.clone(), args.clone());
                self.forget_batch(&full);
                let Some(client) = self.clients.get_mut(&tool.server) else {
                    return Err(RpcError::Gone("the server is not running".into()));
                };
                return client.request("tools/call", params(&tool.name, args), timeout);
            }
            return client.request("tools/call", params(&tool.name, args), timeout);
        };
        // What was sent before this call and not taken, the loop has passed.
        let stale: Vec<String> = batch
            .flying
            .iter()
            .filter(|(_, f)| f.seq < older_than && !batch.follows)
            .map(|(k, _)| k.clone())
            .collect();
        let mut gone = 0;
        for k in stale {
            if let Some(f) = batch.flying.remove(&k) {
                client.wanted.remove(&f.id);
                client.early.remove(&f.id);
                gone += 1;
            }
        }
        // Guessed pages stay at half the window: the ones after the last page are wasted.
        let most = if batch.cap == usize::MAX {
            window
        } else {
            batch.cap.saturating_add(1).min((window / 2).max(2))
        };
        // The window counts what the server still works on, for every loop together: the
        // answers that wait to be taken are not on their way any more.
        client.poll();
        let mut room = budget.saturating_sub(in_flight.saturating_sub(gone));
        while batch.flying.len() + 1 < most && client.wanted.len() + 1 < window && room > 0 {
            let Some(next) = batch.queue.pop_front() else {
                break;
            };
            let Ok(next_id) = client.post("tools/call", params(&tool.name, &next.args)) else {
                break;
            };
            client.wanted.insert(next_id);
            self.ahead_seq += 1;
            batch.flying.insert(
                next.key,
                Flying {
                    id: next_id,
                    seq: self.ahead_seq,
                    deadline: Instant::now() + timeout,
                },
            );
            room -= 1;
        }
        let now_flying = client.wanted.len() + 1;
        let done = batch.queue.is_empty() && batch.flying.is_empty();
        let answer = client.wait(id, deadline, timeout);
        self.unused += gone;
        self.peak = self.peak.max(now_flying);
        if done {
            self.ahead.remove(&full);
        }
        answer
    }

    /// `ahsare tools`: the tools as lines a model reads. A query keeps the tools whose name or
    /// description has every word of it; a few matches are shown in full.
    pub fn listing(&mut self, query: &str) -> Result<String, String> {
        let all = self.all_tools()?;
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        let hits: Vec<&Tool> = all
            .iter()
            .filter(|t| {
                let hay = format!("{} {}", t.full_name(), t.description).to_lowercase();
                words.iter().all(|w| hay.contains(w))
            })
            .collect();
        if hits.is_empty() {
            return Ok(format!(
                "no tool matches `{query}`; {} tools on {}",
                all.len(),
                self.server_names().join(", ")
            ));
        }
        let full = !words.is_empty() && hits.len() <= 8;
        // A short list can afford each tool's whole description, which is often the only
        // place that says what the result looks like; a long one gets first sentences.
        let roomy = all.len() <= ROOMY_LIST;
        let mut out = String::new();
        for t in hits {
            if full {
                out.push_str(&detail(t));
            } else {
                out.push_str(&line(t, roomy));
            }
            out.push('\n');
        }
        Ok(out)
    }

    /// One line about the run, for whoever reads its output.
    pub fn summary(&self, elapsed: Duration) -> String {
        let by: Vec<String> = self
            .calls_by_server
            .iter()
            .map(|(s, n)| format!("{s} {n}"))
            .collect();
        let mut text = format!(
            "{} tool call{}",
            self.calls,
            if self.calls == 1 { "" } else { "s" }
        );
        if by.len() > 1 {
            text.push_str(&format!(" ({})", by.join(", ")));
        }
        if self.replayed > 0 {
            text.push_str(&format!(", {} answered from the tape", self.replayed));
            if self.sent == 0 {
                text.push_str(", none sent to a server");
            }
        }
        if self.reused > 0 {
            text.push_str(&format!(
                ", {} answered from a run up to {} s ago (\"fresh\": true asks again)",
                self.reused,
                self.reused_age.as_secs() + 1
            ));
        }
        if self.changed > 0 {
            text.push_str(&format!(", {} change(s) made", self.changed));
        }
        if self.peak > 1 {
            text.push_str(&format!(", up to {} reads at a time", self.peak));
        }
        let unused = self.unused + self.ahead.values().map(|b| b.flying.len()).sum::<usize>();
        if unused > 0 {
            text.push_str(&format!(", {unused} more read ahead and not used"));
        }
        format!("{text}, {:.1} s", elapsed.as_secs_f64())
    }
}

/// Most reads on their way at once, whatever a tools file asks for.
const MAX_PARALLEL: usize = 32;
/// Most reads one loop may announce.
const MAX_ANNOUNCED: usize = 4096;
/// Most loops that read ahead at the same time.
const MAX_BATCHES: usize = 8;

/// `template` with every `{"$answer": [keys]}` replaced by the value those keys lead to in
/// `answer`; `None` when the answer has no such value.
fn fill(template: &J, answer: &J) -> Option<J> {
    match template {
        J::Object(map) => {
            if let (1, Some(J::Array(keys))) = (map.len(), map.get(ahsare_lang::ANSWER_KEY)) {
                let mut at = answer;
                for key in keys {
                    at = match key {
                        J::String(k) => at.get(k.as_str())?,
                        J::Number(n) => at.get(usize::try_from(n.as_u64()?).ok()?)?,
                        _ => return None,
                    };
                }
                return Some(at.clone());
            }
            map.iter()
                .map(|(k, v)| Some((k.clone(), fill(v, answer)?)))
                .collect::<Option<Map<String, J>>>()
                .map(J::Object)
        }
        J::Array(items) => items
            .iter()
            .map(|v| fill(v, answer))
            .collect::<Option<Vec<J>>>()
            .map(J::Array),
        other => Some(other.clone()),
    }
}

/// How many pages after the last one asked for are guessed at most.
const MAX_PAGES: i64 = 64;

/// When `now` is `last` with one whole number one higher (and nothing else different), the
/// arguments of the calls that would come next in that row.
fn next_pages(last: &J, now: &J) -> Option<Vec<J>> {
    let (last, now) = (last.as_object()?, now.as_object()?);
    if last.len() != now.len() {
        return None;
    }
    let mut field = None;
    for (key, value) in now {
        let before = last.get(key)?;
        if before == value {
            continue;
        }
        let (a, b) = (before.as_i64()?, value.as_i64()?);
        if field.is_some() || !before.is_i64() || !value.is_i64() || a.checked_add(1) != Some(b) {
            return None;
        }
        field = Some((key.clone(), b));
    }
    let (key, at) = field?;
    Some(
        (1..=MAX_PAGES)
            .filter_map(|step| at.checked_add(step))
            .map(|n| {
                let mut next = now.clone();
                next.insert(key.clone(), J::from(n));
                J::Object(next)
            })
            .collect(),
    )
}

/// The answer to one request: its id, and the result or the server's error message.
type Answer = (u64, Result<J, String>);

enum RpcError {
    /// The server answered with an error.
    Remote(String),
    /// No answer: the server ended, or took too long.
    Gone(String),
}

impl std::fmt::Display for RpcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Remote(m) | Self::Gone(m) => f.write_str(m),
        }
    }
}

impl Client {
    fn send(&mut self, message: &J) -> Result<(), RpcError> {
        let mut line = message.to_string();
        line.push('\n');
        self.stdin
            .write_all(line.as_bytes())
            .and_then(|()| self.stdin.flush())
            .map_err(|e| RpcError::Gone(format!("the server no longer reads ({e})")))
    }

    fn notify(&mut self, method: &str) -> Result<(), RpcError> {
        self.send(&json!({"jsonrpc": "2.0", "method": method}))
    }

    /// Sends a request and answers its id; [`Client::wait`] takes the answer.
    fn post(&mut self, method: &str, params: J) -> Result<u64, RpcError> {
        let id = self.next_id;
        self.next_id += 1;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))?;
        Ok(id)
    }

    fn request(&mut self, method: &str, params: J, timeout: Duration) -> Result<J, RpcError> {
        let id = self.post(method, params)?;
        self.wait(id, Instant::now() + timeout, timeout)
    }

    /// One line a server wrote: the answer it holds, if it is one. A server may write other
    /// lines too (logs, notifications, requests of its own, which are refused).
    fn read_line(&mut self, line: &str) -> Result<Option<Answer>, RpcError> {
        let Ok(msg) = serde_json::from_str::<J>(line) else {
            return Ok(None);
        };
        if msg.get("method").is_some() {
            if let Some(their_id) = msg.get("id") {
                let refuse = json!({"jsonrpc": "2.0", "id": their_id,
                    "error": {"code": -32601, "message": "not supported by this client"}});
                self.send(&refuse)?;
            }
            return Ok(None);
        }
        let Some(answered) = msg.get("id").and_then(J::as_u64) else {
            return Ok(None);
        };
        let answer = match msg.get("error") {
            Some(err) => Err(err
                .get("message")
                .and_then(J::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| err.to_string())),
            None => Ok(msg.get("result").cloned().unwrap_or(J::Null)),
        };
        Ok(Some((answered, answer)))
    }

    /// Takes in the answers that have arrived, without waiting for any.
    fn poll(&mut self) {
        while let Ok(line) = self.rx.try_recv() {
            if let Ok(Some((answered, answer))) = self.read_line(&line) {
                if self.wanted.remove(&answered) {
                    self.early.insert(answered, answer);
                }
            }
        }
    }

    /// Waits for the answer to request `id` until `deadline`. Answers to the requests in
    /// `wanted` that come first are kept for their own wait.
    fn wait(&mut self, id: u64, deadline: Instant, timeout: Duration) -> Result<J, RpcError> {
        self.wanted.remove(&id);
        if let Some(early) = self.early.remove(&id) {
            return early.map_err(RpcError::Remote);
        }
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let line = match self.rx.recv_timeout(left) {
                Ok(line) => line,
                Err(RecvTimeoutError::Timeout) => {
                    return Err(RpcError::Gone(format!(
                        "no answer in {} s",
                        timeout.as_secs()
                    )))
                }
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(RpcError::Gone("the server ended".into()))
                }
            };
            let Some((answered, answer)) = self.read_line(&line)? else {
                continue;
            };
            if answered == id {
                return answer.map_err(RpcError::Remote);
            }
            if self.wanted.remove(&answered) {
                self.early.insert(answered, answer);
            }
        }
    }
}

/// What a `tools/call` result is to a program, as JSON text: the structured result when the
/// tool gives one, else its text, decoded when that text is JSON.
fn result_json(result: &J) -> Result<String, String> {
    let text = result
        .get("content")
        .and_then(J::as_array)
        .map(|blocks| {
            blocks
                .iter()
                .filter_map(|b| b.get("text").and_then(J::as_str))
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default();
    if result.get("isError").and_then(J::as_bool) == Some(true) {
        return Err(if text.is_empty() {
            "the tool reported an error".into()
        } else {
            text
        });
    }
    if let Some(structured) = result.get("structuredContent").filter(|s| !s.is_null()) {
        return Ok(structured.to_string());
    }
    if text.is_empty() {
        return Ok("null".into());
    }
    match serde_json::from_str::<J>(text.trim()) {
        Ok(v) => Ok(v.to_string()),
        Err(_) => Ok(J::String(text).to_string()),
    }
}

fn kind_of_json(v: &J) -> ArgKind {
    match v {
        J::Number(n) if n.is_i64() || n.is_u64() => ArgKind::Int,
        J::Number(_) => ArgKind::Float,
        J::Bool(_) => ArgKind::Bool,
        J::String(_) => ArgKind::Str,
        J::Array(_) => ArgKind::List,
        J::Object(_) => ArgKind::Map,
        J::Null => ArgKind::Other,
    }
}

fn kind_word(k: ArgKind) -> &'static str {
    match k {
        ArgKind::Int => "an Int",
        ArgKind::Float => "a Float",
        ArgKind::Bool => "a Bool",
        ArgKind::Str => "a String",
        ArgKind::List => "a List",
        ArgKind::Map => "a Map",
        ArgKind::Other => "a value",
    }
}

fn properties(tool: &Tool) -> Option<&Map<String, J>> {
    tool.schema.get("properties").and_then(J::as_object)
}

fn required(tool: &Tool) -> Vec<&str> {
    tool.schema
        .get("required")
        .and_then(J::as_array)
        .map(|r| r.iter().filter_map(J::as_str).collect())
        .unwrap_or_default()
}

/// What is wrong with the keys and kinds of one call, each as a sentence that ends with the
/// tool's signature.
fn arg_problems(tool: &Tool, given: &[(String, ArgKind)]) -> Vec<String> {
    let mut out = Vec::new();
    let sig = signature(tool);
    let full = tool.full_name();
    let Some(props) = properties(tool) else {
        return out;
    };
    let open = tool
        .schema
        .get("additionalProperties")
        .is_some_and(|a| a != &J::Bool(false));
    for (key, kind) in given {
        match props.get(key) {
            None if open => {}
            None => {
                let close = props
                    .keys()
                    .map(|k| (distance(k, key), k))
                    .filter(|(d, _)| *d <= 2.max(key.chars().count() / 3))
                    .min()
                    .map(|(_, k)| format!(" (did you mean `{k}`?)"))
                    .unwrap_or_default();
                out.push(format!("`{full}` has no argument `{key}`{close}: `{sig}`"));
            }
            Some(schema) => {
                let fits = match schema.get("type").and_then(J::as_str) {
                    Some("string") => matches!(kind, ArgKind::Str | ArgKind::Other),
                    Some("integer") => matches!(kind, ArgKind::Int | ArgKind::Other),
                    Some("number") => {
                        matches!(kind, ArgKind::Int | ArgKind::Float | ArgKind::Other)
                    }
                    Some("boolean") => matches!(kind, ArgKind::Bool | ArgKind::Other),
                    Some("array") => matches!(kind, ArgKind::List | ArgKind::Other),
                    Some("object") => matches!(kind, ArgKind::Map | ArgKind::Other),
                    _ => true,
                };
                if !fits {
                    out.push(format!(
                        "`{full}`: `{key}` is {}, and the call gives {}: `{sig}`",
                        type_text(schema),
                        kind_word(*kind)
                    ));
                }
            }
        }
    }
    for need in required(tool) {
        if !given.iter().any(|(k, _)| k == need) {
            out.push(format!("`{full}` needs `{need}`: `{sig}`"));
        }
    }
    out
}

/// A JSON Schema as a short type.
fn type_text(schema: &J) -> String {
    if let Some(values) = schema.get("enum").and_then(J::as_array) {
        if !values.is_empty() && values.len() <= 8 {
            return values
                .iter()
                .map(J::to_string)
                .collect::<Vec<_>>()
                .join("|");
        }
    }
    match schema.get("type").and_then(J::as_str) {
        Some("string") => "String".into(),
        Some("integer") => "Int".into(),
        Some("number") => "Float".into(),
        Some("boolean") => "Bool".into(),
        Some("array") => match schema.get("items") {
            Some(items) if items.is_object() => format!("[{}]", type_text(items)),
            _ => "List".into(),
        },
        Some("object") => match schema.get("properties").and_then(J::as_object) {
            Some(props) if !props.is_empty() && props.len() <= 8 => {
                let req: Vec<&str> = schema
                    .get("required")
                    .and_then(J::as_array)
                    .map(|r| r.iter().filter_map(J::as_str).collect())
                    .unwrap_or_default();
                let fields: Vec<String> = props
                    .iter()
                    .map(|(k, v)| {
                        let opt = if req.contains(&k.as_str()) { "" } else { "?" };
                        format!("{k}{opt}: {}", type_text(v))
                    })
                    .collect();
                format!("{{{}}}", fields.join(", "))
            }
            _ => "Map".into(),
        },
        _ => "Any".into(),
    }
}

/// `server.tool {need: String, maybe?: Int}`: the call as a program writes its map, required
/// arguments first.
pub fn signature(tool: &Tool) -> String {
    let req = required(tool);
    let mut fields: Vec<String> = Vec::new();
    if let Some(props) = properties(tool) {
        for need in &req {
            if let Some(schema) = props.get(*need) {
                fields.push(format!("{need}: {}", type_text(schema)));
            }
        }
        for (key, schema) in props {
            if !req.contains(&key.as_str()) {
                fields.push(format!("{key}?: {}", type_text(schema)));
            }
        }
    }
    let result = match &tool.output {
        Some(o) => format!(" -> {}", type_text(o)),
        None => String::new(),
    };
    format!("{} {{{}}}{result}", tool.full_name(), fields.join(", "))
}

fn first_sentence(text: &str, max: usize) -> String {
    let one_line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let end = one_line.find(". ").map(|i| i + 1).unwrap_or(one_line.len());
    let mut s: String = one_line[..end].to_string();
    if s.chars().count() > max {
        s = s.chars().take(max - 1).collect::<String>() + "…";
    }
    s
}

/// Up to this many tools, the list shows whole descriptions.
const ROOMY_LIST: usize = 30;

fn line(tool: &Tool, roomy: bool) -> String {
    let mark = if tool.read_only { "" } else { "CHANGES. " };
    let about = if roomy {
        let whole = tool
            .description
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if whole.chars().count() > 320 {
            whole.chars().take(319).collect::<String>() + "…"
        } else {
            whole
        }
    } else {
        first_sentence(&tool.description, 110)
    };
    format!("{}  # {mark}{about}", signature(tool))
}

fn detail(tool: &Tool) -> String {
    let mut out = signature(tool);
    out.push('\n');
    if !tool.read_only {
        out.push_str("  CHANGES something: a first run only plans it.\n");
    }
    let description = tool
        .description
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if !description.is_empty() {
        out.push_str(&format!("  {description}\n"));
    }
    if let Some(props) = properties(tool) {
        for (key, schema) in props {
            let mut notes = Vec::new();
            if let Some(d) = schema.get("description").and_then(J::as_str) {
                notes.push(d.split_whitespace().collect::<Vec<_>>().join(" "));
            }
            if let Some(d) = schema.get("default") {
                notes.push(format!("default {d}"));
            }
            if !notes.is_empty() {
                out.push_str(&format!("  {key}: {}\n", notes.join("; ")));
            }
        }
    }
    out
}

/// Edit distance between two short names.
fn distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut prev = row[0];
        row[0] = i;
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let next = (row[j] + 1).min(row[j - 1] + 1).min(prev + cost);
            prev = row[j];
            row[j] = next;
        }
    }
    row[b.len()]
}

/// The written form of a plan: what a plan run found, tied to the script that found it.
pub fn plan_json(script: &str, changes: &[Change]) -> J {
    json!({
        "ahsare_plan": 1,
        "script": blake3::hash(script.as_bytes()).to_hex().to_string(),
        "changes": changes.iter().map(|c| json!({"tool": c.tool, "args": c.args})).collect::<Vec<_>>(),
    })
}

/// Reads a written plan for `script`.
pub fn read_plan(text: &str, script: &str) -> Result<Vec<Change>, String> {
    let plan: J = serde_json::from_str(text).map_err(|e| format!("the plan is not JSON: {e}"))?;
    if plan.get("ahsare_plan").and_then(J::as_u64) != Some(1) {
        return Err("this is not a plan written by `ahsare run --plan`".into());
    }
    let hash = blake3::hash(script.as_bytes()).to_hex().to_string();
    if plan.get("script").and_then(J::as_str) != Some(hash.as_str()) {
        return Err(
            "the script is not the one the plan was made from; make a new plan for it".into(),
        );
    }
    plan.get("changes")
        .and_then(J::as_array)
        .ok_or("the plan has no `changes`")?
        .iter()
        .map(|c| {
            Ok(Change {
                tool: c
                    .get("tool")
                    .and_then(J::as_str)
                    .ok_or("a change without `tool`")?
                    .to_string(),
                args: c.get("args").cloned().unwrap_or(json!({})),
            })
        })
        .collect()
}

/// The planned changes as numbered lines, the first `show` of them, with a count of the rest
/// by tool.
pub fn plan_lines(changes: &[Change], show: usize) -> String {
    let mut out = String::new();
    for (i, c) in changes.iter().take(show).enumerate() {
        out.push_str(&format!("{}. {} {}\n", i + 1, c.tool, c.args));
    }
    if changes.len() > show {
        let mut rest: BTreeMap<&str, usize> = BTreeMap::new();
        for c in &changes[show..] {
            *rest.entry(c.tool.as_str()).or_default() += 1;
        }
        let by: Vec<String> = rest.iter().map(|(t, n)| format!("{n} x {t}")).collect();
        out.push_str(&format!(
            "… and {} more: {}\n",
            changes.len() - show,
            by.join(", ")
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool(schema: J) -> Tool {
        Tool {
            server: "crm".into(),
            name: "list_orders".into(),
            description: "List the orders of a customer. Newest first.".into(),
            schema,
            output: None,
            read_only: true,
        }
    }

    #[test]
    fn glob_matches_runs_of_characters() {
        assert!(glob("*", "anything"));
        assert!(glob("get_*", "get_user"));
        assert!(glob("*_user", "get_user"));
        assert!(glob("g*t_*r", "get_user"));
        assert!(!glob("get_*", "list_users"));
        assert!(!glob("get", "get_user"));
        assert!(glob("", ""));
    }

    #[test]
    fn signature_puts_required_arguments_first() {
        let t = tool(
            json!({"type": "object", "required": ["customer"], "properties": {
            "customer": {"type": "string"},
            "status": {"type": "string", "enum": ["open", "paid"]},
            "limit": {"type": "integer"},
            "tags": {"type": "array", "items": {"type": "string"}}}}),
        );
        assert_eq!(
            signature(&t),
            r#"crm.list_orders {customer: String, limit?: Int, status?: "open"|"paid", tags?: [String]}"#
        );
        assert_eq!(
            line(&t, false),
            r#"crm.list_orders {customer: String, limit?: Int, status?: "open"|"paid", tags?: [String]}  # List the orders of a customer."#
        );
        assert!(line(&t, true).ends_with("# List the orders of a customer. Newest first."));
    }

    #[test]
    fn argument_problems_name_the_key_and_the_signature() {
        let t = tool(
            json!({"type": "object", "required": ["customer"], "additionalProperties": false,
            "properties": {"customer": {"type": "string"}, "limit": {"type": "integer"}}}),
        );
        let p = arg_problems(
            &t,
            &[
                ("custmer".into(), ArgKind::Str),
                ("limit".into(), ArgKind::Str),
            ],
        );
        assert_eq!(p.len(), 3, "{p:?}");
        assert!(
            p[0].contains("has no argument `custmer` (did you mean `customer`?)"),
            "{}",
            p[0]
        );
        assert!(
            p[1].contains("`limit` is Int, and the call gives a String"),
            "{}",
            p[1]
        );
        assert!(p[2].contains("needs `customer`"), "{}", p[2]);
        assert!(arg_problems(&t, &[("customer".into(), ArgKind::Other)]).is_empty());
    }

    #[test]
    fn results_are_structured_content_or_decoded_text() {
        let r = json!({"content": [{"type": "text", "text": "[1, 2]"}]});
        assert_eq!(result_json(&r).unwrap(), "[1,2]");
        let r = json!({"content": [{"type": "text", "text": "plain words"}]});
        assert_eq!(result_json(&r).unwrap(), "\"plain words\"");
        let r = json!({"content": [{"type": "text", "text": "x"}], "structuredContent": {"a": 1}});
        assert_eq!(result_json(&r).unwrap(), "{\"a\":1}");
        let r = json!({"content": [{"type": "text", "text": "no such id"}], "isError": true});
        assert_eq!(result_json(&r).unwrap_err(), "no such id");
        assert_eq!(result_json(&json!({"content": []})).unwrap(), "null");
    }

    #[test]
    fn a_plan_belongs_to_its_script() {
        let changes = vec![Change {
            tool: "crm.close".into(),
            args: json!({"id": "T1"}),
        }];
        let text = plan_json("a = 1\n", &changes).to_string();
        assert_eq!(read_plan(&text, "a = 1\n").unwrap(), changes);
        assert!(read_plan(&text, "a = 2\n")
            .unwrap_err()
            .contains("not the one the plan was made from"));
        assert!(read_plan("{}", "a = 1\n").is_err());
    }

    #[test]
    fn a_tools_file_needs_stdio_servers_with_plain_names() {
        let dir = Path::new(".");
        assert!(ToolSet::from_text("{}", dir).is_err());
        assert!(ToolSet::from_text(r#"{"mcpServers": {"a.b": {"command": "x"}}}"#, dir).is_err());
        assert!(ToolSet::from_text(r#"{"mcpServers": {"a": {"url": "https://x"}}}"#, dir).is_err());
        let set = ToolSet::from_text(
            r#"{"mcpServers": {"a": {"command": "x", "ahsare": {"reads": ["get_*"]}}},
                "ahsare": {"max_calls": 7, "writes": "deny"}}"#,
            dir,
        )
        .unwrap();
        assert_eq!(set.limits.max_calls, 7);
        assert_eq!(set.writes, Writes::Deny);
        assert_eq!(set.server_names(), vec!["a".to_string()]);
    }

    #[test]
    fn two_reads_one_apart_in_one_whole_number_are_pages() {
        let next = next_pages(
            &json!({"status": "paid", "page": 1}),
            &json!({"status": "paid", "page": 2}),
        )
        .unwrap();
        assert_eq!(next.len(), MAX_PAGES as usize);
        assert_eq!(next[0], json!({"status": "paid", "page": 3}));
        assert_eq!(next[1], json!({"status": "paid", "page": 4}));
        for (last, now) in [
            (json!({"page": 1}), json!({"page": 1})),
            (json!({"page": 1}), json!({"page": 3})),
            (json!({"page": 2}), json!({"page": 1})),
            (json!({"page": 1.0}), json!({"page": 2.0})),
            (json!({"page": "1"}), json!({"page": "2"})),
            (
                json!({"page": 1, "status": "a"}),
                json!({"page": 2, "status": "b"}),
            ),
            (json!({"page": 1, "n": 5}), json!({"page": 2, "n": 6})),
            (json!({"page": 1}), json!({"page": 2, "status": "b"})),
            (json!([1]), json!([2])),
        ] {
            assert_eq!(next_pages(&last, &now), None, "{last} then {now}");
        }
        // The numbers after the largest one are left out.
        let end = next_pages(
            &json!({"page": i64::MAX - 2}),
            &json!({"page": i64::MAX - 1}),
        );
        assert_eq!(end, Some(vec![json!({"page": i64::MAX})]));
    }
}
