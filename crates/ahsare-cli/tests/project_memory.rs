//! Every invocation is a new process. No session state in the test driver.
use serde_json::Value;
use std::path::PathBuf;
use std::process::{Command, Output};

struct Project(PathBuf);

impl Project {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("ahsare-memory-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        for project in ["a", "b"] {
            std::fs::create_dir_all(path.join(project).join(".git")).unwrap();
        }
        Self(path)
    }

    fn put(&self, file: &str, text: &str) {
        let path = self.0.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn run(&self, cwd: &str, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_ahsare"))
            .args(args)
            .current_dir(self.0.join(cwd))
            .env("AHSARE_MEMORY_DIR", self.0.join("state"))
            .output()
            .unwrap()
    }

    fn ok(&self, args: &[&str]) -> String {
        let out = self.run("a", args);
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stdout).unwrap()
    }

    fn diff(&self) -> Value {
        serde_json::from_str(&self.ok(&["memory", "--json"])).unwrap()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const SOURCE: &str = "fn free(amount: Int) -> Bool:\n    return amount >= 500\n\nfn fee(n: Int) -> Bool:\n    return free(n)\n\nfn order(n: Int) -> Bool:\n    return fee(n)\n\nfn other() -> Int:\n    return 3\n";

#[test]
fn diff_survives_sessions_and_reports_callers_without_advancing() {
    let p = Project::new("calls");
    p.put("a/src/shop.ahs", SOURCE);
    p.ok(&["memory", "save"]);
    assert_eq!(p.diff()["changed_files"], 0);
    assert!(!p.run("b", &["memory"]).status.success());
    p.put("a/src/shop.ahs", &SOURCE.replace("500", "300"));
    let first = p.diff();
    assert_eq!(first["changed_files"], 1);
    assert_eq!(first["files"][0]["changed"], serde_json::json!(["free"]));
    assert_eq!(first["files"][0]["review"], serde_json::json!(["fee", "order"]));
    assert_eq!(p.diff(), first);
    assert_eq!(p.run("a/src", &["memory", "--json"]).stdout, p.run("a", &["memory", "--json"]).stdout);
    assert!(p.ok(&["context", "@free"]).contains("amount>=300"));
    p.ok(&["memory", "save"]);
    assert_eq!(p.diff()["changed_files"], 0);
}

#[test]
fn find_tracks_moves_and_refuses_ambiguous_context() {
    let p = Project::new("moves");
    p.put("a/old.ahs", SOURCE);
    p.ok(&["memory", "save"]);
    std::fs::rename(p.0.join("a/old.ahs"), p.0.join("a/new.ahs")).unwrap();
    let changes = p.diff();
    assert_eq!(changes["changed_files"], 2);
    assert!(p.ok(&["memory", "find", "free"]).contains("new.ahs:1"));
    assert!(p.ok(&["context", "@free"]).contains("free(amount:Int)"));
    p.put("a/copy.ahs", SOURCE);
    let out = p.run("a", &["context", "@free"]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("E_AMBIGUOUS"));
    p.put("a/new.ahs", "fn broken(:\n");
    assert!(p.ok(&["memory"]).contains("unchecked"));
}

#[test]
fn private_files_and_bodies_stay_out_of_storage() {
    let p = Project::new("privacy");
    p.put("a/mod.py", "def prices():\n    return 'PRIVATE_LITERAL'\n");
    for path in ["a/.env.py", "a/credentials.py", "a/node_modules/x.js", "a/.git/x.py"] {
        p.put(path, "def hidden():\n    pass\n");
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(p.0.join("a/credentials.py"), p.0.join("a/link.py")).unwrap();
    p.ok(&["memory", "save"]);
    assert_eq!(p.diff()["source_files"], 1);
    for f in std::fs::read_dir(p.0.join("state")).unwrap() {
        let text = std::fs::read_to_string(f.unwrap().path()).unwrap();
        assert!(!text.contains("PRIVATE_LITERAL") && !text.contains("hidden"));
    }
    p.put("a/mod.py", "def prices():\n    return 10\n");
    assert_eq!(p.diff()["files"][0]["changed"], serde_json::json!(["prices"]));
    assert!(p.ok(&["memory", "find", "prices"]).contains("mod.py:1"));
    assert!(!p.run("a", &["memory", "--bytes", "3"]).status.success());
    assert_eq!(p.diff()["changed_files"], 1);
}

#[test]
fn failed_save_preserves_the_previous_baseline() {
    let p = Project::new("fail");
    p.put("a/pay.ahs", SOURCE);
    p.ok(&["memory", "save"]);
    p.put("a/pay.ahs", &SOURCE.replace("500", "301"));
    assert!(!p.run("a", &["memory", "save", "--bytes", "1"]).status.success());
    assert_eq!(p.diff()["changed_files"], 1);
    std::fs::write(p.0.join("a/bad.py"), [255, 254, 253]).unwrap();
    assert!(!p.run("a", &["memory", "save"]).status.success());
    std::fs::remove_file(p.0.join("a/bad.py")).unwrap();
    assert_eq!(p.diff()["changed_files"], 1);
}

#[test]
fn moving_lines_does_not_change_definition_fingerprints() {
    let p = Project::new("spacing");
    p.put("a/t.ahs", SOURCE);
    p.ok(&["memory", "save"]);
    p.put("a/t.ahs", &format!("\n\n{SOURCE}"));
    let changes = p.diff();
    assert_eq!(changes["changed_files"], 1);
    assert_eq!(changes["files"][0]["changed"], serde_json::json!([]));
    assert!(p.ok(&["memory", "find", "free"]).contains("t.ahs:3"));
}
