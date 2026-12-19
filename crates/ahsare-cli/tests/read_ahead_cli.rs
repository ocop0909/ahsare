//! Read-ahead from the command line (docs/DESIGN_V16.md), against the demo server with a
//! delay per call (`ahsare mcp --demo --delay-ms N --log FILE`): a loop's reads are on their
//! way several at a time, and what a script prints, plans and changes is what it prints,
//! plans and changes one call after another.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const EXE: &str = env!("CARGO_BIN_EXE_ahsare");

fn workdir(name: &str, own: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ahsare_ahead_cli_{}_{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let config = serde_json::json!({
        "mcpServers": {"shop": {"command": EXE,
            "args": ["mcp", "--demo", "--delay-ms", "40", "--log", "calls.log"]}},
        "ahsare": serde_json::from_str::<serde_json::Value>(own).unwrap(),
    });
    std::fs::write(dir.join("tools.json"), config.to_string()).unwrap();
    dir
}

struct Ran {
    ok: bool,
    stdout: String,
    stderr: String,
    /// The calls the server got, in the order they came in.
    calls: Vec<String>,
    /// The most calls the server worked on at once.
    peak: usize,
}

fn read_log(dir: &Path) -> (Vec<String>, usize) {
    let log = std::fs::read_to_string(dir.join("calls.log")).unwrap_or_default();
    let mut calls = Vec::new();
    let mut peak = 0;
    for line in log.lines() {
        let mut words = line.splitn(3, ' ');
        if words.next() == Some("start") {
            peak = peak.max(words.next().unwrap().parse().unwrap());
            calls.push(words.next().unwrap().to_string());
        }
    }
    (calls, peak)
}

/// Runs `script`; `serial` asks one call after another.
fn run(dir: &Path, script: &str, flags: &[&str], serial: bool) -> Ran {
    std::fs::write(dir.join("main.ahs"), script).unwrap();
    let mut args = vec!["run", "--no-return-value", "--tools", "tools.json"];
    args.extend_from_slice(flags);
    args.push("main.ahs");
    let mut cmd = Command::new(EXE);
    cmd.args(&args)
        .current_dir(dir)
        .env_remove("AHSARE_TOOLS")
        .env_remove("AHSARE_TOOLS_PARALLEL");
    if serial {
        cmd.env("AHSARE_TOOLS_PARALLEL", "1");
    }
    let out = cmd.output().expect("run ahsare");
    let (calls, peak) = read_log(dir);
    Ran {
        ok: out.status.success(),
        stdout: String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"),
        stderr: String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n"),
        calls,
        peak,
    }
}

/// The report without its last line, which says how the calls were made and how long.
fn report(stderr: &str) -> String {
    stderr
        .lines()
        .filter(|l| !l.starts_with("tools: "))
        .collect::<Vec<_>>()
        .join("\n")
}

const LOOP: &str = "cs = tool(\"shop.list_customers\", {})\n\
                    n = 0\n\
                    for c in cs:\n    \
                        os = tool(\"shop.list_orders\", {\"customer\": c[\"id\"]})\n    \
                        n += os.len\n\
                    print(cs.len, n)\n";

#[test]
fn a_loops_reads_are_asked_for_several_at_a_time() {
    let dir = workdir("loop", "{}");
    let one = run(&dir, LOOP, &[], true);
    assert!(one.ok, "{}", one.stderr);
    assert_eq!(one.stdout, "24 60\n");
    assert_eq!(one.peak, 1);
    assert!(
        one.stderr.contains("tools: 25 tool calls, "),
        "{}",
        one.stderr
    );
    assert!(!one.stderr.contains("at a time"), "{}", one.stderr);

    let ahead = run(&dir, LOOP, &[], false);
    assert!(ahead.ok, "{}", ahead.stderr);
    assert_eq!(ahead.stdout, one.stdout);
    assert_eq!(ahead.calls.len(), 25, "no read more than the loop makes");
    // A server that works on several calls at once writes them down in any order.
    let sorted = |calls: &[String]| {
        let mut calls = calls.to_vec();
        calls.sort();
        calls
    };
    assert_eq!(sorted(&ahead.calls), sorted(&one.calls));
    assert!(
        (2..=8).contains(&ahead.peak),
        "the server worked on {} calls at once",
        ahead.peak
    );
    assert!(
        ahead.stderr.contains("tools: 25 tool calls, up to "),
        "{}",
        ahead.stderr
    );
    assert!(
        ahead.stderr.contains(" reads at a time, "),
        "{}",
        ahead.stderr
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_tools_file_sets_how_many_and_can_switch_it_off() {
    let dir = workdir("off", r#"{"parallel": 1}"#);
    let off = run(&dir, LOOP, &[], false);
    assert!(off.ok, "{}", off.stderr);
    assert_eq!((off.stdout.as_str(), off.peak), ("24 60\n", 1));
    let _ = std::fs::remove_dir_all(&dir);

    let dir = workdir("three", r#"{"parallel": 3}"#);
    let three = run(&dir, LOOP, &[], false);
    assert!(three.ok, "{}", three.stderr);
    assert_eq!(three.stdout, "24 60\n");
    assert!((2..=3).contains(&three.peak), "{}", three.peak);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_change_throws_away_what_was_read_before_it() {
    // Every pass reads a customer's notes and then writes one on the next customer, whose
    // notes the next pass reads: an answer from before the write would be one note short.
    let script = "cs = tool(\"shop.list_customers\", {\"city\": \"Izmir\"})\n\
                  ids = [c[\"id\"] for c in cs] + [\"C1\"]\n\
                  i = 0\n\
                  for c in cs:\n    \
                      notes = tool(\"shop.get_notes\", {\"customer\": c[\"id\"]})\n    \
                      i += 1\n    \
                      tool(\"shop.add_note\", {\"customer\": ids[i], \"text\": \"from {c[\"id\"]}\"})\n    \
                      print(c[\"id\"], notes)\n";
    let dir = workdir("change", "{}");
    let one = run(&dir, script, &["--writes", "allow"], true);
    let ahead = run(&dir, script, &["--writes", "allow"], false);
    assert!(one.ok && ahead.ok, "{}\n{}", one.stderr, ahead.stderr);
    assert!(one.stdout.contains("C5 [\"from C1\"]"), "{}", one.stdout);
    assert_eq!(ahead.stdout, one.stdout);
    assert_eq!(report(&ahead.stderr), report(&one.stderr));

    // Planned changes are not made, so reading ahead goes on, and the plan is the same.
    let one = run(&dir, script, &[], true);
    let ahead = run(&dir, script, &[], false);
    assert!(one.ok && ahead.ok, "{}\n{}", one.stderr, ahead.stderr);
    assert_eq!(ahead.stdout, one.stdout);
    assert_eq!(report(&ahead.stderr), report(&one.stderr));
    assert!(
        ahead.stderr.contains("planned, NOT carried out"),
        "{}",
        ahead.stderr
    );
    assert!(ahead.peak >= 2, "{}", ahead.peak);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn errors_limits_and_a_loop_that_ends_early_are_the_same() {
    // The fourth call fails and nothing handles it.
    let failing = "for i in 1..30:\n    \
                       os = tool(\"shop.list_orders\", {\"customer\": \"C{i + 21}\"})\n    \
                       print(i, os.len)\n";
    let dir = workdir("fail", "{}");
    let one = run(&dir, failing, &[], true);
    let ahead = run(&dir, failing, &[], false);
    assert!(!one.ok && !ahead.ok);
    assert!(one.stderr.contains("no customer `C25`"), "{}", one.stderr);
    assert_eq!(ahead.stdout, one.stdout);
    assert_eq!(report(&ahead.stderr), report(&one.stderr));
    let _ = std::fs::remove_dir_all(&dir);

    // The run's limit on calls holds for what is sent ahead too.
    let dir = workdir("limit", r#"{"max_calls": 10}"#);
    let one = run(&dir, LOOP, &[], true);
    let ahead = run(&dir, LOOP, &[], false);
    assert!(!one.ok && !ahead.ok);
    assert!(
        ahead
            .stderr
            .contains("the run made 10 tool calls, which is its limit"),
        "{}",
        ahead.stderr
    );
    assert_eq!(report(&ahead.stderr), report(&one.stderr));
    assert_eq!(ahead.calls.len(), 10, "{:?}", ahead.calls);
    let _ = std::fs::remove_dir_all(&dir);

    // A loop that stops after three passes leaves at most the window behind.
    let early = "n = 0\n\
                 for c in tool(\"shop.list_customers\", {}):\n    \
                     n += tool(\"shop.list_orders\", {\"customer\": c[\"id\"]}).len\n    \
                     if n > 4:\n        \
                         break\n\
                 print(n)\n";
    let dir = workdir("early", "{}");
    let one = run(&dir, early, &[], true);
    let ahead = run(&dir, early, &[], false);
    assert!(one.ok && ahead.ok, "{}\n{}", one.stderr, ahead.stderr);
    assert_eq!(ahead.stdout, one.stdout);
    // The loop goes over the call's own result, which is no name: nothing is announced.
    assert_eq!(ahead.calls, one.calls);
    assert_eq!(ahead.peak, 1);

    let early = early.replace(
        "for c in tool(\"shop.list_customers\", {}):",
        "cs = tool(\"shop.list_customers\", {})\nfor c in cs:",
    );
    let one = run(&dir, &early, &[], true);
    let ahead = run(&dir, &early, &[], false);
    assert!(one.ok && ahead.ok, "{}\n{}", one.stderr, ahead.stderr);
    assert_eq!(ahead.stdout, one.stdout);
    // The server may be stopped before it has written down the last of them.
    let more = ahead.calls.len() - one.calls.len();
    assert!(more <= 7, "{more} reads were not used");
    assert!(
        ahead.stderr.contains(" more read ahead and not used"),
        "{}",
        ahead.stderr
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_gateway_reads_ahead_too() {
    let dir = workdir("gateway", "{}");
    let mut child = Command::new(EXE)
        .args(["mcp", "--tools", "tools.json"])
        .current_dir(&dir)
        .env_remove("AHSARE_TOOLS_PARALLEL")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut ask = |id: u64, method: &str, params: serde_json::Value| -> serde_json::Value {
        let stdin = child.stdin.as_mut().unwrap();
        let msg =
            serde_json::json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        writeln!(stdin, "{msg}").unwrap();
        stdin.flush().unwrap();
        serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap()
    };
    ask(
        1,
        "initialize",
        serde_json::json!({"protocolVersion": "2025-06-18", "capabilities": {}}),
    );
    let answer = ask(
        2,
        "tools/call",
        serde_json::json!({"name": "ahsare_run", "arguments": {"code": LOOP}}),
    );
    let text = answer["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.starts_with("24 60\n[25 tool calls, up to "), "{text}");
    drop(child.stdin.take());
    let _ = child.wait();
    let (calls, peak) = read_log(&dir);
    assert_eq!(calls.len(), 25);
    assert!(peak >= 2, "{peak}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_read_that_follows_from_an_answer_is_sent_when_the_answer_is_in() {
    // The first order of each customer names the customer whose notes are read next.
    let script = "cs = tool(\"shop.list_customers\", {})\n\
                  n = 0\n\
                  for c in cs:\n    \
                      first = tool(\"shop.list_orders\", {\"customer\": c[\"id\"]})[0] else {\"customer\": \"C1\"}\n    \
                      notes = tool(\"shop.get_notes\", {\"customer\": first[\"customer\"]})\n    \
                      n += notes.len + 1\n\
                  print(n)\n";
    // Whether two `get_notes` calls were ever in the works together.
    let notes_together = |dir: &Path| {
        let log = std::fs::read_to_string(dir.join("calls.log")).unwrap_or_default();
        let mut open = 0;
        let mut most = 0;
        for line in log.lines() {
            let mut words = line.split(' ');
            match (words.next(), words.next(), words.next()) {
                (Some("start"), _, Some("get_notes")) => open += 1,
                (Some("end"), Some("get_notes"), _) => open -= 1,
                _ => {}
            }
            most = most.max(open);
        }
        most > 1
    };
    let dir = workdir("follow", "{}");
    let one = run(&dir, script, &[], true);
    assert!(one.ok, "{}", one.stderr);
    assert_eq!(one.stdout, "24\n");
    assert!(!notes_together(&dir));
    let ahead = run(&dir, script, &[], false);
    assert!(ahead.ok, "{}", ahead.stderr);
    assert_eq!(ahead.stdout, one.stdout);
    assert!(
        notes_together(&dir),
        "the notes were read one after another"
    );
    let sorted = |calls: &[String]| {
        let mut calls = calls.to_vec();
        calls.sort();
        calls
    };
    assert_eq!(sorted(&ahead.calls), sorted(&one.calls), "no read more");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_loop_that_changes_something_on_every_pass_stops_reading_ahead() {
    let script = "cs = tool(\"shop.list_customers\", {})\n\
                  for k in 0..3:\n    \
                      for c in cs:\n        \
                          os = tool(\"shop.list_orders\", {\"customer\": c[\"id\"]})\n        \
                          tool(\"shop.add_note\", {\"customer\": c[\"id\"], \"text\": \"{k}: {os.len}\"})\n\
                  print(tool(\"shop.get_notes\", {\"customer\": \"C2\"}))\n";
    let dir = workdir("cut", "{}");
    let one = run(&dir, script, &["--writes", "allow"], true);
    let ahead = run(&dir, script, &["--writes", "allow"], false);
    assert!(one.ok && ahead.ok, "{}\n{}", one.stderr, ahead.stderr);
    assert_eq!(one.stdout, "[\"0: 1\", \"1: 1\", \"2: 1\"]\n");
    assert_eq!(ahead.stdout, one.stdout);
    // The first pass of the first loop sent a window ahead; after that nothing was.
    let more = ahead.calls.len() - one.calls.len();
    assert!(more <= 7, "{more} reads were not used");
    let _ = std::fs::remove_dir_all(&dir);
}
