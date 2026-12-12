//! `ahsare check --json --since` across real CLI runs: the loop an agent runs between edits.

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
    let dir = std::env::temp_dir().join(format!("ahsare_since_{name}_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn saved_full_reports_keep_an_unchanged_error_unchanged() {
    let dir = workdir("chain");
    std::fs::write(dir.join("hata.ahs"), "print(nope)\n").unwrap();

    let a = ahsare(
        &dir,
        &["check", "hata.ahs", "--json", "--save-report", "a.json"],
    );
    assert!(!a.status.success());
    let full = json(&a);
    assert_eq!(full["kind"], "snapshot");
    let saved: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("a.json")).unwrap()).unwrap();
    assert_eq!(saved, full, "--save-report writes the same full report");

    // One run prints the diff and saves the next baseline.
    let b = ahsare(
        &dir,
        &[
            "check",
            "hata.ahs",
            "--json",
            "--since",
            "a.json",
            "--save-report",
            "b.json",
        ],
    );
    let diff = json(&b);
    assert_eq!(diff["kind"], "diff");
    assert_eq!(diff["unchanged"], 1);
    assert_eq!(diff["new"].as_array().unwrap().len(), 0);
    std::fs::write(dir.join("b.diff.json"), &b.stdout).unwrap();

    let c = ahsare(&dir, &["check", "hata.ahs", "--json", "--since", "b.json"]);
    let diff = json(&c);
    assert_eq!(diff["unchanged"], 1, "{diff}");
    assert_eq!(diff["new"].as_array().unwrap().len(), 0, "{diff}");

    // A diff as baseline would turn the unchanged error into a new one: it is refused.
    let refused = ahsare(
        &dir,
        &["check", "hata.ahs", "--json", "--since", "b.diff.json"],
    );
    assert!(!refused.status.success());
    assert!(refused.stdout.is_empty(), "nothing misleading on stdout");
    let err = String::from_utf8_lossy(&refused.stderr);
    assert!(err.contains("is a diff, not a full report"), "{err}");
}

#[test]
fn baselines_of_other_files_or_other_json_are_refused() {
    let dir = workdir("refuse");
    std::fs::write(dir.join("a.ahs"), "print(nope)\n").unwrap();
    std::fs::write(dir.join("b.ahs"), "print(1)\n").unwrap();
    std::fs::write(dir.join("empty.json"), "{}").unwrap();
    let a = ahsare(
        &dir,
        &["check", "a.ahs", "--json", "--save-report", "a.json"],
    );
    assert!(!a.status.success());

    for (args, why) in [
        (
            vec!["check", "b.ahs", "--json", "--since", "a.json"],
            "report of \"a.ahs\"",
        ),
        (
            vec!["check", "a.ahs", "--json", "--since", "empty.json"],
            "not a check report",
        ),
    ] {
        let out = ahsare(&dir, &args);
        assert!(!out.status.success(), "{args:?}");
        assert!(out.stdout.is_empty(), "{args:?}");
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains(why), "{args:?}: {err}");
    }
}
