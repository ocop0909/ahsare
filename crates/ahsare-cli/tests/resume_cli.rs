//! `ahsare resume` (docs/DESIGN_V72.md): a run that failed, mended and gone on with. The
//! commands need a POSIX shell.
#![cfg(unix)]

use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

struct Place(PathBuf);

impl Place {
    fn new(name: &str) -> Place {
        let p = std::env::temp_dir().join(format!("ahsare-resume-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(p.join("work")).unwrap();
        Place(p)
    }

    fn put(&self, name: &str, text: &str) {
        std::fs::write(self.0.join("work").join(name), text).unwrap();
    }

    fn get(&self, name: &str) -> String {
        std::fs::read_to_string(self.0.join("work").join(name)).unwrap_or_default()
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_ahsare"));
        c.args(args)
            .current_dir(self.0.join("work"))
            .env("AHSARE_UNDO_DIR", self.0.join("runs"))
            .env_remove("AHSARE_UNDO");
        c
    }

    fn ahsare(&self, args: &[&str]) -> (bool, String, String) {
        let Output {
            status,
            stdout,
            stderr,
        } = self.command(args).output().unwrap();
        let text = |b: Vec<u8>| String::from_utf8_lossy(&b).into_owned();
        (status.success(), text(stdout), text(stderr))
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The disk's clock moves in steps of a few milliseconds.
fn later() {
    std::thread::sleep(std::time::Duration::from_millis(30));
}

const JOB: &str = r#"
import subprocess, os
def sh(c):
    return subprocess.run(c, shell=True, capture_output=True, text=True, check=True).stdout
open("log.txt", "w").write("begin\n")
one = sh("echo one >> ran.txt; date +%N")
with open("log.txt", "a") as f:
    f.write("one\n")
two = sh("echo two >> ran.txt; cat in.txt")
open("log.txt", "a").write(two)
print(MISTAKE)
open("out.txt", "w").write(one + two)
print("done")
"#;

#[test]
fn what_was_done_is_not_done_again() {
    let p = Place::new("again");
    p.put("in.txt", "input\n");
    p.put("job.py", &JOB.replace("MISTAKE", "len(5)"));
    let (ok, _, err) = p.ahsare(&["job.py"]);
    assert!(!ok && err.contains("= resume: 2 commands"), "{err}");
    p.put("job.py", &JOB.replace("MISTAKE", "len(two)"));
    let (ok, out, err) = p.ahsare(&["resume", "job.py"]);
    assert!(ok, "{err}");
    assert_eq!(out, "6\ndone\n");
    assert!(
        err.contains("2 commands of the run before were not run again"),
        "{err}"
    );
    assert_eq!(p.get("ran.txt"), "one\ntwo\n");
    assert_eq!(p.get("log.txt"), "begin\none\ninput\n");
    assert!(p.get("out.txt").ends_with("\ninput\n"));
    // Both runs are one, and undone as one.
    let (ok, _, err) = p.ahsare(&["undo"]);
    assert!(ok, "{err}");
    assert_eq!(
        (p.get("log.txt"), p.get("out.txt")),
        (String::new(), String::new())
    );
    // Nothing is left to go on from.
    assert!(p.ahsare(&["resume", "job.py"]).2.contains("was undone"));
}

#[test]
fn a_run_that_ended_well_is_gone_on_with_by_a_longer_program() {
    // An agent looks at what a command says first, and writes the rest of the script then.
    let p = Place::new("longer");
    let look = "import subprocess\none = subprocess.run('echo a >> ran.txt; echo 5', shell=True, capture_output=True, text=True).stdout\nopen('n.txt', 'a').write('x')\n";
    p.put("job.py", &format!("{look}print(one)\n"));
    assert!(p.ahsare(&["job.py"]).0);
    p.put(
        "job.py",
        &format!("{look}open('m.txt', 'w').write(str(int(one) + 1))\n"),
    );
    let (ok, _, err) = p.ahsare(&["resume", "job.py"]);
    assert!(ok, "{err}");
    assert_eq!(
        (p.get("ran.txt"), p.get("n.txt"), p.get("m.txt")),
        ("a\n".into(), "x".into(), "6".into())
    );
}

#[test]
fn the_command_that_failed_is_tried_again_and_a_wrong_mend_loses_nothing() {
    let p = Place::new("failed");
    let job = "import subprocess\nsubprocess.run('echo a >> ran.txt', shell=True, check=True)\nopen('n.txt', 'a').write('x')\nsubprocess.run('test -f ready && echo b >> ran.txt', shell=True, check=True)\nprint('end')\n";
    p.put("job.py", job);
    let (ok, _, err) = p.ahsare(&["job.py"]);
    assert!(!ok && err.contains("1 command ("), "{err}");
    // The mended program stops even earlier: the first run stays as it was.
    p.put("job.py", &format!("x = 1\nx.foo()\n{job}"));
    let (ok, _, err) = p.ahsare(&["resume", "job.py"]);
    assert!(!ok && err.contains("nothing was changed"), "{err}");
    p.put("job.py", job);
    p.put("ready", "");
    let (ok, out, err) = p.ahsare(&["resume", "job.py"]);
    assert!(ok, "{err}");
    assert_eq!(
        (
            out.as_str(),
            p.get("ran.txt").as_str(),
            p.get("n.txt").as_str()
        ),
        ("end\n", "a\nb\n", "x")
    );
}

#[test]
fn a_program_that_changed_before_that_point_goes_its_own_way_from_there() {
    let p = Place::new("other");
    let job = |word: &str| {
        format!("import subprocess\nsubprocess.run(['sh', '-c', 'echo a >> ran.txt'])\nopen('n.txt', 'a').write('{word}')\nopen('m.txt', 'a').write(open('n.txt').read())\nint(WORD)\n")
    };
    p.put("n.txt", "was,");
    p.put("job.py", &job("old").replace("WORD", "'x'"));
    assert!(!p.ahsare(&["job.py"]).0);
    assert_eq!(p.get("m.txt"), "was,old");
    p.put("job.py", &job("new").replace("WORD", "'1'"));
    let (ok, _, err) = p.ahsare(&["resume", "job.py"]);
    assert!(ok, "{err}");
    // The files are taken back to after the command, and written by the new lines.
    assert_eq!(
        (p.get("n.txt"), p.get("m.txt"), p.get("ran.txt")),
        ("was,new".into(), "was,new".into(), "a\n".into())
    );
}

#[test]
fn a_file_someone_changed_since_is_read_again() {
    let p = Place::new("input");
    let job = "import subprocess, json\nsubprocess.run(['sh', '-c', 'echo a >> ran.txt'])\nconf = json.loads(open('conf.json').read())\nsubprocess.run(['sh', '-c', 'echo b >> ran.txt'])\nprint(conf['port'])\n";
    p.put("job.py", job);
    p.put("conf.json", "{}");
    assert!(!p.ahsare(&["job.py"]).0);
    later();
    p.put("conf.json", "{\"port\": 80}");
    let (ok, out, err) = p.ahsare(&["resume", "job.py"]);
    assert!(ok, "{err}");
    assert_eq!(out, "80\n");
    // The first command stays done; the one after the reading is done anew, and that is said.
    assert_eq!(p.get("ran.txt"), "a\nb\nb\n");
    assert!(err.contains("is not taken back: sh -c echo b"), "{err}");
}

#[test]
fn a_run_that_was_killed_goes_on() {
    let p = Place::new("killed");
    let job = "import subprocess, time\nsubprocess.run('echo a >> ran.txt', shell=True)\nopen('n.txt', 'a').write('x')\ntime.sleep(SECONDS)\nprint('end')\n";
    p.put("job.py", &job.replace("SECONDS", "60"));
    let mut child = p
        .command(&["job.py"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    for _ in 0..200 {
        if p.get("n.txt") == "x" {
            break;
        }
        later();
    }
    child.kill().unwrap();
    child.wait().unwrap();
    p.put("job.py", &job.replace("SECONDS", "0"));
    let (ok, out, err) = p.ahsare(&["resume", "job.py"]);
    assert!(ok, "{err}");
    assert_eq!(
        (
            out.as_str(),
            p.get("ran.txt").as_str(),
            p.get("n.txt").as_str()
        ),
        ("end\n", "a\n", "x")
    );
}

#[test]
fn random_numbers_and_the_clock_stay_what_they_were() {
    let p = Place::new("random");
    let job = "import subprocess, random, time\nt = time.time()\nname = str(random.random()) + str(t)\nsubprocess.run(['sh', '-c', 'echo ' + name + ' >> ran.txt'])\nprint(open('ran.txt').read() == name + chr(10), WORD)\n";
    p.put("job.py", &job.replace("WORD", "int('x')"));
    assert!(!p.ahsare(&["job.py"]).0);
    p.put("job.py", &job.replace("WORD", "1"));
    let (ok, out, err) = p.ahsare(&["resume", "job.py"]);
    assert!(ok, "{err}");
    assert_eq!(out, "True 1\n");
    assert_eq!(p.get("ran.txt").lines().count(), 1);
}

/// docs/DESIGN_V99.md.
#[test]
fn a_look_that_came_in_between_does_not_run_a_finished_command_again() {
    // The first run fetches and stops; the longer program fetches only what is not there.
    let p = Place::new("between");
    let fetch = |n: &str, pad: &str| {
        format!("{pad}out = subprocess.run(['sh', '-c', 'echo {n} >> ran.txt; echo {n}'], capture_output=True, text=True, check=True).stdout\n{pad}with open('{n}.txt', 'w') as f:\n{pad}    f.write(out)\n")
    };
    p.put(
        "job.py",
        &format!(
            "import subprocess, sys\n{}{}sys.exit('look first')\n",
            fetch("a", ""),
            fetch("b", "")
        ),
    );
    assert!(!p.ahsare(&["job.py"]).0);
    p.put(
        "job.py",
        &format!(
            "import os, subprocess\nif not os.path.exists('a.txt'):\n{}if not os.path.exists('b.txt'):\n{}print(open('a.txt').read() + open('b.txt').read())\nopen('c.txt', 'w').write('end')\n",
            fetch("a", "    "),
            fetch("b", "    ")
        ),
    );
    let (ok, out, err) = p.ahsare(&["resume", "job.py"]);
    assert!(ok, "{err}");
    assert_eq!(out, "a\nb\n\n");
    assert!(
        err.contains("2 commands of the run before were not run again"),
        "{err}"
    );
    assert_eq!(
        (p.get("ran.txt"), p.get("c.txt")),
        ("a\nb\n".into(), "end".into())
    );
}

#[test]
fn a_program_that_is_another_before_its_first_command_is_stopped() {
    let p = Place::new("stopped");
    let job = |first: &str| {
        format!("import subprocess\n{first}\ntry:\n    subprocess.run(['sh', '-c', 'echo a >> ran.txt'])\nexcept Exception:\n    pass\nopen('n.txt', 'a').write('x')\n")
    };
    p.put("job.py", &format!("{}int('no')\n", job("")));
    assert!(!p.ahsare(&["job.py"]).0);
    p.put("job.py", &job("open('m.txt', 'w').write('m')"));
    let (ok, _, err) = p.ahsare(&["resume", "job.py"]);
    assert!(!ok && err.contains("nothing was changed"), "{err}");
    assert_eq!(
        (p.get("ran.txt"), p.get("n.txt"), p.get("m.txt")),
        ("a\n".into(), "x".into(), String::new())
    );
}
