//! A Python program that uses what Ahsare lacks goes to the machine's Python
//! (docs/DESIGN_V98.md). Skipped where there is none.

use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

fn python() -> Option<&'static str> {
    ["python3", "python"].into_iter().find(|p| {
        Command::new(p)
            .args(["-c", "import sys; sys.exit(sys.version_info < (3,))"])
            .stderr(Stdio::null())
            .stdout(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    })
}

struct Place(PathBuf);

impl Place {
    fn new(name: &str) -> Place {
        let dir = std::env::temp_dir().join(format!("ahsare_over_{}_{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Place(dir)
    }

    fn run(&self, python: &str, args: &[&str]) -> (Option<i32>, String, String) {
        let Output {
            status,
            stdout,
            stderr,
        } = Command::new(env!("CARGO_BIN_EXE_ahsare"))
            .args(args)
            .current_dir(&self.0)
            .env("AHSARE_PYTHON", python)
            .env("AHSARE_CACHE_DIR", self.0.join("cache"))
            .env("AHSARE_UNDO_DIR", self.0.join("runs"))
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let text = |b: Vec<u8>| String::from_utf8_lossy(&b).replace("\r\n", "\n");
        (status.code(), text(stdout), text(stderr))
    }
}

#[test]
fn what_ahsare_lacks_is_run_by_python() {
    let Some(python) = python() else { return };
    let p = Place::new("lacks");
    std::fs::write(
        p.0.join("job.py"),
        "import ctypes, sys\nprint(ctypes.sizeof(ctypes.c_int32), sys.argv[1:])\nsys.exit(3)\n",
    )
    .unwrap();
    let (status, out, err) = p.run(python, &["job.py", "a", "b"]);
    assert_eq!(
        (status, out.as_str()),
        (Some(3), "4 ['a', 'b']\n"),
        "{err}"
    );
    assert!(err.starts_with("ahsare: run by python"), "{err}");
    assert!(err.contains("no module `ctypes`"), "{err}");
    // The same text given to `-c`.
    let text = "import ctypes\nprint(ctypes.sizeof(ctypes.c_int32))";
    let (status, out, err) = p.run(python, &["py", "-c", text]);
    assert_eq!((status, out.as_str()), (Some(0), "4\n"), "{err}");
    // Turned off, it is an error as before.
    let (status, out, err) = p.run("0", &["job.py"]);
    assert_eq!((status, out.as_str()), (Some(1), ""), "{err}");
    assert!(err.contains("no module `ctypes`"), "{err}");
}

#[test]
fn a_program_that_did_something_is_not_run_again() {
    let Some(python) = python() else { return };
    let p = Place::new("did");
    // `bytearray` with an odd method: known to Python only.
    let gap = "x = 'a'.maketrans('a', 'b')\nprint('a'.translate(x))\n";
    let (status, out, err) = p.run(python, &["py", "-c", &format!("print(1)\n{gap}")]);
    assert_eq!((status, out.as_str()), (Some(0), "1\nb\n"), "{err}");
    let wrote = "open('log.txt', 'a').write('once ')\n";
    let late = "def f(x):\n    return x - {'a'}\nprint(f(['a']))\n";
    let (status, _, err) = p.run(python, &["py", "-c", &format!("{wrote}{late}")]);
    assert_eq!(status, Some(1), "{err}");
    assert!(!err.contains("run by"), "{err}");
    assert_eq!(
        std::fs::read_to_string(p.0.join("log.txt")).unwrap(),
        "once "
    );
}

#[test]
fn a_mistake_in_the_program_stays_with_ahsare() {
    let Some(python) = python() else { return };
    let p = Place::new("mistake");
    for (program, told) in [
        ("print('a')\nprint(totl)\n", "unknown symbol `totl`"),
        ("d = {'a': 1}\nprint(d['b'])\n", "'b'"),
        ("print(1 // 0)\n", "by zero"),
    ] {
        let (status, _, err) = p.run(python, &["py", "-c", program]);
        assert_eq!(status, Some(1), "{err}");
        assert!(err.contains(told) && !err.contains("run by"), "{err}");
    }
}
