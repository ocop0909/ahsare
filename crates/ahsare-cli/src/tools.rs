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

use ahsare_lang::{ArgKind, ToolCallSite, ToolError};
use serde_json::{json, Map, Value as J};
use std::collections::BTreeMap;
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
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_calls: 500,
            call_timeout: Duration::from_secs(60),
            max_result_bytes: 8 << 20,
            run_timeout: Duration::from_secs(120),
            max_output_bytes: 20_000,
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
            if let Some(w) = own.get("writes") {
                writes = w
                    .as_str()
                    .and_then(Writes::parse)
                    .ok_or("`ahsare.writes` is \"plan\", \"allow\" or \"deny\"")?;
            }
        }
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
        })
    }

    pub fn server_names(&self) -> Vec<String> {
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
            if self.servers.contains_key(server) {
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
        self.calls += 1;
        *self.calls_by_server.entry(tool.server.clone()).or_default() += 1;
        let timeout = self.limits.call_timeout;
        let max = self.limits.max_result_bytes;
        let client = self
            .clients
            .get_mut(&tool.server)
            .ok_or_else(|| fatal(format!("server `{}` is not running", tool.server)))?;
        let answer = client.request(
            "tools/call",
            json!({ "name": tool.name, "arguments": args }),
            timeout,
        );
        let result = match answer {
            Ok(r) => r,
            Err(RpcError::Remote(message)) => return Err(soft(message)),
            Err(RpcError::Gone(message)) => {
                // The server's state is unknown: it is stopped, and so is the run.
                self.clients.remove(&tool.server);
                return Err(fatal(format!("`{full}`: {message}")));
            }
        };
        if !tool.read_only {
            self.changed += 1;
        }
        let text = result_json(&result).map_err(soft)?;
        if text.len() > max {
            return Err(soft(format!(
                "its result is {} bytes, more than the {max} a call may return; ask for less (a filter, a page size)",
                text.len()
            )));
        }
        Ok(text)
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
        if self.changed > 0 {
            text.push_str(&format!(", {} change(s) made", self.changed));
        }
        format!("{text}, {:.1} s", elapsed.as_secs_f64())
    }
}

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

    fn request(&mut self, method: &str, params: J, timeout: Duration) -> Result<J, RpcError> {
        let id = self.next_id;
        self.next_id += 1;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))?;
        let deadline = Instant::now() + timeout;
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
            // A server may write other lines (logs, notifications, requests of its own).
            let Ok(msg) = serde_json::from_str::<J>(&line) else {
                continue;
            };
            if msg.get("method").is_some() {
                if let Some(their_id) = msg.get("id") {
                    let refuse = json!({"jsonrpc": "2.0", "id": their_id,
                        "error": {"code": -32601, "message": "not supported by this client"}});
                    self.send(&refuse)?;
                }
                continue;
            }
            if msg.get("id").and_then(J::as_u64) != Some(id) {
                continue;
            }
            if let Some(err) = msg.get("error") {
                let text = err
                    .get("message")
                    .and_then(J::as_str)
                    .map(str::to_string)
                    .unwrap_or_else(|| err.to_string());
                return Err(RpcError::Remote(text));
            }
            return Ok(msg.get("result").cloned().unwrap_or(J::Null));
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
}
