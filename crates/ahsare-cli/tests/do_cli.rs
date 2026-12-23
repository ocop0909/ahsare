//! `ahsare do <command>` (docs/DESIGN_V92.md): what other programs do to a folder is taken
//! back, each on a folder of its own.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct Place(PathBuf);

impl Place {
    fn new(name: &str) -> Place {
        let p = std::env::temp_dir().join(format!("ahsare-do-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(p.join("work")).unwrap();
        let p = Place(p);
        p.put("a.txt", "one\n");
        p.put("src/b.txt", "b");
        p.put("src/deep/c.txt", "c");
        p.put("notes/d.txt", "d");
        p
    }

    fn work(&self) -> PathBuf {
        self.0.join("work")
    }

    fn put(&self, name: &str, text: &str) {
        let p = self.work().join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_ahsare"));
        c.args(args)
            .current_dir(self.work())
            .env("AHSARE_UNDO_DIR", self.0.join("runs"))
            .env_remove("AHSARE_UNDO")
            .env("AHSARE_NATIVE", "0");
        c
    }

    fn ahsare(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    /// What it wrote to standard output and to standard error.
    fn good(&self, args: &[&str]) -> (String, String) {
        let o = self.ahsare(args);
        let (out, err) = (text(&o.stdout), text(&o.stderr));
        assert!(o.status.success(), "{args:?}\n{out}\n{err}");
        (out, err)
    }

    /// Everything in the folder: kind and mode, and the content or where a link points.
    fn all(&self) -> BTreeMap<String, (String, Vec<u8>)> {
        fn walk(root: &Path, p: &Path, out: &mut BTreeMap<String, (String, Vec<u8>)>) {
            for e in std::fs::read_dir(p).unwrap().flatten() {
                let q = e.path();
                let name = q.strip_prefix(root).unwrap().to_string_lossy().into_owned();
                let m = std::fs::symlink_metadata(&q).unwrap();
                #[cfg(unix)]
                let mode = std::os::unix::fs::MetadataExt::mode(&m);
                #[cfg(not(unix))]
                let mode = 0;
                if m.is_symlink() {
                    let to = std::fs::read_link(&q).unwrap();
                    out.insert(
                        name,
                        ("link".into(), to.to_string_lossy().as_bytes().to_vec()),
                    );
                } else if m.is_dir() {
                    out.insert(name, (format!("dir {mode:o}"), Vec::new()));
                    walk(root, &q, out);
                } else {
                    out.insert(name, (format!("file {mode:o}"), std::fs::read(&q).unwrap()));
                }
            }
        }
        let mut out = BTreeMap::new();
        walk(&self.work(), &self.work(), &mut out);
        out
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).replace("\r\n", "\n")
}

/// The one program every machine of ours has: `ahsare` itself, which keeps nothing of its
/// own inside `ahsare do`.
#[test]
fn a_program_that_is_not_ours_to_see_is_taken_back() {
    let p = Place::new("any");
    let before = p.all();
    let me = env!("CARGO_BIN_EXE_ahsare");
    let work = "import shutil, os\nshutil.rmtree('src')\nos.makedirs('new/x')\nopen('new/x/n.txt', 'w').write('n')\nopen('a.txt', 'w').write('two')\nprint('done')\n";
    let (out, err) = p.good(&["do", me, "py", "-c", work]);
    assert_eq!(out, "done\n");
    assert!(
        err.contains("1 new, 1 changed, 1 removed; `ahsare undo 1`"),
        "{err}"
    );
    let after = p.all();
    let (out, _) = p.good(&["undo"]);
    assert!(out.starts_with("undone 1: 3 changes"), "{out}");
    assert_eq!(p.all(), before);
    p.good(&["redo"]);
    assert_eq!(p.all(), after);
    p.good(&["undo"]);
    assert_eq!(p.all(), before);
    let (out, _) = p.good(&["history"]);
    assert!(out.contains("  do "), "{out}");
}

#[test]
fn a_command_that_changes_nothing_leaves_no_run_and_its_status_is_kept() {
    let p = Place::new("quiet");
    let me = env!("CARGO_BIN_EXE_ahsare");
    let (_, err) = p.good(&["do", "--", me, "py", "-c", "print(1)"]);
    assert_eq!(err, "");
    let o = p.ahsare(&["do", me, "py", "-c", "import sys\nsys.exit(7)"]);
    assert_eq!(o.status.code(), Some(7));
    assert!(p.good(&["history"]).0.contains("No run"));
    let o = p.ahsare(&["do", "there-is-no-such-program"]);
    assert!(!o.status.success());
    assert!(text(&o.stderr).contains("could not be started"));
    assert!(!p.ahsare(&["do"]).status.success());
}

#[test]
fn what_someone_changed_since_is_not_overwritten() {
    let p = Place::new("since");
    let me = env!("CARGO_BIN_EXE_ahsare");
    let work = "import os\nos.makedirs('new')\nopen('new/n.txt', 'w').write('n')\n";
    p.good(&["do", me, "py", "-c", work]);
    p.put("new/mine.txt", "mine");
    let o = p.ahsare(&["undo"]);
    assert!(!o.status.success());
    assert!(
        text(&o.stderr).contains("changed since then"),
        "{}",
        text(&o.stderr)
    );
    assert!(p.work().join("new/mine.txt").is_file());
}

#[test]
fn a_file_past_the_limit_is_named_as_lost() {
    let p = Place::new("limit");
    p.put("big.bin", &"x".repeat(3 << 20));
    let me = env!("CARGO_BIN_EXE_ahsare");
    let o = p
        .command(&[
            "do",
            me,
            "py",
            "-c",
            "import os\nos.remove('big.bin')\nos.remove('a.txt')",
        ])
        .env("AHSARE_DO_LIMIT_MB", "1")
        .output()
        .unwrap();
    let err = text(&o.stderr);
    assert!(o.status.success(), "{err}");
    assert!(err.contains("1 file is not held"), "{err}");
    assert!(err.contains("but for 1 file"), "{err}");
    p.good(&["undo"]);
    assert!(p.work().join("a.txt").is_file());
    assert!(!p.work().join("big.bin").exists());
}

/// Claude Code's events, as its hooks are given them.
fn event(p: &Place, name: &str, id: &str, command: &str) -> String {
    use std::io::Write;
    let text = serde_json::json!({
        "hook_event_name": name, "session_id": "s1", "cwd": p.work(), "tool_name": "Bash",
        "tool_use_id": id, "tool_input": {"command": command},
    });
    let mut child = p
        .command(&["guard", "hook"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(text.to_string().as_bytes())
        .unwrap();
    let o = child.wait_with_output().unwrap();
    assert!(
        o.status.success() && o.stderr.is_empty(),
        "{}",
        crate::text(&o.stderr)
    );
    crate::text(&o.stdout)
}

#[test]
fn a_guarded_call_is_a_run_and_a_quiet_one_is_none() {
    let p = Place::new("guard");
    let before = p.all();
    event(&p, "PreToolUse", "1", "ls");
    assert_eq!(event(&p, "PostToolUse", "1", "ls"), "");
    assert!(p.good(&["history"]).0.contains("No run"));

    event(&p, "PreToolUse", "2", "rm -r src");
    std::fs::remove_dir_all(p.work().join("src")).unwrap();
    // Someone looks while the call goes on: it is not taken for one that was killed.
    assert!(p.good(&["history"]).0.contains("No run"));
    let note = event(&p, "PostToolUseFailure", "2", "rm -r src");
    let note: serde_json::Value = serde_json::from_str(&note).unwrap();
    let note = note["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    assert!(
        note.contains("removed 1 path") && note.contains("ahsare undo 1"),
        "{note}"
    );
    assert!(p.good(&["history"]).0.contains("Bash: rm -r src"));
    p.good(&["undo"]);
    assert_eq!(p.all(), before);
}

#[test]
fn calls_that_overlap_are_one_run_and_one_that_never_ends_is_settled() {
    let p = Place::new("overlap");
    let before = p.all();
    event(&p, "PreToolUse", "1", "one");
    event(&p, "PreToolUse", "2", "two");
    p.put("x.txt", "x");
    event(&p, "PostToolUse", "1", "one");
    assert!(p.good(&["history"]).0.contains("No run"));
    p.put("a.txt", "changed by two");
    event(&p, "PostToolUse", "2", "two");
    assert!(p.good(&["history"]).0.contains("Bash: one | Bash: two"));
    p.good(&["undo"]);
    assert_eq!(p.all(), before);
    // A call that was cancelled has no event after it; the end of the turn has.
    event(&p, "PreToolUse", "3", "three");
    p.put("y.txt", "y");
    event(&p, "Stop", "", "");
    p.good(&["undo"]);
    assert_eq!(p.all(), before);
}

/// `ahsare undo` and `ahsare script.py`, called by the agent itself, keep logs of their own.
#[test]
fn ahsare_inside_a_guarded_call_is_not_told_twice() {
    let p = Place::new("inside");
    let before = p.all();
    event(&p, "PreToolUse", "1", "rm a.txt");
    std::fs::remove_file(p.work().join("a.txt")).unwrap();
    event(&p, "PostToolUse", "1", "rm a.txt");
    let after = p.all();
    event(&p, "PreToolUse", "2", "ahsare undo");
    p.good(&["undo"]);
    event(&p, "PostToolUse", "2", "ahsare undo");
    assert_eq!(p.all(), before);
    p.good(&["redo"]);
    assert_eq!(p.all(), after);
    p.good(&["undo"]);
    assert_eq!(p.all(), before);
    // A script and something beside it: one run that has both.
    event(&p, "PreToolUse", "3", "ahsare x.py; rm");
    p.good(&["py", "-c", "open('s.txt', 'w').write('s')"]);
    std::fs::remove_dir_all(p.work().join("notes")).unwrap();
    event(&p, "PostToolUse", "3", "ahsare x.py; rm");
    p.good(&["undo"]);
    assert_eq!(p.all(), before);
}

#[test]
fn guard_writes_its_hooks_beside_others_and_takes_them_out() {
    let p = Place::new("settings");
    let file = p.work().join(".claude/settings.local.json");
    let mine = "{\"model\": \"x\", \"hooks\": {\"Stop\": [{\"hooks\": [{\"type\": \"command\", \"command\": \"say done\"}]}]}}";
    p.put(".claude/settings.local.json", mine);
    let read = || -> serde_json::Value {
        serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap()
    };
    let first = read();
    for _ in 0..2 {
        p.good(&["guard", "claude"]);
        let now = read();
        assert_eq!(now["model"], "x");
        assert_eq!(now["hooks"]["Stop"].as_array().unwrap().len(), 2);
        assert_eq!(now["hooks"]["PreToolUse"].as_array().unwrap().len(), 1);
    }
    p.good(&["guard", "claude", "--off"]);
    assert_eq!(read(), first);
    p.put(".claude/settings.local.json", "{ not json");
    assert!(!p.ahsare(&["guard", "claude"]).status.success());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "{ not json");
}

/// An agent writes `ahsare check job.py && ahsare job.py`: looking at a program is not
/// running it.
#[test]
fn check_runs_nothing() {
    let p = Place::new("check");
    let script = "import subprocess, os\nopen('made', 'w').write('x')\nos.remove('a.txt')\nsubprocess.run(['ahsare', 'version'])\nprint('ran')\nraise SystemExit('stop')\n";
    p.put("job.py", script);
    p.put("job.ahs", "x = [1, 2]\nprint(x[9])\n");
    p.put("wrong.py", "print(nobody_wrote_this(1))\n");
    let before = p.all();
    for file in ["job.py", "job.ahs"] {
        let (out, err) = p.good(&["check", file]);
        assert!(out.starts_with("Check passed"), "{out}{err}");
        assert!(!out.contains("ran\n"), "{out}");
    }
    assert!(!p.ahsare(&["check", "wrong.py"]).status.success());
    assert_eq!(p.all(), before);
}

#[test]
fn slim_moves_long_notes_and_undo_puts_them_back() {
    let p = Place::new("slim");
    let note = format!("- A subject. {}", "All there is to say of it. ".repeat(30));
    p.put("CLAUDE.md", &format!("# Rules\n\n- Be brief.\n{note}\n"));
    let before = p.all();
    let (out, _) = p.good(&["slim"]);
    assert!(out.contains("Nothing is written yet"), "{out}");
    assert_eq!(p.all(), before);
    p.good(&["slim", "--write"]);
    let read = |name: &str| std::fs::read_to_string(p.work().join(name)).unwrap();
    assert_eq!(read("agent-notes/1.md"), format!("{note}\n"));
    assert!(read("CLAUDE.md").contains("- Be brief.\n- [note 1] A subject. All"));
    let (out, _) = p.good(&["slim", "--write"]);
    assert!(out.contains("no long note"), "{out}");
    p.good(&["undo"]);
    assert_eq!(p.all(), before);
}

#[cfg(unix)]
mod unix {
    use super::*;

    #[test]
    fn rm_mv_chmod_and_links() {
        let p = Place::new("unix");
        std::os::unix::fs::symlink("a.txt", p.work().join("link")).unwrap();
        std::os::unix::fs::symlink("nowhere", p.work().join("broken")).unwrap();
        let before = p.all();
        for line in [
            "rm -rf src notes",
            "mv src lib; echo more >> a.txt",
            "rm link broken; ln -s notes link",
            "chmod 700 src; chmod 600 a.txt",
            "rm -r notes; echo file > notes",
            "rm a.txt; mkdir a.txt; echo x > a.txt/y",
            "find . -type f -delete",
            "rm -rf ./* .[a-z]*",
            "printf ONE > a.txt",
        ] {
            let (_, err) = p.good(&["do", line]);
            assert!(err.contains("takes it back"), "{line}: {err}");
            let after = p.all();
            assert_ne!(after, before, "{line}");
            p.good(&["undo"]);
            assert_eq!(p.all(), before, "{line}");
            p.good(&["redo"]);
            assert_eq!(p.all(), after, "{line}");
            p.good(&["undo"]);
            assert_eq!(p.all(), before, "{line}");
        }
    }

    /// A change of the same length right after the folder was held, with the old time put
    /// back: only the content tells.
    #[test]
    fn a_change_that_hides_is_seen() {
        let p = Place::new("hides");
        let before = p.all();
        p.good(&[
            "do",
            "touch -r a.txt t; printf two! > a.txt; touch -r t a.txt; rm t",
        ]);
        assert_ne!(p.all(), before);
        p.good(&["undo"]);
        assert_eq!(p.all(), before);
    }

    #[test]
    fn a_killed_run_can_be_undone() {
        let p = Place::new("killed");
        let before = p.all();
        let mut child = p
            .command(&["do", "rm -rf src; touch gone; exec sleep 5"])
            .spawn()
            .unwrap();
        while !p.work().join("gone").exists() {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        // SIGKILL: it has no chance to compare anything.
        child.kill().unwrap();
        child.wait().unwrap();
        let (out, _) = p.good(&["undo"]);
        assert!(out.contains("src"), "{out}");
        assert_eq!(p.all(), before);
    }

    #[test]
    fn git_goes_back_whole() {
        if Command::new("git").arg("--version").output().is_err() {
            return;
        }
        let p = Place::new("git");
        let sh = |line: &str| {
            let ok = Command::new("/bin/sh")
                .args(["-c", line])
                .current_dir(p.work())
                .status()
                .unwrap()
                .success();
            assert!(ok, "{line}");
        };
        // A commit starts git's upkeep in the background, whose lock file comes and goes by itself.
        sh("git init -q . && git config maintenance.auto false && git config gc.auto 0");
        sh("git add -A && git -c user.name=n -c user.email=e commit -qm one");
        p.put("a.txt", "work nobody committed\n");
        p.put("new.txt", "nor this\n");
        let before = p.all();
        // From a folder inside: the project is what is held.
        let o = p
            .command(&[
                "do",
                "git reset -q --hard && cd .. && git clean -fdxq && rm -rf .git",
            ])
            .current_dir(p.work().join("src"))
            .output()
            .unwrap();
        assert!(o.status.success(), "{}", text(&o.stderr));
        assert!(!p.work().join(".git").exists() && !p.work().join("new.txt").exists());
        p.good(&["undo"]);
        assert_eq!(p.all(), before);
        sh("git status --short | grep -q a.txt");
    }

    /// Lines of random commands, each undone, redone or left for the next one.
    #[test]
    fn any_line_of_commands_goes_back_to_the_byte() {
        let p = Place::new("random");
        let mut x = 88172645463325252u64;
        let mut roll = |n: u64| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 11) % n
        };
        let names = [
            "a.txt",
            "src",
            "src/b.txt",
            "src/deep",
            "notes",
            "n1",
            "n2",
            "n1/k",
            "notes/d.txt",
        ];
        for round in 0..60 {
            let before = p.all();
            let mut line = String::new();
            for _ in 0..1 + roll(5) {
                let a = names[roll(names.len() as u64) as usize];
                let b = names[roll(names.len() as u64) as usize];
                line.push_str(&match roll(9) {
                    0 => format!("rm -rf {a}"),
                    1 => format!("mv {a} {b}"),
                    2 => format!("cp -r {a} {b}"),
                    3 => format!("printf r{round} > {a}"),
                    4 => format!("printf more >> {a}"),
                    5 => format!("mkdir -p {a}"),
                    6 => format!("chmod 7{}{} {a}", roll(8), roll(8)),
                    7 => format!("ln -s {a} {b}"),
                    _ => format!("mkdir -p {a}; cp -r notes {a}"),
                });
                line.push_str(" 2>/dev/null; ");
            }
            line.push_str("true");
            let (_, err) = p.good(&["do", &line]);
            let after = p.all();
            if after == before {
                continue;
            }
            assert!(
                err.contains("takes it back"),
                "round {round}: {line}\n{err}"
            );
            p.good(&["undo"]);
            assert_eq!(p.all(), before, "round {round}: {line}");
            if roll(2) == 0 {
                p.good(&["redo"]);
                assert_eq!(p.all(), after, "round {round}: {line}");
            }
        }
    }
}
