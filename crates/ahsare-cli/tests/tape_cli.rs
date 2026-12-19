//! Tapes from the command line (docs/DESIGN_V17.md), against the demo server with a log of
//! the calls it got: a recorded run is replayed with no server, a reworked script asks only
//! for what the tape does not hold, and the gateway gives a changed script what an earlier
//! run just read.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

const EXE: &str = env!("CARGO_BIN_EXE_ahsare");

fn workdir(name: &str, own: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ahsare_tape_cli_{}_{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let config = serde_json::json!({
        "mcpServers": {"shop": {"command": EXE, "args": ["mcp", "--demo", "--log", "calls.log"]}},
        "ahsare": serde_json::from_str::<serde_json::Value>(own).unwrap(),
    });
    std::fs::write(dir.join("tools.json"), config.to_string()).unwrap();
    dir
}

struct Ran {
    ok: bool,
    stdout: String,
    stderr: String,
    /// The calls the server got in this run; `None` when no server was started.
    calls: Option<Vec<String>>,
}

/// The calls in the server's log (it starts a new log each time it starts).
fn logged(dir: &Path) -> Option<Vec<String>> {
    let log = std::fs::read_to_string(dir.join("calls.log")).ok()?;
    Some(
        log.lines()
            .filter_map(|line| {
                let mut words = line.splitn(3, ' ');
                (words.next() == Some("start")).then(|| words.nth(1).unwrap().to_string())
            })
            .collect(),
    )
}

fn run(dir: &Path, script: &str, flags: &[&str]) -> Ran {
    std::fs::write(dir.join("main.ahs"), script).unwrap();
    let _ = std::fs::remove_file(dir.join("calls.log"));
    let mut args = vec!["run", "--no-return-value"];
    args.extend_from_slice(flags);
    args.push("main.ahs");
    let out = Command::new(EXE)
        .args(&args)
        .current_dir(dir)
        .env_remove("AHSARE_TOOLS")
        .env_remove("AHSARE_TOOLS_PARALLEL")
        .output()
        .expect("run ahsare");
    Ran {
        ok: out.status.success(),
        stdout: String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"),
        stderr: String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n"),
        calls: logged(dir),
    }
}

/// What a run reported without the lines about how its calls were answered.
fn report(stderr: &str) -> String {
    stderr
        .lines()
        .filter(|l| !l.starts_with("tools: ") && !l.starts_with("recorded: "))
        .collect::<Vec<_>>()
        .join("\n")
}

const LIVE: &[&str] = &["--tools", "tools.json"];

const LOOP: &str = "cs = tool(\"shop.list_customers\", {})\n\
                    n = 0\n\
                    for c in cs:\n    \
                        os = tool(\"shop.list_orders\", {\"customer\": c[\"id\"]})\n    \
                        n += os.len\n\
                    gone = tool(\"shop.list_orders\", {\"customer\": \"C99\"}) else \"none\"\n\
                    print(cs.len, n, gone)\n\
                    tool(\"shop.add_note\", {\"customer\": \"C1\", \"text\": \"seen\"})\n";

#[test]
fn a_recorded_run_is_replayed_without_a_server() {
    let dir = workdir("replay", "{}");
    let live = run(&dir, LOOP, &[LIVE, &["--record", "run.tape"]].concat());
    assert!(live.ok, "{}", live.stderr);
    assert_eq!(live.stdout, "24 60 none\n");
    assert_eq!(live.calls.as_ref().map(Vec::len), Some(26));
    assert!(
        live.stderr.contains(
            "recorded: 26 call(s) in `run.tape`; `ahsare run --replay run.tape <file.ahs>`"
        ),
        "{}",
        live.stderr
    );
    // One call on a line, the failed call with its message, nothing of the tools file.
    let tape = std::fs::read_to_string(dir.join("run.tape")).unwrap();
    assert_eq!(tape.lines().count(), 28, "{tape}");
    assert!(
        tape.contains(
            "{\"args\":{\"customer\":\"C99\"},\"error\":\"no customer `C99`\",\"tool\":\"shop.list_orders\"}"
        ),
        "{tape}"
    );
    assert!(
        !tape.contains("--demo") && !tape.contains("command"),
        "{tape}"
    );

    let replayed = run(&dir, LOOP, &["--replay", "run.tape"]);
    assert!(replayed.ok, "{}", replayed.stderr);
    assert_eq!(replayed.stdout, live.stdout);
    assert_eq!(report(&replayed.stderr), report(&live.stderr));
    assert_eq!(replayed.calls, None, "no server is started");
    assert!(
        replayed
            .stderr
            .contains("tools: 27 tool calls, 26 answered from the tape, none sent to a server, "),
        "{}",
        replayed.stderr
    );

    // A reworked script finds its answers in whatever order it asks for them.
    let reworked = "for id in [\"C3\", \"C1\"]:\n    \
                    print(id, (tool(\"shop.list_orders\", {\"customer\": id}) where it[\"status\"] == \"paid\").len)\n";
    let again = run(&dir, reworked, &["--replay", "run.tape"]);
    assert!(again.ok, "{}", again.stderr);
    assert_eq!(again.stdout, "C3 0\nC1 1\n");
    assert_eq!(again.calls, None);

    // The calls are checked against the tape's tools before anything runs.
    let typo = run(
        &dir,
        "print(tool(\"shop.list_order\", {\"customer\": \"C1\"}))\n",
        &["--replay", "run.tape"],
    );
    assert!(!typo.ok);
    assert!(
        typo.stderr
            .contains("line 1: there is no tool `shop.list_order`; closest: `shop.list_orders {customer: String, status?:"),
        "{}",
        typo.stderr
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_call_the_tape_does_not_hold_stops_the_run_or_goes_to_the_server() {
    let dir = workdir("missing", "{}");
    let first = "for id in [\"C1\", \"C2\"]:\n    \
                 print(tool(\"shop.list_orders\", {\"customer\": id}).len)\n";
    let live = run(&dir, first, &[LIVE, &["--record", "run.tape"]].concat());
    assert!(live.ok, "{}", live.stderr);

    // Neither `else` nor `try` takes a missing answer: the run stops and says how to go on.
    let more = "for id in [\"C1\", \"C2\", \"C3\"]:\n    \
                print((tool(\"shop.list_orders\", {\"customer\": id}) else []).len)\n";
    let stopped = run(&dir, more, &["--replay", "run.tape"]);
    assert!(!stopped.ok);
    assert_eq!(stopped.stdout, "2\n1\n");
    assert!(
        stopped.stderr.contains(
            "Tool run stopped: `shop.list_orders` with {\"customer\":\"C3\"} is not on the tape `run.tape` (it holds 2 call(s), 2 of this tool with other arguments); to ask the servers for what is missing, run with `--tools <config.json> --replay run.tape --record run.tape`"
        ),
        "{}",
        stopped.stderr
    );
    assert_eq!(stopped.calls, None);

    // With the tools file, only the missing call is made, and the new tape holds all three.
    let mixed = run(
        &dir,
        more,
        &[LIVE, &["--replay", "run.tape", "--record", "run.tape"]].concat(),
    );
    assert!(mixed.ok, "{}", mixed.stderr);
    assert_eq!(mixed.stdout, "2\n1\n0\n");
    assert_eq!(
        mixed.calls,
        Some(vec!["list_orders {\"customer\":\"C3\"}".to_string()])
    );
    assert!(
        mixed
            .stderr
            .contains("tools: 3 tool calls, 2 answered from the tape, "),
        "{}",
        mixed.stderr
    );
    assert!(!mixed.stderr.contains("none sent"), "{}", mixed.stderr);
    let whole = run(&dir, more, &["--replay", "run.tape"]);
    assert!(whole.ok, "{}", whole.stderr);
    assert_eq!(whole.stdout, "2\n1\n0\n");

    // What cannot work: a tape that is none, recording without servers.
    std::fs::write(dir.join("not.tape"), "{}").unwrap();
    let bad = run(&dir, more, &["--replay", "not.tape"]);
    assert!(!bad.ok);
    assert!(
        bad.stderr.contains("tape `not.tape`: it is not a tape"),
        "{}",
        bad.stderr
    );
    let no_servers = run(
        &dir,
        more,
        &["--replay", "run.tape", "--record", "new.tape"],
    );
    assert!(!no_servers.ok);
    assert!(
        no_servers.stderr.contains("needs the servers"),
        "{}",
        no_servers.stderr
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn changes_on_a_tape_are_replayed_only_without_servers() {
    let dir = workdir("changes", "{}");
    let script = "before = tool(\"shop.get_notes\", {\"customer\": \"C4\"})\n\
                  n = tool(\"shop.add_note\", {\"customer\": \"C4\", \"text\": \"called\"})\n\
                  after = tool(\"shop.get_notes\", {\"customer\": \"C4\"})\n\
                  print(before, n, after)\n";
    let live = run(
        &dir,
        script,
        &[LIVE, &["--writes", "allow", "--record", "run.tape"]].concat(),
    );
    assert!(live.ok, "{}", live.stderr);
    assert_eq!(live.stdout, "[] 1 [\"called\"]\n");

    // Without servers the change is answered from the tape like a read, and the same read
    // before and after it gets its two answers in the tape's order.
    let replayed = run(&dir, script, &["--replay", "run.tape"]);
    assert!(replayed.ok, "{}", replayed.stderr);
    assert_eq!(replayed.stdout, live.stdout);
    assert_eq!(replayed.calls, None);
    assert!(
        replayed
            .stderr
            .contains("tools: 3 tool calls, 3 answered from the tape, none sent to a server, "),
        "{}",
        replayed.stderr
    );
    // `--writes plan` over the tape's own choice: the change is planned as in a live run.
    // The read after it still gets its second answer: a tape gives what was recorded.
    let planned = run(&dir, script, &["--replay", "run.tape", "--writes", "plan"]);
    assert!(planned.ok, "{}", planned.stderr);
    assert_eq!(planned.stdout, "[] () [\"called\"]\n");
    assert!(
        planned
            .stderr
            .contains("planned, NOT carried out: 1 change(s)"),
        "{}",
        planned.stderr
    );

    // With servers a change goes to its server, and what is read after it is read there.
    let mixed = run(
        &dir,
        script,
        &[LIVE, &["--writes", "allow", "--replay", "run.tape"]].concat(),
    );
    assert!(mixed.ok, "{}", mixed.stderr);
    assert_eq!(mixed.stdout, "[] 1 [\"called\"]\n");
    assert_eq!(
        mixed.calls,
        Some(vec![
            "add_note {\"customer\":\"C4\",\"text\":\"called\"}".to_string(),
            "get_notes {\"customer\":\"C4\"}".to_string(),
        ])
    );
    assert!(
        mixed
            .stderr
            .contains("tools: 3 tool calls, 1 answered from the tape, 1 change(s) made, "),
        "{}",
        mixed.stderr
    );
    let _ = std::fs::remove_dir_all(&dir);
}

struct Gateway {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    id: u64,
    dir: PathBuf,
}

impl Gateway {
    fn start(dir: &Path) -> Self {
        let mut child = Command::new(EXE)
            .args(["mcp", "--tools", "tools.json"])
            .current_dir(dir)
            .env_remove("AHSARE_TOOLS_PARALLEL")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("start the gateway");
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        let mut gateway = Self {
            child,
            stdin,
            stdout,
            id: 0,
            dir: dir.to_path_buf(),
        };
        gateway.request(
            "initialize",
            serde_json::json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "0"}}),
        );
        gateway
    }

    fn request(&mut self, method: &str, params: serde_json::Value) -> serde_json::Value {
        self.id += 1;
        let msg = serde_json::json!({"jsonrpc": "2.0", "id": self.id, "method": method, "params": params});
        writeln!(self.stdin, "{msg}").unwrap();
        self.stdin.flush().unwrap();
        let mut line = String::new();
        self.stdout.read_line(&mut line).unwrap();
        let answer: serde_json::Value = serde_json::from_str(&line).expect("a JSON answer");
        assert_eq!(answer["id"], self.id);
        answer["result"].clone()
    }

    /// Runs a script; answers its text and how many calls the server behind got for it.
    fn run(&mut self, args: serde_json::Value) -> (String, usize) {
        let before = logged(&self.dir).map_or(0, |c| c.len());
        let result = self.request(
            "tools/call",
            serde_json::json!({"name": "ahsare_run", "arguments": args}),
        );
        assert_eq!(result["isError"], false, "{result}");
        let text = result["content"][0]["text"]
            .as_str()
            .unwrap_or("")
            .replace("\r\n", "\n");
        (text, logged(&self.dir).map_or(0, |c| c.len()) - before)
    }
}

impl Drop for Gateway {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

const COUNT: &str = "n = 0\nfor c in tool(\"shop.list_customers\", {\"city\": \"Izmir\"}):\n    \
                     n += tool(\"shop.list_orders\", {\"customer\": c[\"id\"]}).len\nprint(n)\n";

#[test]
fn the_gateway_gives_a_changed_script_what_an_earlier_run_read() {
    let dir = workdir("gateway", "{}");
    let mut gw = Gateway::start(&dir);
    let (first, calls) = gw.run(serde_json::json!({ "code": COUNT }));
    assert!(first.starts_with("24\n[10 tool calls, "), "{first}");
    assert_eq!(calls, 10);

    // The script is reworked: it asks only for what no run has read.
    let paid = COUNT.replace(
        ".len",
        ".len + tool(\"shop.get_notes\", {\"customer\": c[\"id\"]}).len",
    );
    let (second, calls) = gw.run(serde_json::json!({ "code": paid }));
    assert!(
        second.starts_with("24\n[19 tool calls, 10 answered from a run up to "),
        "{second}"
    );
    assert!(
        second.contains("s ago (\"fresh\": true asks again), "),
        "{second}"
    );
    assert_eq!(calls, 9);

    // The same code again looks again, and so does `fresh`.
    let (same, calls) = gw.run(serde_json::json!({ "code": paid }));
    assert!(same.starts_with("24\n[19 tool calls, "), "{same}");
    assert!(!same.contains("answered from"), "{same}");
    assert_eq!(calls, 19);
    let (fresh, calls) = gw.run(serde_json::json!({ "code": COUNT, "fresh": true }));
    assert!(!fresh.contains("answered from"), "{fresh}");
    assert_eq!(calls, 10);

    // A change that is only planned changes nothing; one that is carried out makes every
    // earlier answer old.
    let note = "tool(\"shop.add_note\", {\"customer\": \"C2\", \"text\": \"hi\"})\n\
                print(tool(\"shop.get_notes\", {\"customer\": \"C2\"}))\n";
    let (seen, calls) = gw.run(serde_json::json!({
        "code": "print(tool(\"shop.get_notes\", {\"customer\": \"C2\"}))\n"
    }));
    assert!(seen.starts_with("[]\n"), "{seen}");
    assert_eq!(calls, 1);
    let (planned, calls) = gw.run(serde_json::json!({ "code": note }));
    assert!(
        planned.starts_with("[]\n--- planned, NOT carried out: 1 change(s) ---"),
        "{planned}"
    );
    assert!(planned.contains("1 answered from a run"), "{planned}");
    assert_eq!(calls, 0);
    let id = planned
        .split("\"apply\": \"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .expect("a plan id")
        .to_string();
    let (applied, calls) = gw.run(serde_json::json!({"code": note, "apply": id}));
    assert!(
        applied.starts_with("[\"hi\"]\n--- 1 of 1 approved change(s) made ---"),
        "{applied}"
    );
    assert_eq!(calls, 2);
    let (after, calls) = gw.run(serde_json::json!({
        "code": "print(tool(\"shop.get_notes\", {\"customer\": \"C2\"}).len, tool(\"shop.list_customers\", {\"city\": \"Izmir\"}).len)\n"
    }));
    assert!(after.starts_with("1 9\n"), "{after}");
    assert!(after.contains("1 answered from a run"), "{after}");
    assert_eq!(
        calls, 1,
        "what was read after the change is kept, what was read before is not"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_tools_file_switches_the_gateways_reuse_off() {
    let dir = workdir("off", r#"{"reuse_reads_s": 0}"#);
    let mut gw = Gateway::start(&dir);
    let (_, calls) = gw.run(serde_json::json!({ "code": COUNT }));
    assert_eq!(calls, 10);
    let (again, calls) =
        gw.run(serde_json::json!({ "code": COUNT.replace("print(n)", "print(n + 1)") }));
    assert!(again.starts_with("25\n"), "{again}");
    assert!(!again.contains("answered from"), "{again}");
    assert_eq!(calls, 10);
    let _ = std::fs::remove_dir_all(&dir);
}
