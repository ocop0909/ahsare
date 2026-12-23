//! `ahsare run --jit` against `ahsare run`: same stdout, same diagnostics, same exit status.
//! Programs outside the JIT subset fall back to the interpreter with one stderr line.

#![cfg(feature = "jit")]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const FALLBACK_PREFIX: &str = "ahsare: --jit: ";
const BACKEND_PREFIX: &str = "ahsare: backend ";

fn ahsare(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ahsare"))
        .args(args)
        .output()
        .expect("run ahsare")
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn scratch(name: &str, source: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ahsare_jit_cli_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, source).unwrap();
    path
}

/// Runs `path` both ways; returns (interpreter, jit) after checking they agree.
fn compare(path: &Path) -> (Output, Output) {
    let file = path.to_str().unwrap();
    // The interpreter adds the values it recorded on the error's way out (docs/DESIGN_V11.md);
    // compiled code has none, so both runs print the report the two engines share.
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_ahsare"))
            .args(args)
            .env("AHSARE_PLAIN_ERRORS", "1")
            .output()
            .expect("run ahsare")
    };
    let plain = run(&["run", file]);
    let jit = run(&["run", "--jit", file]);
    assert_eq!(
        jit.stdout,
        plain.stdout,
        "stdout differs for {}",
        path.display()
    );
    assert_eq!(
        jit.status.code(),
        plain.status.code(),
        "exit status differs for {}",
        path.display()
    );
    let jit_err = String::from_utf8_lossy(&jit.stderr).into_owned();
    let plain_err = String::from_utf8_lossy(&plain.stderr).into_owned();
    let without_note: String = jit_err
        .lines()
        .filter(|l| !l.starts_with(FALLBACK_PREFIX) && !l.starts_with(BACKEND_PREFIX))
        .map(|l| format!("{l}\n"))
        .collect();
    assert_eq!(
        without_note,
        plain_err,
        "stderr differs for {}",
        path.display()
    );
    (plain, jit)
}

fn fallback_lines(out: &Output) -> Vec<String> {
    String::from_utf8_lossy(&out.stderr)
        .lines()
        .filter(|l| l.starts_with(FALLBACK_PREFIX))
        .map(str::to_string)
        .collect()
}

#[test]
fn benchmark_tasks_and_examples_behave_identically() {
    let mut programs: Vec<PathBuf> = std::fs::read_dir(root().join("bench/tokens/tasks"))
        .unwrap()
        .map(|e| e.unwrap().path().join("main.ahs"))
        .filter(|p| p.exists())
        .collect();
    programs.sort();
    for name in ["word_freq.ahs", "finance_units.ahs", "fib_native.ahs"] {
        programs.push(root().join("examples").join(name));
    }
    assert!(programs.len() > 25);
    let mut jitted = 0;
    let mut fell_back = 0;
    for path in &programs {
        let (_, jit) = compare(path);
        match fallback_lines(&jit).len() {
            0 => jitted += 1,
            1 => fell_back += 1,
            n => panic!("{n} fallback lines for {}", path.display()),
        }
    }
    // The v2 tasks lean on strings and lists, which the JIT leaves to the interpreter; the
    // integer ones (hello, fibonacci, collatz, fib_native) must still run on it.
    assert!(jitted >= 4, "only {jitted} programs ran on the JIT");
    assert!(fell_back > 10, "only {fell_back} programs fell back");
}

#[test]
fn runtime_errors_print_the_same_diagnostic_and_exit_code() {
    let cases = [
        (
            "div.ahs",
            "fn main():\n    print(\"a\")\n    print(1 / 0)\n",
        ),
        (
            "overflow.ahs",
            "fn main():\n    let x = 9223372036854775807\n    print(x + 1)\n",
        ),
        (
            "depth.ahs",
            "fn f(n):\n    return 1 + f(n + 1)\nfn main():\n    print(f(0))\n",
        ),
        (
            "loop.ahs",
            "fn main():\n    var i = 0\n    while true:\n        i += 1\n",
        ),
    ];
    for (name, src) in cases {
        let path = scratch(name, src);
        let (plain, jit) = compare(&path);
        assert_eq!(plain.status.code(), Some(1), "{name}");
        assert!(
            fallback_lines(&jit).is_empty(),
            "{name} should run on the JIT"
        );
        assert!(String::from_utf8_lossy(&jit.stderr).contains("error: "));
    }
}

#[test]
fn return_value_trailer_matches() {
    let path = scratch(
        "ret.ahs",
        "fn main():\n    print(\"x\")\n    return 6 * 7\n",
    );
    let (_, jit) = compare(&path);
    assert_eq!(
        String::from_utf8_lossy(&jit.stdout),
        "x\nReturn value: 42\n"
    );
}

#[test]
fn front_end_errors_are_not_jit_specific() {
    let path = scratch("syntax.ahs", "fn main(:\n    print(1)\n");
    let (plain, jit) = compare(&path);
    assert_eq!(plain.status.code(), Some(1));
    assert!(fallback_lines(&jit).is_empty());
}

#[test]
fn unsupported_program_falls_back_with_one_line() {
    let path = scratch(
        "floats.ahs",
        "fn main():\n    let x = 1.5\n    print(x * 2.0)\n",
    );
    let (plain, jit) = compare(&path);
    assert!(plain.status.success());
    let lines = fallback_lines(&jit);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("floating-point"), "{}", lines[0]);
    assert!(
        lines[0].ends_with("running on the interpreter"),
        "{}",
        lines[0]
    );
}

