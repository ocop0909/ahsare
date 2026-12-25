//! A comparison must account for every attempt, including failures.
use serde_json::{json, Value};
use std::io::Write;
use std::process::{Command, Output, Stdio};

fn report(input: Value) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_ahsare"))
        .args(["cost", "report", "-", "--json"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    write!(child.stdin.take().unwrap(), "{input}").unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn failures_count_in_the_price_of_a_success() {
    let ok = json!({"read":100,"out":10,"turns":2,"cost":0.25,"ok":true});
    let bad = json!({"read":80,"out":20,"turns":4,"cost":0.5,"ok":false,"said":"private"});
    let out = report(json!([
        [0, "plain", "a", ok],
        [0, "ahsare", "a", bad],
        [1, "plain", "a", ok],
        [1, "ahsare", "a", ok]
    ]));
    assert!(out.status.success(), "{out:?}");
    let r: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(r["ahsare"]["passed"], 1);
    assert_eq!(r["ahsare"]["tokens"], 210);
    assert_eq!(r["ahsare"]["failed_usd"], 0.5);
    assert_eq!(r["ahsare"]["usd_per_pass"], 0.75);
    assert_eq!(r["plain"]["usd_per_pass"], 0.25);
    assert_eq!(r["usd_change_pct"], 50.0);
    assert!(!r.to_string().contains("private"));
}

#[test]
fn refuse_partial_duplicate_or_invalid_records() {
    let v = json!({"read":1,"out":2,"turns":1,"cost":0.0,"ok":true});
    let a = json!([0, "plain", "a", v]);
    let b = json!([0, "ahsare", "a", v]);
    for sample in [
        json!([]),
        json!([a]),
        json!([a, b, a]),
        json!([a, [1, "ahsare", "a", v]]),
        json!([a, [0, "ahsare", "a", {}]]),
        json!([a, b, [1, "plain", "b", v], [1, "ahsare", "b", v]]),
    ] {
        let o = report(sample);
        assert!(!o.status.success());
        assert!(o.stdout.is_empty());
    }
}

#[test]
fn legacy_rows_and_zero_denominators() {
    let v = json!({"ctx":5,"out":2,"turns":1,"cost":0,"ok":false});
    let o = report(json!([[0, "plain", "a", v], [0, "skill", "a", v]]));
    assert!(o.status.success());
    let r: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(r["ahsare"]["input"], 5);
    assert!(r["ahsare"]["usd_per_pass"].is_null());
    assert!(r["usd_change_pct"].is_null());
}
