//! `ahsare guide` prints the one-page reference, and the program on that page, saved to a file
//! and run with `ahsare run`, prints exactly the output the page lists.

use std::process::Command;

fn ahsare(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_ahsare"))
        .args(args)
        .output()
        .expect("run ahsare")
}

#[test]
fn the_guide_program_prints_what_the_guide_says() {
    let guide = ahsare(&["guide"]);
    assert!(guide.status.success());
    let page = String::from_utf8(guide.stdout)
        .expect("utf-8")
        .replace("\r\n", "\n");
    let body = page
        .split_once("```ahsare\n")
        .and_then(|(_, rest)| rest.split_once("```"))
        .map(|(body, _)| body)
        .expect("the guide has one program");
    let (code, expected) = body.split_once("# output:\n").expect("an output list");
    let expected: Vec<&str> = expected
        .lines()
        .map(|l| l.strip_prefix("# ").unwrap_or(l))
        .collect();

    let dir = std::env::temp_dir().join(format!("ahsare_guide_cli_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("guide.ahs");
    std::fs::write(&file, code).unwrap();
    let run = ahsare(&["run", "--no-return-value", file.to_str().unwrap()]);
    let stdout = String::from_utf8(run.stdout)
        .expect("utf-8")
        .replace("\r\n", "\n");
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(stdout.lines().collect::<Vec<_>>(), expected);
    let _ = std::fs::remove_dir_all(&dir);
}
