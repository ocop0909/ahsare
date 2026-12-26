//! The command line, standard input, an exit status and a line written in pieces, from the
//! command line (docs/DESIGN_V22.md): `ahsare run prog.ahs one two < input`, `sys.exit(3)`,
//! and what a run for someone else (`--sandbox`) does not get.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

const EXE: &str = env!("CARGO_BIN_EXE_ahsare");

fn workdir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ahsare_py_cli_{}_{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Runs `ahsare <args>` in `dir` with `input` on standard input: status, stdout, stderr.
fn run(dir: &PathBuf, args: &[&str], input: &str) -> (i32, String, String) {
    let mut child = Command::new(EXE)
        .args(args)
        .current_dir(dir)
        .env("AHSARE_CACHE_DIR", dir.join("cache"))
        .env_remove("AHSARE_TOOLS")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"),
        String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n"),
    )
}

#[test]
fn a_program_reads_its_arguments_and_its_input() {
    let dir = workdir("args");
    std::fs::write(
        dir.join("p.ahs"),
        "import sys\nargs = sys.argv[1:]\nprint(len(args), args)\nfirst = input()\nrest = sys.stdin.read().split()\nprint(first, rest)\n",
    )
    .unwrap();
    // Twice: the second run must not come from a built program that knows no arguments.
    for _ in 0..2 {
        let (status, stdout, stderr) = run(
            &dir,
            &["run", "p.ahs", "one", "two", "3"],
            "alpha beta\ngamma\ndelta\n",
        );
        assert_eq!(status, 0, "{stderr}");
        assert_eq!(
            stdout,
            "3 [\"one\", \"two\", \"3\"]\nalpha beta [\"gamma\", \"delta\"]\n"
        );
    }
    // After `--`, everything is the program's.
    let (status, stdout, _) = run(&dir, &["run", "p.ahs", "--", "--interp", "-x"], "a\n");
    assert_eq!(status, 0);
    assert!(stdout.starts_with("2 [\"--interp\", \"-x\"]\n"), "{stdout}");
    // An unknown option is still told, and not handed to the program in silence.
    let (status, _, stderr) = run(&dir, &["run", "p.ahs", "--verbose"], "");
    assert_eq!(status, 1);
    assert!(
        stderr.contains("Unexpected argument '--verbose'"),
        "{stderr}"
    );
    // `input()` at the end of the input is an error a `try` takes.
    std::fs::write(
        dir.join("eof.ahs"),
        "try:\n    x = input()\nexcept EOFError:\n    print(\"no more\")\n",
    )
    .unwrap();
    let (status, stdout, _) = run(&dir, &["run", "eof.ahs"], "");
    assert_eq!((status, stdout.as_str()), (0, "no more\n"));
}

#[test]
fn a_program_ends_itself_with_a_status_after_what_it_printed() {
    let dir = workdir("exit");
    std::fs::write(
        dir.join("p.ahs"),
        "import sys\nprint(\"before\")\nsys.stdout.write(\"half\")\nif len(sys.argv) > 1:\n    sys.exit(int(sys.argv[1]))\nsys.exit(\"bad input\")\n",
    )
    .unwrap();
    let (status, stdout, stderr) = run(&dir, &["run", "p.ahs", "3"], "");
    assert_eq!(
        (status, stdout.as_str(), stderr.as_str()),
        (3, "before\nhalf", "")
    );
    let (status, stdout, stderr) = run(&dir, &["run", "p.ahs", "0"], "");
    assert_eq!(
        (status, stdout.as_str(), stderr.as_str()),
        (0, "before\nhalf", "")
    );
    let (status, stdout, stderr) = run(&dir, &["run", "p.ahs"], "");
    assert_eq!((status, stdout.as_str()), (1, "before\nhalf"));
    assert_eq!(stderr, "bad input\n");
}

#[test]
fn a_sandboxed_run_gets_no_file_no_input_and_no_arguments() {
    let dir = workdir("sandbox");
    std::fs::write(dir.join("data.txt"), "secret\n").unwrap();
    std::fs::write(dir.join("read.ahs"), "print(open(\"data.txt\").read())\n").unwrap();
    std::fs::write(
        dir.join("write.ahs"),
        "with open(\"data.txt\", \"w\") as f:\n    f.write(\"x\")\n",
    )
    .unwrap();
    std::fs::write(dir.join("in.ahs"), "print(input())\n").unwrap();
    // A plain run reads the file.
    let (status, stdout, _) = run(&dir, &["run", "read.ahs"], "");
    assert_eq!((status, stdout.as_str()), (0, "secret\n\n"));
    for file in ["read.ahs", "write.ahs"] {
        let (status, _, stderr) = run(&dir, &["run", "--sandbox", file], "");
        assert_eq!(status, 1, "{file}");
        assert!(stderr.contains("no file access"), "{file}: {stderr}");
    }
    assert_eq!(
        std::fs::read_to_string(dir.join("data.txt")).unwrap(),
        "secret\n"
    );
    let (status, _, stderr) = run(&dir, &["run", "--sandbox", "in.ahs"], "typed\n");
    assert_eq!(status, 1);
    assert!(stderr.contains("no standard input"), "{stderr}");
    let (status, _, stderr) = run(&dir, &["run", "--sandbox", "in.ahs", "one"], "");
    assert_eq!(status, 1);
    assert!(stderr.contains("takes no arguments of its own"), "{stderr}");
}

