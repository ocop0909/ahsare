//! The MCP server and the CLI must describe the same program and the same build identically.

use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

fn ahsare(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ahsare"))
        .current_dir(dir)
        .args(args)
        .output()
        .expect("ahsare runs")
}

/// Sends `requests` to `ahsare mcp` (one per line) and returns the responses.
fn mcp(root: &Path, requests: &[Value]) -> Vec<Value> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_ahsare"))
        .arg("mcp")
        .env("AHSARE_MCP_ROOT", root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("ahsare mcp starts");
    {
        let mut stdin = child.stdin.take().unwrap();
        for r in requests {
            writeln!(stdin, "{r}").unwrap();
        }
    }
    let out = child.wait_with_output().unwrap();
    String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn ids(report: &Value) -> Vec<String> {
    report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["id"].as_str().unwrap().to_string())
        .collect()
}

fn project(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ahsare_mcp_cli_{name}_{}", std::process::id()));
    std::fs::create_dir_all(dir.join("lib")).unwrap();
    std::fs::write(
        dir.join("lib/geo.ahs"),
        "fn alan(x):\n    return x * nope\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("main.ahs"),
        "al \"lib/geo\"\nprint(geo.alan(2))\nprint(zz)\n",
    )
    .unwrap();
    dir
}

#[test]
fn cli_and_mcp_give_the_same_diagnostic_ids_from_any_directory() {
    let dir = project("ids");
    let local = ahsare(&dir, &["check", "main.ahs", "--json"]);
    let local: Value = serde_json::from_slice(&local.stdout).unwrap();
    let expected = ids(&local);
    assert_eq!(expected.len(), 3, "{local}");

    // The same program by its absolute path, from another directory.
    let abs = dir.join("main.ahs");
    let elsewhere = ahsare(
        &std::env::temp_dir(),
        &["check", abs.to_str().unwrap(), "--json"],
    );
    let elsewhere: Value = serde_json::from_slice(&elsewhere.stdout).unwrap();
    assert_eq!(ids(&elsewhere), expected);

    let source = std::fs::read_to_string(&abs).unwrap();
    let responses = mcp(
        &dir,
        &[
            json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {
                "name": "ahsare_check_program", "arguments": {"path": "main.ahs"}}}),
            json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {
                "name": "ahsare_check_program", "arguments": {"source": "print(zz)\n"}}}),
        ],
    );
    let by_path = &responses[0]["result"]["structuredContent"];
    assert_eq!(ids(by_path), expected, "{by_path}");
    let by_source = &responses[1]["result"]["structuredContent"];
    let cli_single = {
        let d = std::env::temp_dir().join(format!("ahsare_mcp_cli_single_{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("main.ahs"), "print(zz)\n").unwrap();
        let out = ahsare(&d, &["check", "main.ahs", "--json"]);
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };
    assert_eq!(ids(by_source), ids(&cli_single));
    assert!(source.contains("zz"));
}

#[test]
fn version_json_and_mcp_capabilities_name_the_same_build() {
    let dir = project("caps");
    let line = String::from_utf8(ahsare(&dir, &["version"]).stdout).unwrap();
    let out = ahsare(&dir, &["version", "--json"]);
    assert!(out.status.success());
    let caps: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(caps["schema"], "ahsare.capabilities.v1");
    let commit = caps["commit"].as_str().unwrap();
    assert!(
        line.contains(&format!("(commit {commit})")),
        "{line} vs {commit}"
    );
    let responses = mcp(
        &dir,
        &[
            json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {
            "name": "ahsare_capabilities", "arguments": {}}}),
        ],
    );
    let served = &responses[0]["result"]["structuredContent"];
    assert_eq!(served["commit"], caps["commit"]);
    assert_eq!(served["check_report_version"], caps["check_report_version"]);
    assert_eq!(served["engines"]["jit"], caps["engines"]["jit"]);

    let bad = ahsare(&dir, &["version", "--yaml"]);
    assert!(!bad.status.success());
}

