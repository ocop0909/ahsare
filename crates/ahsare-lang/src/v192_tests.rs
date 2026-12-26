//! Tests for docs/DESIGN_V192.md: a function that reads a file (`open(path)`, `with open(..)
//! as f`) is worked out on several cores like any function that changes nothing, and a loop
//! whose passes write a file keeps such a call in order.

use super::*;
use std::sync::atomic::Ordering;

fn python(src: &str) -> String {
    format!("{src}{}\n", crate::lexer::PYTHON_RULES_LINE)
}

fn taken(src: &str) -> (usize, usize) {
    let mut program =
        crate::parser::parse(&crate::lexer::lex(&python(src)).expect("lex")).expect("parse");
    crate::par::parallelize(&mut program);
    crate::par::TAKEN.with(|t| t.get())
}

fn run(src: &str) -> Vec<String> {
    crate::interpreter::PAR_FORCE.store(true, Ordering::Relaxed);
    match AhsareInterpreter::from_source_keeping_output(&python(src)) {
        Ok(interp) => interp.logs().to_vec(),
        Err((e, logs)) => panic!("{logs:?}\n{e}"),
    }
}

/// A directory of its own for one test, with `n` small files in it.
fn files(test: &str, n: usize) -> String {
    let dir = std::env::temp_dir().join(format!("ahsare_v192_{test}_{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    for i in 0..n {
        std::fs::write(dir.join(format!("f{i}.txt")), "a b c ".repeat(i + 1)).expect("write");
    }
    dir.to_string_lossy().replace('\\', "/")
}

const READ: &str = "def words(p):\n    with open(p) as f:\n        return len(f.read().split())\ndef size(p):\n    return len(open(p).read())\ndef by_lines(p):\n    n = 0\n    with open(p) as f:\n        for line in f:\n            n += len(line)\n    return n\n";

#[test]
fn a_function_that_reads_a_file_goes_side_by_side() {
    let src = format!("{READ}print([words(\"d/f\" + str(i) + \".txt\") for i in range(8)])\n");
    assert_eq!(taken(&src).0, 1, "the comprehension is worked out on several cores");
    let src = format!("{READ}out = []\nfor i in range(8):\n    out.append(size(\"d/f\" + str(i) + \".txt\"))\nprint(out)\n");
    assert_eq!(taken(&src).1, 1, "the loop's calls are worked out ahead");
}

#[test]
fn a_loop_that_writes_a_file_reads_in_order() {
    let src = format!("{READ}out = []\nfor i in range(8):\n    out.append(size(\"d/z.txt\"))\n    open(\"d/z.txt\", \"a\").write(\"c\")\nprint(out)\n");
    assert_eq!(taken(&src).1, 0, "no call worked out ahead of a write");
    // Reading line by line changed nothing before either: the same holds.
    let src = src.replace("size(", "by_lines(");
    assert_eq!(taken(&src).1, 0, "no call worked out ahead of a write");
}

#[test]
fn reads_side_by_side_print_what_one_core_prints() {
    let d = files("same", 12);
    let comp = run(&format!("{READ}print([words(\"{d}/f\" + str(i) + \".txt\") for i in range(12)])\n"));
    assert_eq!(comp, vec!["[3, 6, 9, 12, 15, 18, 21, 24, 27, 30, 33, 36]".to_string()]);
    std::fs::write(format!("{d}/z.txt"), "ab").expect("write");
    let grow = run(&format!("{READ}out = []\nfor i in range(12):\n    out.append(size(\"{d}/z.txt\"))\n    open(\"{d}/z.txt\", \"a\").write(\"c\")\nprint(out)\n"));
    assert_eq!(grow, vec!["[2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13]".to_string()]);
    std::fs::write(format!("{d}/z.txt"), "ab").expect("write");
    let grow = run(&format!("{READ}out = []\nfor i in range(12):\n    out.append(by_lines(\"{d}/z.txt\"))\n    open(\"{d}/z.txt\", \"a\").write(\"c\")\nprint(out)\n"));
    assert_eq!(grow, vec!["[2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13]".to_string()]);
    let _ = std::fs::remove_dir_all(&d);
}