#[test]
fn evaluation_nesting_overrun_falls_back_and_reports_the_interpreter_error() {
    // 900 calls of about 33 nested evaluations each pass the limit of 20000 before the call
    // depth limit of 1000 is reached.
    let open = "(0 + ".repeat(30);
    let close = ")".repeat(30);
    let src = format!(
        "fn f(n):\n    if n == 0:\n        return 0\n    return 1 + {open}f(n - 1){close}\n\nfn main():\n    print(f(900))\n"
    );
    let path = scratch("nesting.ahs", &src);
    let (plain, jit) = compare(&path);
    assert_eq!(plain.status.code(), Some(1));
    assert_eq!(fallback_lines(&jit).len(), 1);
    assert!(String::from_utf8_lossy(&jit.stderr).contains("Evaluation nesting too deep"));
}

#[test]
fn timing_is_printed_only_when_requested() {
    let path = scratch("timing.ahs", "fn main():\n    print(1)\n");
    let file = path.to_str().unwrap();
    let quiet = ahsare(&["run", "--jit", file]);
    // Only the backend line, no timing.
    let quiet_err = String::from_utf8_lossy(&quiet.stderr);
    assert_eq!(quiet_err.lines().count(), 1, "{quiet_err}");
    assert!(quiet_err.starts_with(BACKEND_PREFIX), "{quiet_err}");
    let timed = Command::new(env!("CARGO_BIN_EXE_ahsare"))
        .args(["run", "--jit", file])
        .env("AHSARE_JIT_TIMING", "1")
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&timed.stderr);
    assert!(
        err.lines()
            .any(|l| l.starts_with("ahsare: jit: compiled in ")),
        "{err}"
    );
    assert_eq!(timed.stdout, quiet.stdout);
}

#[test]
fn flag_position_and_usage_errors() {
    let path = scratch("flag.ahs", "fn main():\n    print(7)\n");
    let file = path.to_str().unwrap();
    let before = ahsare(&["run", "--jit", file]);
    let after = ahsare(&["run", file, "--jit"]);
    assert_eq!(before.stdout, b"7\n");
    assert_eq!(after.stdout, before.stdout);
    let missing = ahsare(&["run", "--jit"]);
    assert_eq!(missing.status.code(), Some(1));
    // A word after the file is the program's own argument (docs/DESIGN_V22.md); an option
    // `run` does not know is still refused.
    let extra = ahsare(&["run", file, file]);
    assert_eq!(extra.stdout, before.stdout);
    let unknown = ahsare(&["run", file, "--nope"]);
    assert_eq!(unknown.status.code(), Some(1));
    let help = ahsare(&["help", "all"]);
    let text = String::from_utf8_lossy(&help.stdout);
    assert!(
        text.contains("ahsare run [--jit|--require-jit] [--no-return-value] <file.ahs>"),
        "{text}"
    );
}

fn backend_line(out: &Output) -> String {
    let lines: Vec<String> = String::from_utf8_lossy(&out.stderr)
        .lines()
        .filter(|l| l.starts_with(BACKEND_PREFIX))
        .map(str::to_string)
        .collect();
    assert_eq!(lines.len(), 1, "expected one backend line: {lines:?}");
    lines[0].clone()
}

#[test]
fn every_jit_run_reports_the_backend_that_ran() {
    let int_prog = scratch("int.ahs", "fn main():\n    print(6 * 7)\n");
    let (_, jit) = compare(&int_prog);
    let line = backend_line(&jit);
    assert!(
        line.starts_with("ahsare: backend requested=jit actual=jit compile_us="),
        "{line}"
    );

    let str_prog = scratch("str.ahs", "print(\"a\" + \"b\")\n");
    let (_, jit) = compare(&str_prog);
    let line = backend_line(&jit);
    assert!(
        line.starts_with("ahsare: backend requested=jit actual=interpreter reason=\""),
        "{line}"
    );
}

#[test]
fn require_jit_refuses_to_fall_back() {
    let str_prog = scratch("req_str.ahs", "print(\"a\" + \"b\")\n");
    let out = ahsare(&["run", "--require-jit", str_prog.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty(), "the program must not run");
    assert!(String::from_utf8_lossy(&out.stderr).contains("error: --require-jit"));

    let int_prog = scratch(
        "req_int.ahs",
        "fn main():\n    print(6 * 7)\n    return 1\n",
    );
    let out = ahsare(&[
        "run",
        "--require-jit",
        "--no-return-value",
        int_prog.to_str().unwrap(),
    ]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "42\n");
}

#[test]
fn no_return_value_keeps_stdout_to_the_program_output() {
    let path = scratch(
        "nrv.ahs",
        "fn main():\n    print(\"Return value: 1\")\n    return 2\n",
    );
    let out = ahsare(&["run", "--no-return-value", path.to_str().unwrap()]);
    assert_eq!(String::from_utf8_lossy(&out.stdout), "Return value: 1\n");
    let out = ahsare(&["run", path.to_str().unwrap()]);
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "Return value: 1\nReturn value: 2\n"
    );
}