#[test]
fn compact_context_and_delta_are_read_only() {
    let dir = project("context");
    let source = "fn free(amount: Int) -> Bool:\n    return amount >= 500\n";
    std::fs::write(dir.join("shop.ahs"), source).unwrap();
    let request = |args: Value| json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"ahsare_context","arguments":args}});
    let answers = mcp(
        &dir,
        &[
            request(json!({"path":"shop.ahs","function":"free"})),
            request(json!({"path":"shop.ahs","function":"free","test":"amount>=500","new":300})),
            request(json!({"path":"../shop.ahs","function":"free"})),
            request(json!({"path":"shop.ahs","function":"free","bytes":10})),
        ],
    );
    let local = ahsare(&dir, &["context", "shop.ahs", "free"]);
    assert!(local.status.success());
    assert_eq!(
        answers[0]["result"]["content"][0]["text"],
        String::from_utf8(local.stdout).unwrap().trim()
    );
    assert!(answers[1]["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("[300,499]"));
    for r in &answers[2..] {
        assert_eq!(r["result"]["isError"], true);
    }
    assert_eq!(
        std::fs::read_to_string(dir.join("shop.ahs")).unwrap(),
        source
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mcp_ids_match_cli_and_scope_transitive_calls_to_the_root() {
    let dir = project("address");
    let source = "# @id S1\nfn free(n: Int) -> Bool:\n    return n >= 500\n";
    std::fs::write(dir.join("lib/shop.ahs"), source).unwrap();
    std::fs::write(dir.join(".ignored.ahs"), source).unwrap();
    std::fs::write(dir.join("credentials.ahs"), source).unwrap();
    std::fs::write(dir.join("lib/geo.ahs"), "import \"shop\" as rates\n# @id C2\nfn cost(n: Int) -> Bool:\n    return rates.free(n)\n").unwrap();
    std::fs::write(dir.join("main.ahs"), "import \"lib/geo\"\nfn order(n: Int) -> Bool:\n    return cost(n)\n").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(dir.join("lib/shop.ahs"), dir.join("link.ahs")).unwrap();
    let request = |args: Value| json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"ahsare_context","arguments":args}});
    let answers = mcp(&dir, &[
        request(json!({"id":"C2"})),
        request(json!({"id":"S1","impact":true})),
        request(json!({"id":"S1","test":"n>=500","new":300})),
        request(json!({"id":"S1","path":"lib/shop.ahs"})),
        request(json!({"id":"S1","impact":true,"bytes":3})),
        request(json!({"id":"../shop"})),
        request(json!({"id":"S1","test":"n>=500","new":300,"apply":true})),
    ]);
    let local = ahsare(&dir, &["context", "@id:C2"]);
    assert!(local.status.success());
    assert_eq!(answers[0]["result"]["content"][0]["text"], String::from_utf8(local.stdout).unwrap().trim());
    assert_eq!(answers[1]["result"]["content"][0]["text"], "lib/shop.ahs:2 free unchecked=0 review=lib/geo.ahs:cost,main.ahs:order");
    assert!(answers[2]["result"]["content"][0]["text"].as_str().unwrap().contains("[300,499]"));
    for r in &answers[3..] {
        assert_eq!(r["result"]["isError"], true, "{r}");
    }
    assert_eq!(std::fs::read_to_string(dir.join("lib/shop.ahs")).unwrap(), source);
    std::fs::write(dir.join("dup.ahs"), source).unwrap();
    let dup = mcp(&dir, &[request(json!({"id":"S1"}))]);
    assert_eq!(dup[0]["result"]["content"][0]["text"], "E_AMBIGUOUS");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn preserve_previews_match_cli_and_never_ignore_the_policy() {
    let dir = project("preserve");
    let source = "# @id F82\nfn free(premium: Bool, amount: Int) -> Bool:\n    return premium and amount >= 500\n";
    std::fs::write(dir.join("shop.ahs"), source).unwrap();
    let request = |args: Value| json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"ahsare_context","arguments":args}});
    let spec = "premium=true,amount=300..499=>true";
    let answers = mcp(&dir, &[
        request(json!({"id":"F82","test":"amount>=500","new":300,"preserve":spec})),
        request(json!({"path":"shop.ahs","function":"free","test":"amount>=500","new":300,"preserve":spec})),
        request(json!({"id":"F82","test":"amount>=500","new":300,"preserve":"same"})),
        request(json!({"id":"F82","preserve":spec})),
        request(json!({"id":"F82","test":"amount>=500","new":300,"preserve":false})),
        request(json!({"id":"F82","test":"amount>=500","new":300,"preserve":spec,"bytes":8})),
    ]);
    let local = ahsare(&dir, &["delta", "shop.ahs", "free", "amount>=500", "300", "--preserve", spec]);
    assert!(local.status.success());
    let reply = String::from_utf8(local.stdout).unwrap();
    assert!(reply.contains("preserve=proved"));
    assert_eq!(answers.len(), 6);
    for answer in &answers[..2] {
        assert_eq!(answer["result"]["content"][0]["text"], reply.trim());
    }
    for answer in &answers[2..] {
        assert_eq!(answer["result"]["isError"], true, "{answer}");
    }
    assert!(answers[2]["result"]["content"][0]["text"].as_str().unwrap().contains("E_PRESERVE"));
    assert_eq!(std::fs::read_to_string(dir.join("shop.ahs")).unwrap(), source);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn caller_checks_share_the_cli_preview_and_mcp_cannot_record_cases() {
    let dir = project("caller");
    let source = "# @id S1\nfn free(premium: Bool, amount: Int) -> Bool:\n    return premium and amount >= 500\n";
    std::fs::write(dir.join("lib/geo.ahs"), source).unwrap();
    std::fs::write(dir.join("main.ahs"), "import \"lib/geo\" as rates\n# @id VIP\nfn order(n: Int) -> Bool:\n    return rates.free(true, n)\n").unwrap();
    let request = |args: Value| json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"ahsare_context","arguments":args}});
    let answers = mcp(
        &dir,
        &[
            request(
                json!({"id":"S1","test":"amount>=500","new":300,"callers":[{"id":"VIP","preserve":"n=300..499=>true"}]}),
            ),
            request(
                json!({"id":"S1","test":"amount>=500","new":300,"callers":[{"id":"VIP","preserve":"same"}]}),
            ),
            request(json!({"id":"S1","test":"amount>=500","new":300,"callers":[] })),
            request(
                json!({"id":"S1","test":"amount>=500","new":300,"preserve":"same","remember":true}),
            ),
            request(json!({"id":"S1","callers":[{"id":"VIP","preserve":"same"}]})),
        ],
    );
    let local = ahsare(
        &dir,
        &[
            "delta",
            "@id:S1",
            "amount>=500",
            "300",
            "--caller",
            "@id:VIP",
            "n=300..499=>true",
        ],
    );
    assert!(local.status.success(), "{local:?}");
    assert_eq!(answers.len(), 5);
    assert_eq!(
        answers[0]["result"]["content"][0]["text"],
        String::from_utf8(local.stdout).unwrap().trim()
    );
    assert!(answers[1]["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("caller=@id:VIP"));
    for r in &answers[1..] {
        assert_eq!(r["result"]["isError"], true, "{r}");
    }
    assert_eq!(
        std::fs::read_to_string(dir.join("lib/geo.ahs")).unwrap(),
        source
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn draft_choices_are_read_only_and_match_cli() {
    let dir = project("choices");
    let source = "fn free(n: Int) -> Bool:\n    return n >= 300\n# @id S1\nfn ship(total: Int) -> Bool:\n    return ?\n";
    std::fs::write(dir.join("shop.ahs"), source).unwrap();
    let request = |args: Value| json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"ahsare_context","arguments":args}});
    let answers = mcp(
        &dir,
        &[
            request(json!({"id":"S1","choices":"list"})),
            request(json!({"source":source,"choices":"schema","cases":["total=300=>true"]})),
            request(json!({"id":"S1","choices":"list","bytes":2})),
            request(json!({"id":"S1","source":source,"choices":"list"})),
            request(json!({"id":"S1","choices":"list","cases":[1]})),
            request(json!({"id":"S1","choices":"list","impact":true})),
            request(json!({"id":"S1","choices":"list","test":"n>=300","new":301})),
            request(json!({"source":source,"cases":[]})),
        ],
    );
    assert_eq!(answers.len(), 8);
    let local = ahsare(&dir, &["choices", "shop.ahs"]);
    assert!(local.status.success(), "{local:?}");
    assert_eq!(String::from_utf8(local.stdout).unwrap(), "free(total)\n");
    assert_eq!(answers[0]["result"]["content"][0]["text"], "free(total)");
    let schema: Value =
        serde_json::from_str(answers[1]["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(schema, json!({"type":"string","enum":["free(total)"]}));
    for r in &answers[2..] {
        assert_eq!(r["result"]["isError"], true, "{r}");
    }
    assert_eq!(
        std::fs::read_to_string(dir.join("shop.ahs")).unwrap(),
        source
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn inference_matches_cli_and_never_emits_an_ambiguous_enum() {
    let dir = project("inference");
    let src = "# @id S1\nfn ship(total: Int) -> Bool:\n    return ?\n";
    std::fs::write(dir.join("shop.ahs"), src).unwrap();
    let request = |args: Value| json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"ahsare_context","arguments":args}});
    let table = "total;299=>false;301=>true";
    let answers = mcp(
        &dir,
        &[
            request(json!({"id":"S1","choices":"list","infer":true,"table":table})),
            request(
                json!({"source":src,"choices":"schema","infer":true,"table":table,"cases":["total=300=>true"]}),
            ),
            request(json!({"id":"S1","choices":"schema","infer":true,"table":table})),
            request(json!({"id":"S1","infer":true})),
            request(json!({"id":"S1","choices":"list","infer":"true"})),
            request(json!({"id":"S1","choices":"list","table":true})),
            request(json!({"id":"S1","choices":"list","infer":true,"table":table,"bytes":3})),
        ],
    );
    assert_eq!(answers.len(), 7);
    assert_eq!(answers[0]["result"]["content"][0]["text"], "ask total=300");
    let local = ahsare(
        &dir,
        &[
            "choices",
            "shop.ahs",
            "--infer",
            "--table",
            table,
            "--case",
            "total=300=>true",
            "--schema",
        ],
    );
    assert!(local.status.success(), "{local:?}");
    assert_eq!(
        answers[1]["result"]["content"][0]["text"],
        String::from_utf8(local.stdout).unwrap().trim()
    );
    assert_eq!(
        answers[2]["result"]["content"][0]["text"],
        "E_AMBIGUOUS ask total=300"
    );
    for r in &answers[2..] {
        assert_eq!(r["result"]["isError"], true, "{r}");
    }
    assert_eq!(std::fs::read_to_string(dir.join("shop.ahs")).unwrap(), src);
    std::fs::remove_dir_all(dir).unwrap();
}
