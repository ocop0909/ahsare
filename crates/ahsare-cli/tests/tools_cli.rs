//! Tool scripts from the command line (docs/DESIGN_V13.md), against the demo server the
//! command itself carries (`ahsare mcp --demo`): listing the tools, checking a script's calls
//! before it runs, planning and applying changes, the sandbox, the limits, and the gateway
//! `ahsare mcp --tools` that shows two tools in place of the server's own.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const EXE: &str = env!("CARGO_BIN_EXE_ahsare");

/// A fresh directory with a tools file `tools.json` that names the demo server `shop`.
fn workdir(name: &str, own: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ahsare_tools_cli_{}_{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let config = serde_json::json!({
        "mcpServers": {"shop": {"command": EXE, "args": ["mcp", "--demo"]}},
        "ahsare": serde_json::from_str::<serde_json::Value>(own).unwrap(),
    });
    std::fs::write(dir.join("tools.json"), config.to_string()).unwrap();
    dir
}

fn ahsare(dir: &Path, args: &[&str]) -> Output {
    Command::new(EXE)
        .args(args)
        .current_dir(dir)
        .env_remove("AHSARE_TOOLS")
        .output()
        .expect("run ahsare")
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).replace("\r\n", "\n")
}

fn run(dir: &Path, script: &str, flags: &[&str]) -> (bool, String, String) {
    std::fs::write(dir.join("main.ahs"), script).unwrap();
    let mut args = vec!["run", "--no-return-value", "--tools", "tools.json"];
    args.extend_from_slice(flags);
    args.push("main.ahs");
    let out = ahsare(dir, &args);
    (out.status.success(), text(&out.stdout), text(&out.stderr))
}

