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
        sh("git init -q . && git add -A && git -c user.name=n -c user.email=e commit -qm one");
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
