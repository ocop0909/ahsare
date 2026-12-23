//! `ahsare run` through the real binary: a built program answers when it can, the interpreter
//! when it cannot, and the two cannot be told apart by what is printed (docs/DESIGN_V14.md).
//!
//! Every test keeps its built programs in a directory of its own (`AHSARE_CACHE_DIR`) and
//! reads which engine answered from the line `AHSARE_RUN_TRACE=1` adds to stderr.

use std::path::PathBuf;
use std::process::{Command, Output};

struct Bench {
    dir: PathBuf,
}

/// One run: exit status, stdout, stderr without the trace line, and the trace line.
#[derive(Debug, PartialEq, Eq, Clone)]
struct Seen {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

impl Bench {
    fn new(name: &str) -> Bench {
        let dir = std::env::temp_dir().join(format!("ahsare_run_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Bench { dir }
    }

    fn cache(&self) -> PathBuf {
        self.dir.join("cache")
    }

    fn write(&self, name: &str, text: &str) {
        std::fs::write(self.dir.join(name), text).unwrap();
    }

    fn command(&self, args: &[&str], env: &[(&str, &str)]) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_ahsare"));
        cmd.current_dir(&self.dir)
            .args(args)
            .env("AHSARE_CACHE_DIR", self.cache())
            .env("AHSARE_RUN_TRACE", "1")
            .env_remove("AHSARE_NATIVE")
            .env_remove("AHSARE_NATIVE_AFTER_MS")
            .env_remove("AHSARE_PLAIN_ERRORS");
        for (k, v) in env {
            cmd.env(k, v);
        }
        cmd
    }

    /// Runs `ahsare <args>`; returns what a person sees and the engine line.
    fn run(&self, args: &[&str], env: &[(&str, &str)]) -> (Seen, String) {
        split(&self.command(args, env).output().expect("ahsare runs"))
    }

    /// `ahsare run --interp <args>`: what the interpreter alone prints.
    fn interp(&self, args: &[&str]) -> Seen {
        let mut all = vec!["run", "--interp"];
        all.extend(args);
        self.run(&all, &[]).0
    }

    /// `ahsare run <args>` with the program built before it runs.
    fn eager(&self, args: &[&str]) -> (Seen, String) {
        let mut all = vec!["run"];
        all.extend(args);
        self.run(&all, &[("AHSARE_NATIVE", "eager")])
    }

    fn built_programs(&self) -> usize {
        std::fs::read_dir(self.cache()).map_or(0, |read| {
            read.flatten()
                .filter(|e| {
                    let name = e.file_name().to_string_lossy().into_owned();
                    !name.starts_with("tmp-") && (name.ends_with(".bin") || name.ends_with(".exe"))
                })
                .count()
        })
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn split(out: &Output) -> (Seen, String) {
    let stderr = String::from_utf8_lossy(&out.stderr);
    let (mut trace, mut rest) = (String::new(), String::new());
    for line in stderr.split_inclusive('\n') {
        if line.starts_with("ahsare: run engine=") {
            trace = line.trim_end().to_string();
        } else {
            rest.push_str(line);
        }
    }
    (
        Seen {
            code: out.status.code(),
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: rest,
        },
        trace,
    )
}

/// Whether programs can be built here. Where the automatic tests require clang
/// (`AHSARE_REQUIRE_CLANG=1`) its absence is a failure, never a silent skip.
fn clang_ready() -> bool {
    let ready = Command::new("clang")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success());
    if !ready {
        assert_ne!(
            std::env::var("AHSARE_REQUIRE_CLANG").as_deref(),
            Ok("1"),
            "clang is required here"
        );
        eprintln!("SKIPPED: this test needs clang");
    }
    ready
}

const WORK: &str = "fn tri(n):\n    total = 0\n    for i in 0..n:\n        total += i\n    return total\nwords = \"a b a c\".split(\" \")\ncounts = {}\nfor w in words:\n    counts[w] = (counts[w] else 0) + 1\nprint(tri(1000), counts, 7 / 2, 2.5 * 2)\nfn main():\n    return [tri(10), \"done\"]\n";

#[test]
fn the_built_program_answers_and_prints_what_the_interpreter_prints() {
    if !clang_ready() {
        return;
    }
    let b = Bench::new("same");
    b.write("work.ahs", WORK);
    let expected = b.interp(&["work.ahs"]);
    assert_eq!(expected.code, Some(0));
    assert!(
        expected.stdout.ends_with("Return value: [45, \"done\"]\n"),
        "{expected:?}"
    );

    let (first, trace) = b.eager(&["work.ahs"]);
    assert_eq!(trace, "ahsare: run engine=native cache=built");
    assert_eq!(first, expected);
    assert_eq!(b.built_programs(), 1);

    // From now on the plain command finds the built program.
    let (again, trace) = b.run(&["run", "work.ahs"], &[]);
    assert_eq!(trace, "ahsare: run engine=native cache=hit");
    assert_eq!(again, expected);

    // `--no-return-value` leaves the last line out on both engines.
    let quiet = b.interp(&["--no-return-value", "work.ahs"]);
    assert!(!quiet.stdout.contains("Return value"));
    let (built_quiet, trace) = b.run(&["run", "--no-return-value", "work.ahs"], &[]);
    assert_eq!(trace, "ahsare: run engine=native cache=hit");
    assert_eq!(built_quiet, quiet);

    // Another text is another program: nothing built for the old one answers for it.
    b.write("work.ahs", &WORK.replace("tri(1000)", "tri(2000)"));
    let (changed, trace) = b.eager(&["work.ahs"]);
    assert_eq!(trace, "ahsare: run engine=native cache=built");
    assert!(changed.stdout.starts_with("1999000 "), "{changed:?}");
    assert_eq!(changed, b.interp(&["work.ahs"]));
}

#[test]
fn an_error_is_the_interpreters_report_whichever_engine_ran() {
    if !clang_ready() {
        return;
    }
    let b = Bench::new("error");
    b.write(
        "fails.ahs",
        "fn pick(xs, i):\n    return xs[i]\nxs = [1, 2, 3]\nprint(\"before\")\nfor k in 0..5:\n    print(pick(xs, k))\n",
    );
    let expected = b.interp(&["fails.ahs"]);
    assert_eq!(expected.code, Some(1));
    assert!(
        expected.stderr.contains("= here, in `pick`:"),
        "{expected:?}"
    );
    assert!(expected.stderr.contains("= fix:"), "{expected:?}");
    assert_eq!(expected.stdout, "before\n1\n2\n3\n");

    let (first, trace) = b.eager(&["fails.ahs"]);
    assert_eq!(
        trace,
        "ahsare: run engine=interpreter reason=built-program-failed"
    );
    assert_eq!(first, expected);
    let (again, trace) = b.run(&["run", "fails.ahs"], &[]);
    assert_eq!(
        trace,
        "ahsare: run engine=interpreter reason=built-program-failed"
    );
    assert_eq!(again, expected);

    // `--native` is the built program and nothing else: its one line.
    let (native, trace) = b.run(&["run", "--native", "fails.ahs"], &[]);
    assert_eq!(trace, "ahsare: run engine=native cache=hit");
    assert_eq!(native.code, Some(1));
    assert_eq!(native.stdout, expected.stdout);
    assert_eq!(native.stderr, "error: List index 3 out of bounds (len=3)\n");
}

#[test]
fn every_kind_of_end_reads_the_same_on_both_engines() {
    if !clang_ready() {
        return;
    }
    let b = Bench::new("ends");
    let programs = [
        // Entry functions and their results.
        "fn main() -> Int:\n    print(\"hi\")\n    return 41 + 1\n",
        "fn ana() -> Int:\n    print(\"ana\")\n    return 3\nfn main() -> Int:\n    print(\"main\")\n    return 4\n",
        "fn first() -> Int:\n    print(7)\n    return 3\n",
        "fn first():\n    return 2.5\nfn second():\n    return 1\n",
        "fn main():\n    return \"plain text\"\n",
        "x = 5\nprint(x)\nx * 2\n",
        // Errors: at the top level, in a call, raised, caught, and at a limit.
        "print(1)\nraise \"stop here\"\n",
        "fn f(n):\n    return f(n + 1)\nprint(f(0))\n",
        "total = 0\nwhile true:\n    total += 1\n",
        "m = {\"a\": 1}\nprint(m[\"b\"])\n",
        "try:\n    print([1][5])\nexcept e:\n    print(\"caught:\", e)\nprint(int(\"x\") else -1)\n",
        "fn peek():\n    return later\nvar first = peek()\nvar later = 5\nprint(first)\n",
        // Contract lines.
        "fn half(n):\n    requires n % 2 == 0\n    return n / 2\nprint(half(4))\nk = 3\nprint(half(k))\n",
    ];
    for (i, source) in programs.iter().enumerate() {
        let name = format!("p{i}.ahs");
        b.write(&name, source);
        let expected = b.interp(&[&name]);
        let (built, trace) = b.eager(&[&name]);
        assert_eq!(built, expected, "{trace}\n{source}");
        let (again, trace) = b.run(&["run", &name], &[]);
        assert_eq!(again, expected, "{trace}\n{source}");
        assert!(
            trace.contains("cache=hit") || trace.contains("reason=built-program-failed"),
            "{trace}\n{source}"
        );
    }
}

#[test]
fn a_program_that_writes_files_stays_on_the_interpreter() {
    if !clang_ready() {
        return;
    }
    let b = Bench::new("writes");
    // Each run adds one line to the file, then fails: a second run would add a second line.
    b.write(
        "log.ahs",
        "old = \"\"\ntry:\n    old = file_read(\"log.txt\")\nexcept:\n    old = \"\"\nfile_write(\"log.txt\", old + \"run\\n\")\nprint(file_read(\"log.txt\").lines.len)\nprint([1][2])\n",
    );
    let (first, trace) = b.eager(&["log.ahs"]);
    assert_eq!(trace, "ahsare: run engine=interpreter reason=not-built");
    assert_eq!(first.stdout, "1\n");
    assert_eq!(first.code, Some(1));
    let (second, trace) = b.run(&["run", "log.ahs"], &[]);
    assert_eq!(
        trace,
        "ahsare: run engine=interpreter reason=not-handed-over"
    );
    assert_eq!(second.stdout, "2\n");
    assert_eq!(b.built_programs(), 0);
    assert_eq!(
        std::fs::read_to_string(b.dir.join("log.txt")).unwrap(),
        "run\nrun\n"
    );

    // Asked for by name, the built program runs it (once), and the plain command still
    // leaves it to the interpreter afterwards.
    let (native, trace) = b.run(&["run", "--native", "log.ahs"], &[]);
    assert_eq!(trace, "ahsare: run engine=native cache=built");
    assert_eq!(native.stdout, "3\n");
    assert_eq!(native.stderr, "error: List index 2 out of bounds (len=1)\n");
    let (third, trace) = b.run(&["run", "log.ahs"], &[]);
    assert_eq!(
        trace,
        "ahsare: run engine=interpreter reason=not-handed-over"
    );
    assert_eq!(third.stdout, "4\n");
}

#[test]
fn a_program_that_cannot_be_built_runs_on_the_interpreter() {
    if !clang_ready() {
        return;
    }
    let b = Bench::new("unbuilt");
    b.write(
        "secret.ahs",
        "key = secret(\"k-1\")\nprint(len(\"abc\"))\nfn main():\n    return 7\n",
    );
    let expected = b.interp(&["secret.ahs"]);
    assert_eq!(expected.stdout, "3\nReturn value: 7\n");
    let (first, trace) = b.eager(&["secret.ahs"]);
    assert_eq!(trace, "ahsare: run engine=interpreter reason=not-built");
    assert_eq!(first, expected);
    let (second, trace) = b.run(&["run", "secret.ahs"], &[]);
    assert_eq!(
        trace,
        "ahsare: run engine=interpreter reason=not-handed-over"
    );
    assert_eq!(second, expected);

    let (native, _) = b.run(&["run", "--native", "secret.ahs"], &[]);
    assert_eq!(native.code, Some(1));
    assert_eq!(native.stdout, "");
    assert!(
        native
            .stderr
            .starts_with("error: --native: this program cannot be built: "),
        "{native:?}"
    );
}

/// No clang on the machine: the command works as it always did. This test needs no clang.
#[test]
fn without_a_c_compiler_the_interpreter_answers() {
    let b = Bench::new("noclang");
    b.write("work.ahs", WORK);
    let empty = b.dir.join("empty-path");
    std::fs::create_dir_all(&empty).unwrap();
    let path = empty.to_string_lossy().into_owned();
    let expected = b.interp(&["work.ahs"]);
    let (first, trace) = b.run(
        &["run", "work.ahs"],
        &[("AHSARE_NATIVE", "eager"), ("PATH", &path)],
    );
    assert_eq!(trace, "ahsare: run engine=interpreter reason=not-built");
    assert_eq!(first, expected);
    // The next run does not ask for the compiler again.
    let (second, trace) = b.run(&["run", "work.ahs"], &[("PATH", &path)]);
    assert_eq!(trace, "ahsare: run engine=interpreter reason=no-c-compiler");
    assert_eq!(second, expected);
    assert_eq!(b.built_programs(), 0);

    let (native, _) = b.run(&["run", "--native", "work.ahs"], &[("PATH", &path)]);
    assert_eq!(native.code, Some(1));
    assert!(
        native
            .stderr
            .contains("--native: this program cannot be built"),
        "{native:?}"
    );
}

#[test]
fn a_short_program_never_meets_the_compiler() {
    let b = Bench::new("short");
    b.write("hi.ahs", "print(\"hi\")\n");
    // The thresholds are moved far out: a loaded machine may take longer than 20 ms over
    // anything, and this test is about what a program below them leaves behind.
    for _ in 0..3 {
        let (seen, trace) = b.run(&["run", "hi.ahs"], &[("AHSARE_NATIVE_AFTER_MS", "600000")]);
        assert_eq!(seen.stdout, "hi\n");
        assert_eq!(
            trace,
            "ahsare: run engine=interpreter reason=finished-first"
        );
    }
    assert!(
        !b.cache().exists(),
        "a short program left something in the cache"
    );
}

#[test]
fn a_program_that_runs_for_a_while_is_built_beside_the_run() {
    if !clang_ready() {
        return;
    }
    let b = Bench::new("beside");
    // Long enough on the interpreter of a debug build to be worth building at once
    // (`AHSARE_NATIVE_AFTER_MS=0`); whichever engine finishes first, the output is one.
    b.write(
        "long.ahs",
        "fn work(n):\n    total = 0.0\n    for i in 0..n:\n        total = total + (i % 7) * 0.5\n    return total\nacc = 0.0\nfor k in 0..40:\n    acc = acc + work(50000)\nprint(acc)\n",
    );
    let expected = b.interp(&["long.ahs"]);
    assert_eq!(expected.code, Some(0));
    let (first, trace) = b.run(&["run", "long.ahs"], &[("AHSARE_NATIVE_AFTER_MS", "0")]);
    assert_eq!(first, expected, "{trace}");
    assert!(
        trace == "ahsare: run engine=native cache=built-beside"
            || trace == "ahsare: run engine=interpreter reason=finished-first",
        "{trace}"
    );
    // The build goes on after a run the interpreter won; then the plain command is a hit.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
    while b.built_programs() == 0 && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert_eq!(
        b.built_programs(),
        1,
        "the program was not built beside the run"
    );
    let (again, trace) = b.run(&["run", "long.ahs"], &[]);
    assert_eq!(trace, "ahsare: run engine=native cache=hit");
    assert_eq!(again, expected);
}

/// Whatever stands in the cache as the built program, the command prints the interpreter's
/// answer unless that program ends cleanly: here it is replaced by programs that fail, that
/// complain, and that never end.
#[cfg(unix)]
#[test]
fn a_kept_program_that_misbehaves_is_never_shown() {
    use std::os::unix::fs::PermissionsExt;
    if !clang_ready() {
        return;
    }
    let b = Bench::new("misbehaves");
    b.write("work.ahs", WORK);
    let expected = b.interp(&["work.ahs"]);
    let (_, trace) = b.eager(&["work.ahs"]);
    assert_eq!(trace, "ahsare: run engine=native cache=built");
    let kept = std::fs::read_dir(b.cache())
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|e| e == "bin"))
        .expect("a built program");
    let replace = |script: &str| {
        // Written beside it and renamed: the kept program is never open for writing.
        let fresh = kept.with_extension("new");
        std::fs::write(&fresh, script).unwrap();
        std::fs::set_permissions(&fresh, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::rename(&fresh, &kept).unwrap();
        // Another test may have started a process while the file was open for writing, and
        // until that process is on its way the system refuses to run the file ("text file
        // busy"). Wait until it runs.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while Command::new(&kept)
            .env("AHSARE_TEST_PROBE", "1")
            .output()
            .is_err()
        {
            assert!(
                std::time::Instant::now() < deadline,
                "the stand-in never ran"
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    };
    const PROBE: &str = "#!/bin/sh\n[ -n \"$AHSARE_TEST_PROBE\" ] && exit 0\n";

    replace(&format!("{PROBE}echo wrong\nexit 3\n"));
    let (seen, trace) = b.run(&["run", "work.ahs"], &[]);
    assert_eq!(
        trace,
        "ahsare: run engine=interpreter reason=built-program-failed"
    );
    assert_eq!(seen, expected);

    replace(&format!("{PROBE}echo wrong\necho complaint >&2\n"));
    let (seen, trace) = b.run(&["run", "work.ahs"], &[]);
    assert_eq!(
        trace,
        "ahsare: run engine=interpreter reason=built-program-failed"
    );
    assert_eq!(seen, expected);

    // One that never ends: the interpreter is started beside it and answers.
    replace(&format!("{PROBE}echo wrong\nexec sleep 600\n"));
    let started = std::time::Instant::now();
    let (seen, trace) = b.run(&["run", "work.ahs"], &[("AHSARE_NATIVE_HEDGE_MS", "50")]);
    assert_eq!(
        trace,
        "ahsare: run engine=interpreter reason=finished-before-built-program"
    );
    assert_eq!(seen, expected);
    assert!(started.elapsed() < std::time::Duration::from_secs(60));
}

/// A harness with a time limit kills `ahsare run`. The built program it started must not go
/// on computing for nobody.
#[cfg(unix)]
#[test]
fn a_built_program_ends_when_the_command_that_started_it_is_killed() {
    use std::process::Stdio;
    use std::time::{Duration, Instant};
    if !clang_ready() {
        return;
    }
    let b = Bench::new("orphan");
    // Left alone, this runs for hours.
    b.write(
        "forever.ahs",
        "total = 0\nfor a in 0..10000000:\n    for b in 0..10000000:\n        total = (total + a * b) % 1000003\nprint(total)\n",
    );
    // The built program's own name in the cache (not the temporary name it is built under).
    let pattern = format!("{}/[0-9a-f]{{32}}\\.bin", b.cache().display());
    let running = || {
        Command::new("pgrep")
            .args(["-f", &pattern])
            .output()
            .is_ok_and(|o| !o.stdout.is_empty())
    };
    let wait_for = |wanted: bool, limit: Duration| {
        let deadline = Instant::now() + limit;
        while running() != wanted && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        running() == wanted
    };
    let mut command = b
        .command(&["run", "--native", "forever.ahs"], &[])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("ahsare runs");
    let started = wait_for(true, Duration::from_secs(120));
    command.kill().unwrap();
    command.wait().unwrap();
    assert!(started, "the built program never started");
    assert!(
        wait_for(false, Duration::from_secs(20)),
        "the built program outlived the command that started it"
    );
}

#[test]
fn the_engine_can_be_chosen() {
    if !clang_ready() {
        return;
    }
    let b = Bench::new("choice");
    b.write("work.ahs", WORK);
    let expected = b.interp(&["work.ahs"]);
    let (native, trace) = b.run(&["run", "--native", "work.ahs"], &[]);
    assert_eq!(trace, "ahsare: run engine=native cache=built");
    assert_eq!(native, expected);

    // Built, but the interpreter is asked for: by flag, and for every run by the variable.
    let (_, trace) = b.run(&["run", "--interp", "work.ahs"], &[]);
    assert_eq!(trace, "ahsare: run engine=interpreter reason=asked");
    let (off, trace) = b.run(&["run", "work.ahs"], &[("AHSARE_NATIVE", "0")]);
    assert_eq!(trace, "ahsare: run engine=interpreter reason=asked");
    assert_eq!(off, expected);
    // `--caught` reports what a `try` took, which only the interpreter knows.
    let (_, trace) = b.run(&["run", "--caught", "work.ahs"], &[]);
    assert_eq!(trace, "ahsare: run engine=interpreter reason=asked");

    for clash in [
        ["run", "--interp", "--native", "work.ahs"],
        ["run", "--native", "--caught", "work.ahs"],
        ["run", "--native", "--jit", "work.ahs"],
    ] {
        let (seen, _) = b.run(&clash, &[]);
        assert_eq!(seen.code, Some(1), "{clash:?}");
        assert!(seen.stderr.starts_with("Error: "), "{seen:?}");
        assert_eq!(seen.stdout, "");
    }
}

#[test]
fn contract_checks_off_is_another_built_program() {
    if !clang_ready() {
        return;
    }
    let b = Bench::new("contracts");
    b.write(
        "half.ahs",
        "fn half(n):\n    requires n % 2 == 0\n    return n / 2\nk = 3\nprint(half(k))\n",
    );
    let checked = b.interp(&["half.ahs"]);
    assert_eq!(checked.code, Some(1));
    let unchecked = b.interp(&["--no-contracts", "half.ahs"]);
    assert_eq!(unchecked.stdout, "1\n");

    let (built, trace) = b.eager(&["--no-contracts", "half.ahs"]);
    assert_eq!(trace, "ahsare: run engine=native cache=built");
    assert_eq!(built, unchecked);
    // The program built without the checks does not answer for the one with them.
    let (with_checks, trace) = b.eager(&["half.ahs"]);
    assert_eq!(
        trace,
        "ahsare: run engine=interpreter reason=built-program-failed"
    );
    assert_eq!(with_checks, checked);
}

#[test]
fn an_imported_file_is_part_of_the_program() {
    if !clang_ready() {
        return;
    }
    let b = Bench::new("imports");
    b.write("geo.ahs", "fn area(w, h):\n    return w * h\n");
    b.write("main.ahs", "import \"geo.ahs\"\nprint(area(3, 4))\n");
    let (first, trace) = b.eager(&["main.ahs"]);
    assert_eq!(trace, "ahsare: run engine=native cache=built");
    assert_eq!(first.stdout, "12\n");
    // The imported file changes, the main file does not: it is still another program.
    b.write("geo.ahs", "fn area(w, h):\n    return w * h * 2\n");
    let (second, trace) = b.run(&["run", "main.ahs"], &[]);
    assert_eq!(second.stdout, "24\n");
    assert_eq!(
        trace,
        "ahsare: run engine=interpreter reason=finished-first"
    );
}

#[test]
fn the_cache_can_be_seen_and_emptied() {
    if !clang_ready() {
        return;
    }
    let b = Bench::new("cache");
    b.write("work.ahs", WORK);
    let _ = b.eager(&["work.ahs"]);
    let (shown, _) = b.run(&["cache"], &[]);
    assert!(
        shown
            .stdout
            .starts_with("Built programs kept for `ahsare run`: 1 ("),
        "{shown:?}"
    );
    assert!(shown.stdout.contains(&*b.cache().to_string_lossy()));
    let (cleared, _) = b.run(&["cache", "clear"], &[]);
    assert!(
        cleared.stdout.starts_with("Removed 1 built programs"),
        "{cleared:?}"
    );
    assert_eq!(b.built_programs(), 0);
    let (seen, trace) = b.run(&["run", "work.ahs"], &[]);
    assert_eq!(
        trace,
        "ahsare: run engine=interpreter reason=finished-first"
    );
    assert_eq!(seen, b.interp(&["work.ahs"]));
    let (wrong, _) = b.run(&["cache", "everything"], &[]);
    assert_eq!(wrong.code, Some(1));
}

/// `ahsare <args>` with `input` piped to its standard input.
fn run_with_input(b: &Bench, args: &[&str], env: &[(&str, &str)], input: &str) -> (Seen, String) {
    use std::io::Write;
    let mut child = b
        .command(args, env)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("ahsare runs");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    split(&child.wait_with_output().unwrap())
}

#[test]
fn a_built_python_program_gets_the_command_line_and_the_input() {
    if !clang_ready() {
        return;
    }
    let b = Bench::new("stdin");
    b.write(
        "io.py",
        "import sys\nn = int(input())\ntotal = 0\nfor line in sys.stdin:\n    total += sum(int(p) for p in line.split())\nprint(n, total, sys.argv)\n",
    );
    let input = "3\n1 2 3\n4 5\n";
    let (expected, trace) = run_with_input(&b, &["run", "--interp", "io.py", "a", "7"], &[], input);
    assert_eq!(trace, "ahsare: run engine=interpreter reason=asked");
    assert_eq!(expected.stdout, "3 15 ['io.py', 'a', '7']\n");
    let (first, trace) = run_with_input(
        &b,
        &["run", "io.py", "a", "7"],
        &[("AHSARE_NATIVE", "eager")],
        input,
    );
    assert_eq!(trace, "ahsare: run engine=native cache=built");
    assert_eq!(first, expected);
    let (again, trace) = run_with_input(&b, &["run", "--native", "io.py", "a", "7"], &[], input);
    assert_eq!(trace, "ahsare: run engine=native cache=hit");
    assert_eq!(again, expected);
}
