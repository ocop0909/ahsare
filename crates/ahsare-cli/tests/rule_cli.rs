//! `ahsare rule dedup` through the real binary: questions from examples, a decision as a small
//! JSON edit, and an emitted program that passes `ahsare verify` on its own cases.

use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn ahsare(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ahsare"))
        .current_dir(dir)
        .args(args)
        .output()
        .expect("ahsare runs")
}

fn json(out: &Output) -> Value {
    serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
        panic!(
            "stdout is not JSON ({e}): {}\nstderr: {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    })
}

fn workdir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ahsare_rule_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

const EXAMPLES: &str = r#"{"operation": "deduplicate", "key": "event_id", "clock": "event_time_ms",
  "window_ms": 100, "examples": [{"input": [0, 40, 160], "output": [0, 160]}]}"#;

fn decision(anchor: &str, late: &str) -> String {
    json!({"operation": "deduplicate", "key": "event_id", "clock": "event_time_ms",
           "accept_when_elapsed_ms_at_least": 100, "anchor": anchor, "scope": "per_key",
           "late_event": late})
    .to_string()
}

#[test]
fn from_examples_to_a_verified_program() {
    let dir = workdir("flow");
    std::fs::write(dir.join("examples.json"), EXAMPLES).unwrap();

    // 1. The examples leave decisions open: one question each, and a draft.
    let out = ahsare(&dir, &["rule", "dedup", "examples.json"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let r = json(&out);
    let asked: Vec<&str> = r["questions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|q| q["decision"].as_str().unwrap())
        .collect();
    assert_eq!(asked, ["boundary", "anchor", "scope"]);
    assert_eq!(r["late_event"]["status"], "unresolved");

    // 2. Emitting needs every decision but the late event.
    std::fs::write(dir.join("open.json"), decision("unresolved", "unresolved")).unwrap();
    let out = ahsare(
        &dir,
        &[
            "rule",
            "dedup",
            "examples.json",
            "--decision",
            "open.json",
            "--emit",
            "out",
        ],
    );
    assert!(!out.status.success());
    assert_eq!(json(&out)["open"], json!(["anchor"]));
    assert!(!dir.join("out").exists());

    // 3. A decision that contradicts an example is refused with the example.
    let wrong = json!({"operation": "deduplicate", "key": "event_id", "clock": "event_time_ms",
        "window_ms": 100, "boundary": "at_least", "anchor": "last_seen", "scope": "global", "late_event": "drop"});
    std::fs::write(dir.join("examples2.json"), r#"{"operation": "deduplicate", "key": "event_id",
      "clock": "event_time_ms", "window_ms": 100, "examples": [{"input": [0, 60, 120], "output": [0, 120]}]}"#).unwrap();
    std::fs::write(dir.join("wrong.json"), wrong.to_string()).unwrap();
    let out = ahsare(
        &dir,
        &[
            "rule",
            "dedup",
            "examples2.json",
            "--decision",
            "wrong.json",
        ],
    );
    assert!(!out.status.success());
    let r = json(&out);
    assert_eq!(r["contradicted"][0]["decision_gives"], json!(["a@0"]));

    // 4. A complete decision emits a program that passes verify on its cases.
    std::fs::write(
        dir.join("decision.json"),
        decision("last_accepted", "unresolved"),
    )
    .unwrap();
    let out = ahsare(
        &dir,
        &[
            "rule",
            "dedup",
            "examples.json",
            "--decision",
            "decision.json",
            "--emit",
            "out",
        ],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let out_dir = dir.join("out");
    for f in ["dedup.ahs", "cases.json", "decision.json", "EXPLANATION.md"] {
        assert!(out_dir.join(f).exists(), "{f}");
    }
    let explain = std::fs::read_to_string(out_dir.join("EXPLANATION.md")).unwrap();
    assert!(explain.contains("Open decision"), "{explain}");
    let cases: Value =
        serde_json::from_str(&std::fs::read_to_string(out_dir.join("cases.json")).unwrap())
            .unwrap();
    let late = cases["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "late event")
        .unwrap();
    assert_eq!(
        late["error"], "event 2 is late",
        "an unresolved late event stops the program"
    );
    let out = ahsare(&out_dir, &["verify", "dedup.ahs", "--cases", "cases.json"]);
    let v = json(&out);
    assert!(out.status.success() && v["ok"] == true, "{v}");
    assert_eq!(
        v["counts"]["passed"],
        cases["cases"].as_array().unwrap().len(),
        "{v}"
    );

    // 5. Changing one decision previews the cases whose output changes, then verifies again.
    std::fs::write(dir.join("decision.json"), decision("last_seen", "drop")).unwrap();
    let out = ahsare(
        &dir,
        &[
            "rule",
            "dedup",
            "examples.json",
            "--decision",
            "decision.json",
            "--emit",
            "out",
        ],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let changed: Vec<String> = json(&out)["changed_cases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["case"].as_str().unwrap().to_string())
        .collect();
    assert!(
        changed.contains(&"decides anchor".to_string()),
        "{changed:?}"
    );
    assert!(changed.contains(&"late event".to_string()), "{changed:?}");
    let out = ahsare(&out_dir, &["verify", "dedup.ahs", "--cases", "cases.json"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    let _ = std::fs::remove_dir_all(&dir);
}
