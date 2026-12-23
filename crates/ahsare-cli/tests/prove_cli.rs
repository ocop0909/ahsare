//! `ahsare prove` and the checks `ahsare run` / `ahsare build` leave out for proved lines,
//! through the real binary (docs/DESIGN_V15.md).

use std::path::PathBuf;
use std::process::{Command, Output};

struct Bench {
    dir: PathBuf,
}

impl Bench {
    fn new(name: &str) -> Bench {
        let dir = std::env::temp_dir().join(format!("ahsare_prove_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Bench { dir }
    }

    fn write(&self, name: &str, text: &str) {
        std::fs::write(self.dir.join(name), text).unwrap();
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_ahsare"))
            .current_dir(&self.dir)
            .args(args)
            .env("AHSARE_CACHE_DIR", self.dir.join("cache"))
            .env("AHSARE_NATIVE", "0")
            .env("AHSARE_PLAIN_ERRORS", "1")
            .output()
            .expect("ahsare runs")
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).replace("\r\n", "\n")
}

const GOOD: &str = "fn clamp(x: Int, lo: Int, hi: Int) -> Int:
    requires lo <= hi
    ensures result >= lo and result <= hi
    if x < lo:
        return lo
    if x > hi:
        return hi
    return x

fn halvings(n: Int) -> Int:
    requires n >= 1
    count = 0
    while n > 1:
        invariant n >= 1 and count >= 0
        decreases n
        n = n / 2
        count += 1
    return count

print(clamp(7, 1, 5), halvings(1000))
";

const BAD: &str = "fn bad_abs(x: Int) -> Int:
    ensures result >= 0
    if x > 5:
        return x
    return x + 3
";

const OPEN: &str = "fn area(w: Int, h: Int) -> Int:
    requires w >= 2 and h >= 2 and w <= 1000 and h <= 1000
    ensures result % w == 0
    return w * h
";

#[test]
fn prove_reports_what_holds_for_every_input() {
    let bench = Bench::new("good");
    bench.write("good.ahs", GOOD);
    let out = bench.run(&["prove", "good.ahs"]);
    let printed = text(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "{printed}{}", text(&out.stderr));
    assert!(
        printed.contains("function  proved  clamp: for every Int x, lo, hi that meets `requires`"),
        "{printed}"
    );
    assert!(printed.contains("decreases n  (line 15)"), "{printed}");
    assert!(
        printed.trim_end().ends_with("2 proved, 0 failed, 0 open"),
        "{printed}"
    );

    let out = bench.run(&["prove", "good.ahs", "--json"]);
    let record: serde_json::Value = serde_json::from_slice(&out.stdout).expect("one JSON record");
    assert_eq!(record["kind"], "prove");
    assert_eq!(record["ok"], true);
    assert_eq!(record["proved"], 2);
    assert_eq!(record["functions"][0]["status"], "proved");
}

#[test]
fn a_broken_line_is_shown_as_a_call_and_fails_the_command() {
    let bench = Bench::new("bad");
    bench.write("bad.ahs", BAD);
    let out = bench.run(&["prove", "bad.ahs"]);
    let printed = text(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{printed}");
    assert!(
        printed.contains("function  FAILED  bad_abs: counterexample bad_abs(-"),
        "{printed}"
    );
    assert!(
        printed.contains("Guarantee broken: `bad_abs` ensures result >= 0"),
        "{printed}"
    );
}

#[test]
fn an_open_function_fails_only_with_strict() {
    let bench = Bench::new("open");
    bench.write("open.ahs", OPEN);
    let out = bench.run(&["prove", "open.ahs"]);
    let printed = text(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "{printed}");
    assert!(printed.contains("function  open    area"), "{printed}");
    assert_eq!(
        bench.run(&["prove", "open.ahs", "--strict"]).status.code(),
        Some(1)
    );
}

#[test]
fn a_run_prints_the_same_with_and_without_the_proved_checks() {
    let bench = Bench::new("run");
    bench.write("good.ahs", GOOD);
    let trusted = bench.run(&["run", "good.ahs"]);
    let again = bench.run(&["run", "good.ahs"]);
    let checked = bench.run(&["run", "--all-checks", "good.ahs"]);
    assert_eq!(text(&trusted.stdout), "5 9\n");
    for other in [&again, &checked] {
        assert_eq!(text(&other.stdout), text(&trusted.stdout));
        assert_eq!(text(&other.stderr), text(&trusted.stderr));
        assert_eq!(other.status.code(), trusted.status.code());
    }
    // The proved lines of this text are kept beside the built programs. The first run
    // printed what the run with every check printed (it ended first), and a process of its
    // own worked the proofs out for the next run.
    let kept = || {
        std::fs::read_dir(bench.dir.join("cache"))
            .map(|d| {
                d.flatten()
                    .filter(|e| e.path().extension().is_some_and(|x| x == "proved"))
                    .count()
            })
            .unwrap_or(0)
    };
    let waited = std::time::Instant::now();
    while kept() == 0 && waited.elapsed() < std::time::Duration::from_secs(60) {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert_eq!(kept(), 1);

    // A line that is wrong for some input keeps its check.
    bench.write(
        "bad.ahs",
        &format!("{BAD}\nprint(bad_abs(9))\nprint(bad_abs(-8))\n"),
    );
    let out = bench.run(&["run", "bad.ahs"]);
    assert_eq!(text(&out.stdout), "9\n");
    assert!(
        text(&out.stderr).contains("Guarantee broken"),
        "{}",
        text(&out.stderr)
    );
    assert_eq!(out.status.code(), Some(1));
}

#[test]
fn the_jit_takes_a_program_whose_lines_are_all_proved() {
    let bench = Bench::new("jit");
    bench.write("good.ahs", GOOD);
    let out = bench.run(&["run", "--jit", "--require-jit", "good.ahs"]);
    // Where this build has no JIT the flag is refused by name; otherwise the program runs.
    let err = text(&out.stderr);
    if err.contains("built without") || err.contains("not available") {
        return;
    }
    assert_eq!(out.status.code(), Some(0), "{err}");
    assert_eq!(text(&out.stdout), "5 9\n");
    // With every check kept, the checks call into the dynamic runtime and the JIT declines.
    let out = bench.run(&["run", "--jit", "--require-jit", "--all-checks", "good.ahs"]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
}

#[test]
fn help_names_the_command_and_the_option() {
    let bench = Bench::new("help");
    let out = bench.run(&["help", "all"]);
    let printed = format!("{}{}", text(&out.stdout), text(&out.stderr));
    assert!(
        printed.contains("ahsare prove <file.ahs> [--json] [--strict]"),
        "{printed}"
    );
    assert!(printed.contains("--all-checks"), "{printed}");
}

#[test]
fn the_skill_folder_is_printed_and_installed() {
    let bench = Bench::new("skill");
    let page = text(&bench.run(&["skill"]).stdout);
    assert!(page.starts_with("---\nname: ahsare\n"), "{page}");
    // It is read in every session: what it costs is part of what the language costs.
    assert!(page.len() < 1500, "{} bytes", page.len());
    assert!(text(&bench.run(&["skill", "language"]).stdout).contains("# Writing and proving"));
    assert!(text(&bench.run(&["skill", "proving"]).stdout).contains("# Getting a line proved"));
    assert!(text(&bench.run(&["skill", "errors"]).stdout).contains("# Errors and what to write"));
    let out = bench.run(&["skill", "--install", "skills"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let root = bench.dir.join("skills").join("ahsare");
    assert_eq!(
        std::fs::read_to_string(root.join("SKILL.md"))
            .unwrap()
            .replace("\r\n", "\n"),
        page
    );
    assert!(root.join("references").join("proving.md").is_file());
    assert!(root.join("references").join("errors.md").is_file());
    assert_eq!(bench.run(&["skill", "nothing"]).status.code(), Some(1));
}

#[test]
fn planted_faults_are_listed_with_the_call_that_shows_them() {
    let bench = Bench::new("faults");
    bench.write(
        "count.ahs",
        "fn count_positive(xs: List[Int]) -> Int:\n    ensures result >= 0 and result <= len(xs)\n    n = 0\n    for x in xs:\n        if x > 0:\n            n += 1\n    return n\n",
    );
    let plain = text(&bench.run(&["prove", "count.ahs"]).stdout);
    assert!(!plain.contains("faults"), "{plain}");
    let out = bench.run(&["prove", "count.ahs", "--faults"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let printed = text(&out.stdout);
    assert!(
        printed.contains("faults: 3 of 6 planted faults are noticed by a line; these are not:"),
        "{printed}"
    );
    assert!(
        printed.contains(
            "line 6, the statement was left out: then count_positive([1]) returns 0, not 1"
        ),
        "{printed}"
    );
    let json = text(
        &bench
            .run(&["prove", "count.ahs", "--faults", "--json"])
            .stdout,
    );
    assert!(json.contains("\"not_noticed\""), "{json}");
    assert!(text(&bench.run(&["help", "all"]).stdout).contains("--faults"));
}

#[test]
fn fix_writes_the_example_lines_that_notice_the_faults() {
    let bench = Bench::new("fix");
    let source = "\
fn count_positive(xs: List[Int]) -> Int:
    ensures result >= 0 and result <= len(xs)
    n = 0
    for x in xs:
        if x > 0:
            n += 1
    return n

print(count_positive([1, -2, 3]))
";
    bench.write("count.ahs", source);
    // Without the option the line is named and the file is left alone.
    let out = bench.run(&["prove", "count.ahs", "--faults"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(
        text(&out.stdout).contains("add: example count_positive([0]) == 0"),
        "{}",
        text(&out.stdout)
    );
    assert_eq!(
        std::fs::read_to_string(bench.dir.join("count.ahs")).unwrap(),
        source
    );
    // With it the lines are in the file, and the report is of the file as it is now.
    let out = bench.run(&["prove", "count.ahs", "--fix"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let shown = text(&out.stdout);
    assert!(
        shown.contains("faults: all 6 planted faults are noticed"),
        "{shown}"
    );
    assert!(shown.contains("`example` lines to count.ahs:"), "{shown}");
    let fixed = std::fs::read_to_string(bench.dir.join("count.ahs")).unwrap();
    assert!(
        fixed.contains(
            "    ensures result >= 0 and result <= len(xs)\n    example count_positive(["
        ),
        "{fixed}"
    );
    // The program still runs and prints what it printed.
    let run = bench.run(&["run", "count.ahs"]);
    assert_eq!(text(&run.stdout).trim(), "2", "{}", text(&run.stderr));
    // A second pass adds nothing and changes nothing.
    let out = bench.run(&["prove", "count.ahs", "--fix", "--json"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["examples_added"], serde_json::json!([]));
    assert_eq!(
        std::fs::read_to_string(bench.dir.join("count.ahs")).unwrap(),
        fixed
    );
}