#[test]
fn a_program_that_reaches_outside_is_not_built() {
    let dir = workdir("build");
    std::fs::write(
        dir.join("p.ahs"),
        "import os\nprint(len(os.listdir(\".\")))\n",
    )
    .unwrap();
    let (status, _, stderr) = run(&dir, &["build", "p.ahs", "-o", "p.out"], "");
    assert_eq!(status, 1);
    assert!(
        stderr.contains("__py_sys") || stderr.contains("interpreter"),
        "{stderr}"
    );
    // The command line is built in (docs/DESIGN_V74.md); both engines read the same.
    std::fs::write(dir.join("q.ahs"), "import sys\nprint(len(sys.argv))\n").unwrap();
    let (status, stdout, _) = run(&dir, &["run", "--interp", "q.ahs", "a"], "");
    assert_eq!((status, stdout.as_str()), (0, "2\n"));
    if Command::new("clang").arg("--version").output().is_ok() {
        let (status, stdout, err) = run(&dir, &["run", "--native", "q.ahs", "a"], "");
        assert_eq!((status, stdout.as_str()), (0, "2\n"), "{err}");
    }
}

/// A file named `.py` is read by Python's rules where the two languages differ in silence;
/// the same text in a `.ahs` file is read as before (docs/DESIGN_V25.md). `check` reads the
/// file the same way.
#[test]
fn a_py_file_is_read_by_pythons_rules() {
    let dir = workdir("rules");
    let src = "x = 7 / 2\nprint(x, -7 % 3, 0 or 'none', [True, None])\n";
    std::fs::write(dir.join("p.py"), src).unwrap();
    std::fs::write(dir.join("p.ahs"), src).unwrap();
    let (code, out, err) = run(&dir, &["run", "p.py"], "");
    assert_eq!(code, 0, "{err}");
    assert_eq!(out, "3.5 2 none [True, None]\n");
    let (code, out, err) = run(&dir, &["run", "p.ahs"], "");
    assert_eq!(code, 0, "{err}");
    assert_eq!(out, "3 -1 true [true, ()]\n");
    let (code, _, err) = run(&dir, &["check", "p.py"], "");
    assert_eq!(code, 0, "{err}");
}

/// Files, links, commands and threads as agents wrote them (docs/DESIGN_V97.md); the answers
/// beside the program are CPython's.
#[cfg(unix)]
#[test]
fn a_python_program_reaches_outside_as_in_python() {
    let dir = workdir("outside");
    std::fs::write(dir.join("outside.py"), include_str!("data/outside.py")).unwrap();
    let (status, stdout, stderr) = run(&dir, &["outside.py"], "");
    let wanted: Vec<&str> = include_str!("data/outside.out").lines().collect();
    let got: Vec<&str> = stdout.lines().collect();
    assert_eq!(got, wanted, "{stderr}");
    assert_eq!(status, 0, "{stderr}");
}

#[test]
fn the_first_help_is_short_and_the_rest_is_kept() {
    let dir = workdir("help");
    let (_, short, _) = run(&dir, &["--help"], "");
    assert!(short.len() < 1500, "{} bytes", short.len());
    assert!(short.contains("ahsare help all"), "{short}");
    let (_, all, _) = run(&dir, &["help", "all"], "");
    assert!(all.contains("ahsare build <file.ahs>"), "{all}");
    assert!(all.contains("ahsare edit --pack FILE"), "{all}");
    assert!(all.contains("ahsare look [--bytes N] --issue FILE"), "{all}");
}

#[test]
fn an_unknown_name_in_a_python_program_is_told_without_the_other_language() {
    let dir = workdir("hint");
    std::fs::write(dir.join("p.py"), "print(set_x)\nprint(string)\n").unwrap();
    let (status, _, stderr) = run(&dir, &["p.py"], "");
    assert_ne!(status, 0);
    assert!(
        stderr.contains("a part of Python that Ahsare lacks"),
        "{stderr}"
    );
}
