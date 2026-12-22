//! Tests for docs/DESIGN_V68.md: a built program reads its command line (`sys.argv`) and
//! standard input (`input()`, `sys.stdin`) as the interpreter does.

use crate::aot_dyn_tests::{compile_native, native_toolchain_ready};
use std::io::Write;
use std::process::{Command, Stdio};

fn python(src: &str) -> String {
    format!("{src}{}\n", crate::lexer::PYTHON_RULES_LINE)
}

/// The built program run with `args` and `input` on its standard input: (succeeded, stdout,
/// stderr).
fn built(src: &str, args: &[&str], input: &str) -> (bool, String, String) {
    let tokens = crate::lexer::lex(src).unwrap();
    let program = crate::parser::parse(&tokens).unwrap();
    crate::checker::check_program(&program).unwrap();
    let c = crate::aot_dyn::emit_dynamic_c99(&program, "io.py").unwrap();
    let bin = compile_native(src, &c);
    let mut child = Command::new(&bin)
        .args(args)
        .env("AHSARE_ARGV0", "io.py")
        .env("ASAN_OPTIONS", "detect_leaks=1")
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
    let _ = std::fs::remove_file(&bin);
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

const READER: &str = "import sys\nn = int(input())\nname = input()\ntotal = 0\nfor line in sys.stdin:\n    total += sum(int(p) for p in line.split())\nprint(n, name, total, sys.argv)\n";

#[test]
fn a_built_program_reads_its_arguments_and_input() {
    if !native_toolchain_ready() {
        return;
    }
    let (ok, out, err) = built(
        &python(READER),
        &["one", "2"],
        "3\r\nAda\n1 2 3\n4 5\n\n6",
    );
    assert!(ok, "{err}");
    assert_eq!(out, "3 Ada 21 ['io.py', 'one', '2']\n");
}

#[test]
fn the_interpreter_reads_a_copy_given_by_the_host_the_same_way() {
    // `ahsare run` reads a piped input once and gives the interpreter a copy (the built
    // program racing it gets the same bytes); lines are taken from the copy as from stdin.
    crate::set_program_stdin(Some(b"3\r\nAda\n1 2 3\n4 5\n\n6".to_vec()));
    let read = |mode: i64| match crate::pyrt::read_stdin(mode, "input()") {
        Ok(crate::Value::Str(s)) => s.to_string(),
        other => panic!("{other:?}"),
    };
    let got = [read(2), read(2), read(1), read(0), read(1)];
    crate::set_program_stdin(None);
    assert_eq!(got, ["3", "Ada", "1 2 3\n", "4 5\n\n6", ""]);
}

#[test]
fn input_at_the_end_of_input_stops_with_the_interpreters_words() {
    if !native_toolchain_ready() {
        return;
    }
    let (ok, out, err) = built(&python("print(\"before\")\nx = input()\nprint(x)\n"), &[], "");
    assert!(!ok);
    assert_eq!(out, "before\n");
    assert_eq!(
        err.lines().next(),
        Some("error: `input()`: standard input has no more lines (EOFError)")
    );
}

#[test]
fn all_of_standard_input_at_once() {
    if !native_toolchain_ready() {
        return;
    }
    let src = "import sys\ntext = sys.stdin.read()\nwords = text.split()\nfreq = {}\nfor w in words:\n    freq[w] = freq.get(w, 0) + 1\nprint(len(text), freq)\n";
    let (ok, out, err) = built(&python(src), &[], "b a\nb é\n");
    assert!(ok, "{err}");
    assert_eq!(out, "8 {'b': 2, 'a': 1, 'é': 1}\n");
}