#[test]
fn the_tools_are_listed_as_signatures() {
    let dir = workdir("list", "{}");
    let out = ahsare(&dir, &["tools", "tools.json"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let listed = text(&out.stdout);
    let lines: Vec<&str> = listed.lines().collect();
    assert_eq!(lines.len(), 4, "{listed}");
    assert!(lines[0]
        .starts_with("shop.add_note {customer: String, text: String}  # CHANGES. Writes a note"));
    assert!(lines[3].starts_with(
        "shop.list_orders {customer: String, status?: \"paid\"|\"open\"|\"refunded\"}  # Lists the orders of one customer."
    ));
    // A query shows the few tools that match in full, with the notes on their arguments.
    let out = ahsare(&dir, &["tools", "tools.json", "orders"]);
    let detail = text(&out.stdout);
    assert!(
        detail.contains("  customer: A customer id such as C7"),
        "{detail}"
    );
    assert!(!detail.contains("add_note"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The program of `ahsare tools --guide` prints what the page says.
#[test]
fn the_guide_program_prints_what_the_guide_says() {
    let dir = workdir("guide", "{}");
    let page = text(&ahsare(&dir, &["tools", "--guide"]).stdout);
    let body = page
        .split_once("```ahsare\n")
        .and_then(|(_, rest)| rest.split_once("```"))
        .map(|(body, _)| body)
        .expect("the guide has one program");
    let (code, expected) = body.split_once("# output:\n").expect("an output list");
    let expected: Vec<&str> = expected
        .lines()
        .map(|l| l.strip_prefix("# ").unwrap_or(l))
        .collect();
    let (ok, stdout, stderr) = run(&dir, code, &[]);
    assert!(ok, "{stderr}");
    assert_eq!(stdout.lines().collect::<Vec<_>>(), expected);
    // Its last line calls a tool that changes something: planned, not carried out.
    assert!(
        stderr.contains("planned, NOT carried out: 1 change(s)\n1. shop.add_note {\"customer\":\"C10\",\"text\":\"top customer\"}"),
        "{stderr}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn calls_that_do_not_fit_the_tools_stop_the_script_before_it_runs() {
    let dir = workdir("fit", "{}");
    let (ok, stdout, stderr) = run(
        &dir,
        "print(\"started\")\n\
         a = tool(\"shop.list_order\", {\"customer\": \"C1\"})\n\
         b = tool(\"shop.list_orders\", {\"custmer\": \"C1\", \"status\": 3})\n\
         c = tool(\"shop.add_note\", {\"customer\": \"C1\", \"text\": \"x\"})\n",
        &[],
    );
    assert!(!ok);
    assert_eq!(stdout, "", "nothing ran");
    assert!(stderr.contains("line 2: there is no tool `shop.list_order`; closest: `shop.list_orders {customer: String"), "{stderr}");
    assert!(
        stderr.contains(
            "line 3: `shop.list_orders` has no argument `custmer` (did you mean `customer`?)"
        ),
        "{stderr}"
    );
    assert!(stderr.contains("line 3: `shop.list_orders`: `status` is \"paid\"|\"open\"|\"refunded\", and the call gives an Int"), "{stderr}");
    assert!(
        stderr.contains("line 3: `shop.list_orders` needs `customer`"),
        "{stderr}"
    );
    assert!(
        stderr.contains("nothing ran: these calls do not fit the tools"),
        "{stderr}"
    );

    // A name the script builds while it runs is checked at the call, and can be handled.
    let (ok, stdout, stderr) = run(
        &dir,
        "name = \"shop.\" + \"nope\"\nprint(tool(name, {}) else \"no such tool\")\n\
         print(tool(\"shop.list_orders\", {\"customer\": \"C99\"}) else \"no such customer\")\n",
        &[],
    );
    assert!(ok, "{stderr}");
    assert_eq!(stdout, "no such tool\nno such customer\n");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn changes_are_planned_first_and_applied_exactly() {
    let dir = workdir("plan", "{}");
    let script = "for c in tool(\"shop.list_customers\", {\"city\": \"Bursa\"})[0..2]:\n    \
                  tool(\"shop.add_note\", {\"customer\": c[\"id\"], \"text\": \"called\"})\n\
                  print(tool(\"shop.get_notes\", {\"customer\": \"C3\"}))\n";
    let (ok, stdout, stderr) = run(&dir, script, &["--plan", "plan.json"]);
    assert!(ok, "{stderr}");
    assert_eq!(stdout, "[]\n", "a planned change is not made");
    assert!(
        stderr.contains("planned, NOT carried out: 2 change(s)"),
        "{stderr}"
    );
    assert!(
        stderr.contains("1. shop.add_note {\"customer\":\"C3\",\"text\":\"called\"}"),
        "{stderr}"
    );
    assert!(stderr.contains("tools: 4 tool calls"), "{stderr}");
    assert!(dir.join("plan.json").exists());

    let (ok, stdout, stderr) = run(&dir, script, &["--apply", "plan.json"]);
    assert!(ok, "{stderr}");
    assert_eq!(stdout, "[\"called\"]\n");
    assert!(stderr.contains("2 change(s) made"), "{stderr}");

    // Another script cannot use the plan.
    let other = script.replace("called", "visited");
    let (ok, stdout, stderr) = run(&dir, &other, &["--apply", "plan.json"]);
    assert!(!ok);
    assert_eq!(stdout, "");
    assert!(
        stderr.contains("the script is not the one the plan was made from"),
        "{stderr}"
    );

    // A plan whose changes differ from what the script now does stops at the first difference.
    let plan = std::fs::read_to_string(dir.join("plan.json")).unwrap();
    std::fs::write(dir.join("plan.json"), plan.replace("\"C3\"", "\"C4\"")).unwrap();
    let (ok, stdout, stderr) = run(&dir, script, &["--apply", "plan.json"]);
    assert!(!ok);
    assert_eq!(stdout, "");
    assert!(
        stderr.contains("Tool run stopped: change 1 of this run is `shop.add_note`"),
        "{stderr}"
    );
    assert!(
        stderr.contains("0 change(s)") || !stderr.contains("change(s) made"),
        "{stderr}"
    );

    // `--writes allow` makes them at once, `--writes deny` stops at the first.
    let (ok, stdout, _) = run(&dir, script, &["--writes", "allow"]);
    assert!(ok);
    assert_eq!(stdout, "[\"called\"]\n");
    let (ok, stdout, stderr) = run(&dir, script, &["--writes", "deny"]);
    assert!(!ok);
    assert_eq!(stdout, "");
    assert!(
        stderr.contains("`shop.add_note` changes something, and this run may only read"),
        "{stderr}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_sandboxed_run_has_no_files_and_a_limited_number_of_calls() {
    let dir = workdir("sandbox", r#"{"max_calls": 3}"#);
    std::fs::write(dir.join("data.txt"), "private").unwrap();
    std::fs::write(dir.join("lib.ahs"), "fn two():\n    return 2\n").unwrap();

    let (ok, stdout, _) = run(&dir, "print(file_read(\"data.txt\"))\n", &[]);
    assert!(ok, "without --sandbox a script reads files as before");
    assert_eq!(stdout, "private\n");
    let (ok, stdout, stderr) = run(&dir, "print(file_read(\"data.txt\"))\n", &["--sandbox"]);
    assert!(!ok);
    assert_eq!(stdout, "");
    assert!(
        stderr.contains("this run has no file access (sandbox)"),
        "{stderr}"
    );
    let (ok, _, stderr) = run(&dir, "file_write(\"made.txt\", \"x\")\n", &["--sandbox"]);
    assert!(!ok, "{stderr}");
    assert!(!dir.join("made.txt").exists());
    let (ok, _, stderr) = run(&dir, "import \"lib\"\nprint(two())\n", &["--sandbox"]);
    assert!(!ok);
    assert!(stderr.contains("it cannot import"), "{stderr}");
    let (ok, stdout, _) = run(&dir, "import \"lib\"\nprint(two())\n", &[]);
    assert!(ok);
    assert_eq!(stdout, "2\n");

    // The fourth call is over the limit; neither `else` nor `try` takes that.
    let (ok, stdout, stderr) = run(
        &dir,
        "n = 0\nfor i in 0..10:\n    try:\n        x = tool(\"shop.list_customers\") else []\n        n += 1\n    except e:\n        n += 100\nprint(n)\n",
        &["--sandbox"],
    );
    assert!(!ok);
    assert_eq!(stdout, "");
    assert!(
        stderr.contains("Tool run stopped: the run made 3 tool calls, which is its limit"),
        "{stderr}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// One MCP session with the gateway.
struct Gateway {
    child: std::process::Child,
    stdin: std::process::ChildStdin,
    stdout: BufReader<std::process::ChildStdout>,
    id: u64,
}

impl Gateway {
    fn start(dir: &Path) -> Self {
        let mut child = Command::new(EXE)
            .args(["mcp", "--tools", "tools.json"])
            .current_dir(dir)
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
        };
        let hello = gateway.request(
            "initialize",
            serde_json::json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "0"}}),
        );
        assert_eq!(hello["serverInfo"]["name"], "ahsare-tools");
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

    /// The text of a tool's answer and whether it is an error.
    fn call(&mut self, name: &str, args: serde_json::Value) -> (String, bool) {
        let result = self.request(
            "tools/call",
            serde_json::json!({"name": name, "arguments": args}),
        );
        (
            result["content"][0]["text"]
                .as_str()
                .unwrap_or("")
                .replace("\r\n", "\n"),
            result["isError"].as_bool().unwrap_or(false),
        )
    }

    fn run(&mut self, code: &str) -> (String, bool) {
        self.call("ahsare_run", serde_json::json!({ "code": code }))
    }
}

impl Drop for Gateway {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn the_gateway_shows_two_tools_and_runs_scripts_behind_them() {
    let dir = workdir(
        "gateway",
        r#"{"run_timeout_s": 3, "max_output_bytes": 300}"#,
    );
    let mut gw = Gateway::start(&dir);
    let tools = gw.request("tools/list", serde_json::json!({}));
    let names: Vec<&str> = tools["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["ahsare_tools", "ahsare_run"]);

    let (listing, is_error) = gw.call("ahsare_tools", serde_json::json!({}));
    assert!(!is_error);
    assert!(
        listing.starts_with("# Ahsare tool scripts"),
        "the guide comes first"
    );
    assert!(
        listing.contains("\nshop.get_notes {customer: String}  # The notes written on a customer"),
        "{listing}"
    );
    let (found, _) = gw.call("ahsare_tools", serde_json::json!({"query": "oldest"}));
    assert!(
        found.starts_with("shop.get_notes {customer: String}\n"),
        "{found}"
    );

    // Reads run at once; only what the script prints comes back, with one line about the run.
    let (out, is_error) = gw.run(
        "paid = 0\nfor c in tool(\"shop.list_customers\", {\"city\": \"Izmir\"}):\n    \
         paid += (tool(\"shop.list_orders\", {\"customer\": c[\"id\"], \"status\": \"paid\"})).len\nprint(\"paid orders:\", paid)\n",
    );
    assert!(!is_error, "{out}");
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines[0], "paid orders: 14");
    assert!(lines[1].starts_with("[10 tool calls, "), "{out}");

    // A change is planned, then applied by its id; the server behind keeps running, so a
    // later script sees it.
    let change =
        "n = tool(\"shop.add_note\", {\"customer\": \"C2\", \"text\": \"hello\"})\nprint(n)\n";
    let (planned, is_error) = gw.run(change);
    assert!(!is_error, "{planned}");
    assert!(planned.starts_with("()\n--- planned, NOT carried out: 1 change(s) ---\n1. shop.add_note {\"customer\":\"C2\",\"text\":\"hello\"}\n"), "{planned}");
    let id = planned
        .split("\"apply\": \"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .expect("a plan id")
        .to_string();
    let (none_yet, _) = gw.run("print(tool(\"shop.get_notes\", {\"customer\": \"C2\"}))\n");
    assert!(none_yet.starts_with("[]\n"), "{none_yet}");
    let (other, is_error) = gw.call(
        "ahsare_run",
        serde_json::json!({"code": "print(1)\n", "apply": id}),
    );
    assert!(is_error);
    assert!(other.contains("was made from other code"), "{other}");
    let (applied, is_error) = gw.call(
        "ahsare_run",
        serde_json::json!({"code": change, "apply": id}),
    );
    assert!(!is_error, "{applied}");
    assert!(
        applied.starts_with("1\n--- 1 of 1 approved change(s) made ---\n"),
        "{applied}"
    );
    let (now, _) = gw.run("print(tool(\"shop.get_notes\", {\"customer\": \"C2\"}))\n");
    assert!(now.starts_with("[\"hello\"]\n"), "{now}");
    let (unknown, is_error) = gw.call(
        "ahsare_run",
        serde_json::json!({"code": change, "apply": "p0000"}),
    );
    assert!(is_error);
    assert!(unknown.contains("there is no plan `p0000`"), "{unknown}");

    // The checks before a run, the sandbox, the output limit and the time limit.
    let (unfit, is_error) = gw.run("tool(\"shop.remove_customer\", {\"id\": \"C1\"})\n");
    assert!(is_error);
    assert!(
        unfit.contains("line 1: there is no tool `shop.remove_customer`"),
        "{unfit}"
    );
    let (closed, is_error) = gw.run("print(file_read(\"tools.json\"))\n");
    assert!(is_error);
    assert!(
        closed.contains("this run has no file access (sandbox)"),
        "{closed}"
    );
    assert!(
        closed.contains("--> script.ahs:1"),
        "the report names the script, not a temporary path: {closed}"
    );
    let (long, is_error) = gw.run("for c in tool(\"shop.list_customers\"): print(c)\n");
    assert!(!is_error);
    assert!(long.contains("… output cut at 300 bytes"), "{long}");
    let (failed, is_error) = gw.run("print(\"before\")\nxs = [1]\nprint(xs[3])\n");
    assert!(is_error);
    assert!(
        failed.starts_with("before\nerror: List index 3 out of bounds"),
        "{failed}"
    );
    assert!(
        failed.contains("= fix:"),
        "the repair line of an ordinary run: {failed}"
    );
    let (silent, _) = gw.run("x = 1\n");
    assert!(
        silent.starts_with("(the script printed nothing"),
        "{silent}"
    );
    let (stopped, is_error) =
        gw.run("i = 0\nwhile true:\n    j = 0\n    while j < 9000000: j += 1\n    i += 1\n");
    assert!(is_error);
    assert!(
        stopped.starts_with("error: the script was stopped after 3 s"),
        "{stopped}"
    );
    // The gateway is still there after a stopped script.
    let (after, is_error) = gw.run("print(1 + 1)\n");
    assert!(!is_error);
    assert!(after.starts_with("2\n"), "{after}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_run_without_a_tools_file_is_as_before() {
    let dir = workdir("plain", "{}");
    std::fs::write(
        dir.join("main.ahs"),
        "fn tool(a, b):\n    return a * b\nprint(tool(6, 7))\n",
    )
    .unwrap();
    let out = ahsare(&dir, &["run", "--no-return-value", "main.ahs"]);
    assert!(out.status.success());
    assert_eq!(text(&out.stdout), "42\n");
    assert_eq!(text(&out.stderr), "");
    std::fs::write(
        dir.join("main.ahs"),
        "print(tool(\"shop.list_customers\"))\n",
    )
    .unwrap();
    let out = ahsare(&dir, &["run", "--no-return-value", "main.ahs"]);
    assert!(!out.status.success());
    assert!(text(&out.stderr).contains("no tools are connected"));
    let out = ahsare(&dir, &["run", "--plan", "p.json", "main.ahs"]);
    assert!(!out.status.success());
    assert!(text(&out.stderr).contains("need a tools file"));
    let _ = std::fs::remove_dir_all(&dir);
}
