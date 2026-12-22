//! `examples/showcase` is what the README and the release notes of 0.4.0-alpha.10 point a
//! first reader to, so every claim it makes about the two programs is run here: the program
//! prints what its Python twin printed, the twin is the same text without the contract lines
//! and also runs under `ahsare run` with the same output, `slot` is proved, and the tool
//! script runs against the demo server with its plan.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const EXE: &str = env!("CARGO_BIN_EXE_ahsare");

fn folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/showcase")
}

fn read(name: &str) -> String {
    std::fs::read_to_string(folder().join(name))
        .unwrap_or_else(|err| panic!("cannot read examples/showcase/{name}: {err}"))
        .replace("\r\n", "\n")
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).replace("\r\n", "\n")
}

fn ahsare(dir: &Path, args: &[&str]) -> Output {
    Command::new(EXE)
        .args(args)
        .current_dir(dir)
        .env_remove("AHSARE_TOOLS")
        .env_remove("AHSARE_JIT")
        .env("AHSARE_NATIVE", "0")
        .output()
        .expect("run ahsare")
}

#[test]
fn the_python_twin_is_the_same_text_without_the_contract_lines() {
    let ahs = read("showcase.ahs");
    let twin: Vec<String> = ahs
        .lines()
        .skip_while(|line| line.starts_with('#') || line.is_empty())
        .filter(|line| !line.starts_with("    requires ") && !line.starts_with("    ensures "))
        .map(|line| {
            line.replace(
                "def slot(gap: Int, last: Int) -> Int:",
                "def slot(gap, last):",
            )
        })
        .collect();
    let python = read("showcase.py");
    assert_eq!(twin.join("\n").trim_end(), python.trim_end());
}

#[test]
fn the_program_prints_what_its_python_twin_printed() {
    let out = ahsare(&folder(), &["run", "showcase.ahs"]);
    assert!(out.status.success(), "stderr: {}", text(&out.stderr));
    assert_eq!(text(&out.stdout), read("expected.txt"));
}

#[test]
fn the_python_twin_also_runs_under_ahsare_with_the_same_output() {
    let out = ahsare(&folder(), &["run", "showcase.py"]);
    assert!(out.status.success(), "stderr: {}", text(&out.stderr));
    assert_eq!(text(&out.stdout), read("expected.txt"));
}

#[test]
fn slot_is_proved_for_every_input() {
    let out = ahsare(&folder(), &["prove", "showcase.ahs"]);
    let stdout = text(&out.stdout);
    assert!(
        out.status.success(),
        "stdout: {stdout}\nstderr: {}",
        text(&out.stderr)
    );
    assert!(
        stdout.contains("function  proved  slot: for every Int gap, last that meets `requires`"),
        "{stdout}"
    );
    assert!(
        stdout.contains("no such input stops it with an error"),
        "{stdout}"
    );
    assert!(stdout.contains("1 proved, 0 failed, 0 open"), "{stdout}");
}

#[test]
fn the_tool_script_runs_against_the_demo_server_and_plans_its_change() {
    // The folder's tools file names `ahsare` on the path; here it is the binary under test.
    let mut config: serde_json::Value = serde_json::from_str(&read("tools.json")).unwrap();
    assert_eq!(config["mcpServers"]["shop"]["command"], "ahsare");
    assert_eq!(config["ahsare"]["max_calls"], 60);
    config["mcpServers"]["shop"]["command"] = serde_json::Value::String(EXE.to_string());
    let dir = std::env::temp_dir().join(format!("ahsare_showcase_cli_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("tools.json"), config.to_string()).unwrap();
    std::fs::write(dir.join("shop_report.ahs"), read("shop_report.ahs")).unwrap();

    let out = ahsare(&dir, &["run", "--tools", "tools.json", "shop_report.ahs"]);
    let (stdout, stderr) = (text(&out.stdout), text(&out.stderr));
    assert!(out.status.success(), "stdout: {stdout}\nstderr: {stderr}");
    assert_eq!(
        stdout,
        "Pelin A: 3 paid orders, 1315.00\nDeniz B: 3 paid orders, 1260.50\n\
         Ada A: 1 paid orders, 886.00\n9 customers in Izmir\n"
    );
    assert!(
        stderr.contains("planned, NOT carried out: 1 change(s)"),
        "{stderr}"
    );
    assert!(
        stderr.contains(
            r#"1. shop.add_note {"customer":"C10","text":"top customer of the quarter"}"#
        ),
        "{stderr}"
    );
    assert!(stderr.contains("tools: 11 tool calls"), "{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}
