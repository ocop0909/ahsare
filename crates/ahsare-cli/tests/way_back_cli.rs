//! `ahsare plan`, `apply`, `undo`, `redo`, `atomic` and `with transaction():`
//! (docs/DESIGN_V68.md), each on a folder of its own.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct Place(PathBuf);

impl Place {
    fn new(name: &str) -> Place {
        let p = std::env::temp_dir().join(format!("ahsare-back-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(p.join("work")).unwrap();
        Place(p)
    }

    fn work(&self) -> PathBuf {
        self.0.join("work")
    }

    fn put(&self, name: &str, text: &str) {
        let p = self.work().join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    fn ahsare(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_ahsare"))
            .args(args)
            .current_dir(self.work())
            .env("AHSARE_UNDO_DIR", self.0.join("runs"))
            .env_remove("AHSARE_UNDO")
            .env("AHSARE_NATIVE", "0")
            .output()
            .unwrap()
    }

    fn good(&self, args: &[&str]) -> String {
        let o = self.ahsare(args);
        let (out, err) = (text(&o.stdout), text(&o.stderr));
        assert!(o.status.success(), "{args:?}\n{out}\n{err}");
        out
    }

    fn bad(&self, args: &[&str]) -> String {
        let o = self.ahsare(args);
        assert!(!o.status.success(), "{args:?} {}", text(&o.stdout));
        text(&o.stderr)
    }

    /// Everything in the folder: `None` for a folder.
    fn all(&self) -> BTreeMap<String, Option<Vec<u8>>> {
        fn walk(root: &Path, p: &Path, out: &mut BTreeMap<String, Option<Vec<u8>>>) {
            for e in std::fs::read_dir(p).unwrap().flatten() {
                let q = e.path();
                let name = q.strip_prefix(root).unwrap().to_string_lossy().into_owned();
                if q.is_dir() {
                    out.insert(name, None);
                    walk(root, &q, out);
                } else {
                    out.insert(name, Some(std::fs::read(&q).unwrap()));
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

const WORK: &str = "import shutil\nfrom pathlib import Path\np = Path('a.txt')\np.write_text(p.read_text().replace('one', 'ONE'))\nshutil.rmtree('old')\nPath('new/deep').mkdir(parents=True)\nPath('new/deep/x.txt').write_text('x')\nwith open('log.txt', 'a') as f:\n    f.write('more\\n')\nPath('m.txt').rename('n.txt')\nprint(p.read_text().split()[0], Path('old').exists(), Path('n.txt').read_text(), len(open('log.txt').readlines()))\n";

fn sample(name: &str) -> Place {
    let p = Place::new(name);
    p.put("a.txt", "one\ntwo\n");
    p.put("old/b/c.txt", "c");
    p.put("old/d.txt", "d");
    p.put("log.txt", "first\n");
    p.put("m.txt", "m");
    p
}

#[test]
fn a_plan_shows_and_touches_nothing_and_apply_does_it() {
    let p = sample("plan");
    let before = p.all();
    let shown = p.good(&["plan", "py", "-c", WORK]);
    // The program sees its own changes.
    assert!(shown.starts_with("ONE False m 2\n"), "{shown}");
    for line in [
        "-one",
        "+ONE",
        "- old  folder, 2 files",
        "+ new/deep/x.txt  1 line",
        "+more",
    ] {
        assert!(shown.contains(line), "{line}\n{shown}");
    }
    assert_eq!(p.all(), before);
    p.good(&["apply"]);
    let applied = p.all();
    assert!(p.bad(&["apply"]).contains("applied already"));
    p.good(&["undo"]);
    assert_eq!(p.all(), before);
    // The plan carried out is what the program itself does.
    p.good(&["py", "-c", WORK]);
    assert_eq!(p.all(), applied);
}

#[test]
fn undo_and_redo_go_back_and_forth() {
    let p = sample("undo");
    let before = p.all();
    p.good(&["py", "-c", WORK]);
    let after = p.all();
    assert_ne!(before, after);
    for _ in 0..2 {
        p.good(&["undo"]);
        assert_eq!(p.all(), before);
        p.good(&["redo"]);
        assert_eq!(p.all(), after);
    }
    let shown = p.good(&["history"]);
    assert!(shown.contains("-c"), "{shown}");
}

#[test]
fn nothing_someone_else_changed_is_overwritten() {
    let p = sample("conflict");
    p.good(&["py", "-c", WORK]);
    p.put("a.txt", "mine");
    let e = p.bad(&["undo"]);
    assert!(
        e.contains("changed since then") && e.contains("a.txt"),
        "{e}"
    );
    assert_eq!(p.all()["a.txt"], Some(b"mine".to_vec()));
    // A plan made for files that are no longer the same is refused as a whole.
    let p = sample("stale");
    p.good(&["plan", "py", "-c", WORK]);
    p.put("old/d.txt", "changed");
    let before = p.all();
    assert!(p.bad(&["apply"]).contains("out of date"));
    assert_eq!(p.all(), before);
}

#[test]
fn a_program_that_fails_can_leave_no_trace() {
    let p = sample("atomic");
    let before = p.all();
    let failing = format!("{WORK}x = 1 / 0\n");
    let e = p.bad(&["atomic", "py", "-c", &failing]);
    assert!(e.contains("taken back"), "{e}");
    assert_eq!(p.all(), before);
    let ends = format!("import sys\n{WORK}sys.exit(3)\n");
    assert_eq!(
        p.ahsare(&["atomic", "py", "-c", &ends]).status.code(),
        Some(3)
    );
    assert_eq!(p.all(), before);
    // A plain run says how to take back what it had done.
    let e = p.bad(&["py", "-c", &failing]);
    assert!(e.contains("`ahsare undo"), "{e}");
    p.good(&["undo"]);
    assert_eq!(p.all(), before);
}

#[test]
fn a_transaction_happens_whole_or_not_at_all() {
    let p = sample("transaction");
    let program = "import shutil, sys\nfrom pathlib import Path\nfrom ahsare import transaction\nPath('a.txt').write_text('1')\ntry:\n    with transaction():\n        Path('a.txt').write_text('2')\n        with transaction():\n            Path('in.txt').write_text('i')\n        shutil.rmtree('old')\n        raise ValueError('no')\nexcept ValueError as e:\n    print(e, Path('a.txt').read_text(), Path('old/b/c.txt').exists(), Path('in.txt').exists())\nwith transaction():\n    Path('a.txt').write_text('3')\nprint(Path('a.txt').read_text())\n";
    let before = p.all();
    assert_eq!(p.good(&["py", "-c", program]), "no 1 True False\n3\n");
    p.good(&["undo"]);
    assert_eq!(p.all(), before);
    let shown = p.good(&["plan", "py", "-c", program]);
    assert!(shown.starts_with("no 1 True False\n3\n"), "{shown}");
    assert_eq!(p.all(), before);
    // Leaving the program from inside the block is leaving it unfinished.
    let e = "import sys\nfrom pathlib import Path\nfrom ahsare import transaction\nwith transaction():\n    Path('a.txt').write_text('9')\n    sys.exit(2)\n";
    assert_eq!(p.ahsare(&["py", "-c", e]).status.code(), Some(2));
    assert_eq!(p.all(), before);
}

#[test]
fn a_plan_starts_no_other_program() {
    let p = sample("held");
    p.good(&["plan", "py", "-c", WORK]);
    let program = "import subprocess\nfrom pathlib import Path\nPath('z.txt').write_text('z')\ntry:\n    subprocess.run(['no-such-program'])\nexcept Exception:\n    pass\n";
    let shown = p.good(&["plan", "py", "-c", program]);
    assert!(
        shown.contains("no-such-program  (another program: not started)"),
        "{shown}"
    );
    // `apply` is the last plan, and this one is not the whole program.
    let before = p.all();
    assert!(p.bad(&["apply"]).contains("not the whole program"));
    assert_eq!(p.all(), before);
    p.bad(&["plan", "py", "-c", "x = 1 / 0\n"]);
    assert!(p.bad(&["apply"]).contains("stopped with an error"));
}

#[test]
fn a_run_that_keeps_nothing_and_a_run_that_changes_nothing() {
    let p = sample("off");
    p.good(&["py", "-c", "print(open('a.txt').read())"]);
    assert!(p.good(&["history"]).contains("No run"));
    let o = Command::new(env!("CARGO_BIN_EXE_ahsare"))
        .args(["py", "-c", "open('q.txt', 'w').write('q')"])
        .current_dir(p.work())
        .env("AHSARE_UNDO_DIR", p.0.join("runs"))
        .env("AHSARE_UNDO", "0")
        .output()
        .unwrap();
    assert!(o.status.success());
    assert!(p.good(&["history"]).contains("No run"));
}

/// Programs of random changes to a random folder: the undo of each gives the folder back to
/// the byte, and its plan carried out gives what running it gives.
#[test]
fn any_program_of_changes_goes_back_to_the_byte() {
    // `ROUNDS=3000 SEED=7` for a long run.
    let set = |name: &str, usual: u64| {
        std::env::var(name)
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(usual)
    };
    let mut seed = 0x9e37_79b9_u64.wrapping_mul(set("SEED", 1));
    let mut below = |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % n
    };
    for round in 0..set("ROUNDS", 100) {
        let p = Place::new(&format!("any{round}"));
        let names = ["a", "b", "d/a", "d/b", "d/e/a", "e/a", "e/f/b"];
        let folders = ["d", "d/e", "e", "e/f", "g", "g/h"];
        for n in names {
            if below(3) > 0 {
                p.put(n, &format!("{n}{}\n", below(9)));
            }
        }
        let mut program = String::from(
            "import os, shutil\nfrom pathlib import Path\nfrom ahsare import transaction\n",
        );
        for k in 0..below(10) + 3 {
            let f = names[below(7) as usize];
            let g = names[below(7) as usize];
            let (d, e) = (folders[below(6) as usize], folders[below(6) as usize]);
            let line = match below(11) {
                0 | 1 => format!("Path('{f}').write_text('w{k}')"),
                2 | 3 => format!("open('{f}', 'a').write('a{k}\\n')"),
                4 => format!("os.remove('{f}')"),
                5 => format!("shutil.rmtree('{d}')"),
                6 => format!("os.makedirs('{d}', exist_ok=True)"),
                7 => format!("os.rename('{f}', '{g}')"),
                8 => format!("shutil.move('{d}', '{e}/m{k}')"),
                9 => format!("shutil.copy('{f}', '{g}')"),
                _ => format!("shutil.copytree('{d}', 'c{k}')"),
            };
            if below(4) == 0 {
                program.push_str(&format!("try:\n    with transaction():\n        {line}\n        Path('a').write_text('t{k}')\n        if {k} % 2 == 0:\n            raise ValueError('x')\nexcept Exception as e:\n    print({k}, 'failed')\n"));
            } else {
                program.push_str(&format!(
                    "try:\n    {line}\nexcept Exception as e:\n    print({k}, 'failed')\n"
                ));
            }
        }
        let before = p.all();
        let said = p.good(&["py", "-c", &program]);
        let after = p.all();
        if before != after {
            p.good(&["undo"]);
        }
        assert_eq!(p.all(), before, "undo of\n{program}");
        let planned = p.good(&["plan", "py", "-c", &program]);
        assert_eq!(p.all(), before, "plan of\n{program}");
        assert!(planned.starts_with(&said), "{program}\n{said}\n{planned}");
        if before != after {
            p.good(&["apply"]);
        }
        assert_eq!(p.all(), after, "apply of\n{program}\n{planned}");
    }
}

#[test]
fn undo_stays_in_its_project() {
    let p = sample("projects");
    let other = p.0.join("other");
    std::fs::create_dir_all(other.join("deep")).unwrap();
    let there = |dir: &Path, args: &[&str]| {
        let o = Command::new(env!("CARGO_BIN_EXE_ahsare"))
            .args(args)
            .current_dir(dir)
            .env("AHSARE_UNDO_DIR", p.0.join("runs"))
            .env_remove("AHSARE_UNDO")
            .env("AHSARE_NATIVE", "0")
            .output()
            .unwrap();
        (o.status.success(), text(&o.stdout) + &text(&o.stderr))
    };
    let before = p.all();
    p.good(&["py", "-c", WORK]);
    let after = p.all();
    // The last run of all is not the last one here.
    let write = "open('deep/x.txt', 'w').write('x')";
    assert!(there(&other, &["py", "-c", write]).0);
    p.good(&["undo"]);
    assert_eq!(p.all(), before);
    assert!(other.join("deep/x.txt").exists());
    let e = p.bad(&["undo"]);
    assert!(e.contains("in this project") && e.contains("is run 2"), "{e}");
    // An undo elsewhere is not redone here, nor is this one there.
    let (ok, out) = there(&other, &["redo"]);
    assert!(!ok && out.contains("in this project"), "{out}");
    p.good(&["redo"]);
    assert_eq!(p.all(), after);
    // By its number a run is taken back from anywhere; a plan is applied where it was made.
    p.good(&["undo", "2"]);
    assert!(!other.join("deep/x.txt").exists());
    assert!(there(&other, &["plan", "py", "-c", write]).0);
    assert!(p.bad(&["apply"]).contains("no plan of this project"));
    assert!(there(&other, &["apply"]).0 && other.join("deep/x.txt").exists());
    // Below the project with `.git` its runs are found too.
    std::fs::create_dir_all(other.join(".git")).unwrap();
    let (ok, out) = there(&other.join("deep"), &["undo"]);
    assert!(ok && !other.join("deep/x.txt").exists(), "{out}");
}
