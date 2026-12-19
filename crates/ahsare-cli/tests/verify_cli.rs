//! `ahsare verify` through the real binary: one record, one exit code, every case in a fresh
//! directory, and only the changes on a repeated run.

use serde_json::Value;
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
    let dir = std::env::temp_dir().join(format!("ahsare_verify_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

const PROGRAM: &str = "n = int(file_read(\"n.txt\").trim())\nif n < 0:\n    raise \"negative input\"\nfor 1 to n: it * it\n";

fn status(record: &Value, name: &str) -> String {
    record["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == name)
        .unwrap_or_else(|| panic!("no case {name}: {record}"))["status"]
        .as_str()
        .unwrap()
        .to_string()
}

#[test]
fn every_case_is_judged_and_the_exit_code_agrees_with_ok() {
    let dir = workdir("judge");
    std::fs::write(dir.join("main.ahs"), PROGRAM).unwrap();
    std::fs::write(dir.join("expected3.txt"), "1\r\n4\r\n9\r\n").unwrap();
    std::fs::write(
        dir.join("cases.json"),
        r#"{"cases": [
            {"name": "three", "files": {"n.txt": "3\n"}, "stdout_file": "expected3.txt"},
            {"name": "wrong", "files": {"n.txt": "2\n"}, "stdout": "1\n5\n"},
            {"name": "negative", "files": {"n.txt": "-1\n"}, "error": "negative input"},
            {"name": "no input", "stdout": "1\n"},
            {"name": "lost expectation", "files": {"n.txt": "1\n"}, "stdout_file": "missing.txt"}
        ]}"#,
    )
    .unwrap();
    let out = ahsare(
        &dir,
        &["verify", "main.ahs", "--cases", "cases.json", "--json"],
    );
    assert!(!out.status.success());
    let r = json(&out);
    assert_eq!(r["kind"], "verify");
    assert_eq!(r["ok"], false);
    assert_eq!(r["check"]["ok"], true);
    assert_eq!(
        status(&r, "three"),
        "passed",
        "CRLF expectations read as LF: {r}"
    );
    assert_eq!(status(&r, "wrong"), "wrong_stdout");
    assert_eq!(status(&r, "negative"), "passed");
    // Each case starts in an empty directory: the file of another case is not there.
    assert_eq!(status(&r, "no input"), "nonzero_exit");
    assert_eq!(status(&r, "lost expectation"), "expected_unreadable");
    assert_eq!(r["counts"]["passed"], 2);
    let wrong = r["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "wrong")
        .unwrap();
    assert_eq!(wrong["detail"]["line"], 2);
    assert_eq!(wrong["detail"]["expected"], "5");
    assert_eq!(wrong["detail"]["actual"], "4");
    // The source id is the check report's, so the record names exactly what ran.
    let check = json(&ahsare(&dir, &["check", "main.ahs", "--json"]));
    assert_eq!(r["source_id"], check["source_id"]);

    // All cases right: ok true and exit code 0.
    std::fs::write(
        dir.join("good.json"),
        r#"{"cases": [{"name": "two", "files": {"n.txt": "2"}, "stdout": "1\n4\n"}]}"#,
    )
    .unwrap();
    let out = ahsare(&dir, &["verify", "main.ahs", "--cases", "good.json"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let good = json(&out);
    assert_eq!(good["ok"], true);
    // The same run has the same execution id; a changed expectation changes it.
    let again = json(&ahsare(
        &dir,
        &["verify", "main.ahs", "--cases", "good.json"],
    ));
    assert_eq!(good["execution_id"], again["execution_id"]);
    assert_ne!(good["execution_id"], r["execution_id"]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_failing_check_runs_no_case_and_bad_cases_files_are_refused_with_json() {
    let dir = workdir("refuse");
    std::fs::write(dir.join("bad.ahs"), "print(nope)\n").unwrap();
    std::fs::write(
        dir.join("cases.json"),
        r#"{"cases": [{"name": "a", "stdout": ""}]}"#,
    )
    .unwrap();
    let out = ahsare(&dir, &["verify", "bad.ahs", "--cases", "cases.json"]);
    assert!(!out.status.success());
    let r = json(&out);
    assert_eq!(r["check"]["ok"], false);
    assert_eq!(r["cases"].as_array().unwrap().len(), 0);
    assert!(r["check"]["diagnostics"][0]["message"]
        .as_str()
        .unwrap()
        .contains("nope"));
    assert!(String::from_utf8_lossy(&out.stderr).contains("static check failed"));

    std::fs::write(dir.join("ok.ahs"), "print(1)\n").unwrap();
    for (cases, why) in [
        (r#"{"cases": []}"#, "lists no cases"),
        (r#"{"tests": []}"#, "no \"cases\" list"),
        (
            r#"{"cases": [{"name": "a", "files": {"../x": "1"}, "stdout": ""}]}"#,
            "inside the case directory",
        ),
        (r#"{"cases": [{"name": "a"}]}"#, "exactly one of"),
        (
            r#"{"cases": [{"name": "a", "stdout": ""}, {"name": "a", "stdout": ""}]}"#,
            "two cases are named",
        ),
        ("not json", "is not JSON"),
    ] {
        std::fs::write(dir.join("c.json"), cases).unwrap();
        let out = ahsare(&dir, &["verify", "ok.ahs", "--cases", "c.json"]);
        assert!(!out.status.success(), "{cases}");
        let r = json(&out);
        assert_eq!(r["ok"], false);
        assert!(r["error"].as_str().unwrap().contains(why), "{cases}: {r}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_repeated_run_sends_only_what_changed() {
    let dir = workdir("since");
    std::fs::write(dir.join("main.ahs"), PROGRAM).unwrap();
    let cases = |second: &str| {
        format!(
            r#"{{"cases": [
                {{"name": "one", "files": {{"n.txt": "1"}}, "stdout": "1\n"}},
                {{"name": "two", "files": {{"n.txt": "2"}}, "stdout": "{second}"}},
                {{"name": "neg", "files": {{"n.txt": "-5"}}, "stdout": "x\n"}}
            ]}}"#
        )
    };
    std::fs::write(dir.join("cases.json"), cases("1\\n9\\n")).unwrap();
    let first = ahsare(
        &dir,
        &[
            "verify",
            "main.ahs",
            "--cases",
            "cases.json",
            "--save-report",
            "v.json",
        ],
    );
    let full = json(&first);
    let saved: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("v.json")).unwrap()).unwrap();
    assert_eq!(saved, full);

    std::fs::write(dir.join("cases.json"), cases("1\\n4\\n")).unwrap();
    let out = ahsare(
        &dir,
        &[
            "verify",
            "main.ahs",
            "--cases",
            "cases.json",
            "--since",
            "v.json",
            "--save-report",
            "v.json",
        ],
    );
    assert!(!out.status.success(), "`neg` still fails");
    let d = json(&out);
    assert_eq!(d["kind"], "verify_diff");
    assert_eq!(d["ok"], false);
    assert_eq!(d["changed"].as_array().unwrap().len(), 1, "{d}");
    assert_eq!(d["changed"][0]["before"], "wrong_stdout");
    assert_eq!(d["changed"][0]["now"]["status"], "passed");
    assert_eq!(d["still_failing"], serde_json::json!(["neg"]));
    assert_eq!(d["still_passing"], 1);
    assert_eq!(d["source_changed"], false);
    assert_eq!(d["check"]["unchanged"], true);

    // A check report is not a verify baseline.
    let check = ahsare(
        &dir,
        &["check", "main.ahs", "--json", "--save-report", "c.json"],
    );
    assert!(check.status.success());
    let out = ahsare(
        &dir,
        &[
            "verify",
            "main.ahs",
            "--cases",
            "cases.json",
            "--since",
            "c.json",
        ],
    );
    assert!(!out.status.success());
    assert!(out.stdout.is_empty());
    assert!(String::from_utf8_lossy(&out.stderr).contains("not a full verify record"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The native engine gives the same verdicts; required where clang is (the Linux CI job).
#[test]
fn the_native_engine_reaches_the_same_verdicts() {
    let clang = Command::new("clang")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success());
    if !clang {
        assert_ne!(
            std::env::var("AHSARE_REQUIRE_CLANG").as_deref(),
            Ok("1"),
            "clang is required here"
        );
        return;
    }
    let dir = workdir("native");
    std::fs::write(dir.join("main.ahs"), "for 1 to 3: it * it\n").unwrap();
    std::fs::write(
        dir.join("fails.ahs"),
        "print(1)\nraise \"negative input\"\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("cases.json"),
        r#"{"cases": [
            {"name": "right", "stdout": "1\n4\n9\n"},
            {"name": "wrong", "stdout": "1\n5\n9\n"},
            {"name": "expects an error", "error": "negative input", "stdout": "1\n4\n9\n"}
        ]}"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("fails.json"),
        r#"{"cases": [{"name": "raises", "error": "negative input", "stdout": "1\n"}]}"#,
    )
    .unwrap();
    let verdicts = |file: &str, cases: &str, engine: &str| -> Vec<String> {
        let r = json(&ahsare(
            &dir,
            &["verify", file, "--cases", cases, "--engine", engine],
        ));
        assert_eq!(r["engine"], engine);
        r["cases"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| format!("{} {}", c["name"], c["status"]))
            .collect()
    };
    let native = verdicts("main.ahs", "cases.json", "native");
    assert_eq!(native, verdicts("main.ahs", "cases.json", "interpreter"));
    assert_eq!(native[1], "\"wrong\" \"wrong_stdout\"");
    assert_eq!(native[2], "\"expects an error\" \"missing_error\"");
    assert_eq!(
        verdicts("fails.ahs", "fails.json", "native"),
        verdicts("fails.ahs", "fails.json", "interpreter")
    );
    // A program that reads a file is compiled too, and fails the same way without the file.
    std::fs::write(dir.join("reads.ahs"), PROGRAM).unwrap();
    assert_eq!(
        verdicts("reads.ahs", "fails.json", "native"),
        verdicts("reads.ahs", "fails.json", "interpreter")
    );
    // What the native engine cannot compile is reported as such, with the reason.
    std::fs::write(
        dir.join("hidden.ahs"),
        "fn same(key: secret(String), expected: String) -> Bool:\n    return key == secret(expected)\nprint(same(secret(\"a\"), \"a\"))\n",
    )
    .unwrap();
    let r = json(&ahsare(
        &dir,
        &[
            "verify",
            "hidden.ahs",
            "--cases",
            "fails.json",
            "--engine",
            "native",
        ],
    ));
    assert_eq!(r["cases"][0]["status"], "build_failed");
    assert!(
        r["cases"][0]["detail"].as_str().unwrap().contains("secret"),
        "{r}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
