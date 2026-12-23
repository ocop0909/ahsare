//! `ahsare look` (docs/DESIGN_V100.md), each test on a folder of its own.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

struct Place(PathBuf);

impl Place {
    fn new(name: &str) -> Place {
        let p = std::env::temp_dir().join(format!("ahsare-look-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Place(p)
    }

    fn put(&self, name: &str, text: impl AsRef<[u8]>) {
        let p = self.0.join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    fn look(&self, args: &[&str], input: &str) -> (bool, String) {
        let mut c = Command::new(env!("CARGO_BIN_EXE_ahsare"))
            .arg("look")
            .args(args)
            .current_dir(&self.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        c.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
        let o = c.wait_with_output().unwrap();
        (
            o.status.success(),
            String::from_utf8(o.stdout).unwrap().replace('\\', "/"),
        )
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn has(out: &str, lines: &[&str]) {
    for l in lines {
        assert!(out.lines().any(|o| o == *l), "no line `{l}` in:\n{out}");
    }
}

#[test]
fn a_table_says_its_columns_and_where_its_odd_rows_are() {
    let p = Place::new("table");
    for month in 1..=2 {
        let mut t = String::from("day,region,qty,price\n");
        for i in 0..100 {
            let region = ["north", "south"][i % 2];
            let (qty, price) = match i {
                7 => (String::new(), "2.50".to_string()),
                8 => ("n/a".to_string(), "2.50".to_string()),
                9 => ("3".to_string(), "\"12,50\"".to_string()),
                _ => ((i % 9 + 1).to_string(), format!("{}.25", i + 1)),
            };
            t.push_str(&format!(
                "2025-{month:02}-{:02},{region},{qty},{price}\n",
                i % 28 + 1
            ));
            if i == 50 && month == 2 {
                t.push_str("day,region,qty,price\n\nshort,row\n");
            }
        }
        p.put(&format!("s/2025-{month:02}.csv"), t);
    }
    let (ok, out) = p.look(&["s"], "");
    assert!(ok, "{out}");
    has(
        &out,
        &[
            "s/2025-01.csv .. 2025-02.csv: 2 files with one header, a table of 200 rows, delimiter \",\"",
            "  day: text \"2025-01-01\" .. \"2025-02-28\"; 56 different",
            "  region: 2 values: north 100, south 100",
            "  qty: int x196 1..9; text x2 \"n/a\" (2025-01.csv:10, 2025-02.csv:10); empty x2 (2025-01.csv:9, 2025-02.csv:9); 10 different",
            "  the header again x1: 2025-02.csv:53",
            "  blank line x1: 2025-02.csv:54",
            "  a row of 2 fields, not 4 x1: 2025-02.csv:55",
        ],
    );
    assert!(
        out.contains("text x2 \"12,50\" (2025-01.csv:11, 2025-02.csv:11)"),
        "{out}"
    );
}

#[test]
fn json_says_its_paths_their_kinds_and_what_not_every_one_has() {
    let p = Place::new("json");
    let users: Vec<String> = (1..=100)
        .map(|i| {
            let key = if i == 7 { "display" } else { "name" };
            let amount = if i % 5 == 0 { i.to_string() } else { format!("\"{i}.50\"") };
            format!("{{\"id\": \"u{i}\", \"profile\": {{\"{key}\": \"N\"}}, \"amount\": {amount}, \"zone\": null}}")
        })
        .collect();
    p.put(
        "u.json",
        format!("{{\"data\": {{\"users\": [{}]}}}}", users.join(", ")),
    );
    p.put("u.jsonl", users.join("\n"));
    let (ok, out) = p.look(&["u.json"], "");
    assert!(ok, "{out}");
    has(
        &out,
        &[
            "u.json: JSON",
            "  data.users: 100 entries",
            "  data.users[].id: text \"u1\" .. \"u100\"; all different",
            "  data.users[].profile: not every one has: name in 99 of 100; display in 1 of 100 ([6])",
            "  data.users[].amount: text of a number x80 1.50..99.50; int x20 5..100; all different",
            "  data.users[].zone: null",
        ],
    );
    let (_, out) = p.look(&["u.jsonl"], "");
    has(
        &out,
        &[
            "u.jsonl: JSON, one value on each of 100 lines",
            "  amount: text of a number x80 1.50..99.50; int x20 5..100; all different",
        ],
    );
}

#[test]
fn a_log_says_its_words_and_the_lines_of_another_form() {
    let p = Place::new("log");
    let mut t = String::new();
    for i in 0..200 {
        let level = if i % 50 == 0 { "ERROR" } else { "INFO" };
        t.push_str(&format!(
            "2025-02-03T00:{:02}:{:02}Z {level} /a/{} {}ms\n",
            i / 60,
            i % 60,
            i % 40,
            i * 7 % 199 + 1
        ));
        if i == 100 {
            t.push_str("Traceback (most recent call last):\n  File \"app.py\", line 3\n");
        }
    }
    let (ok, out) = p.look(&["-"], &t);
    assert!(ok, "{out}");
    has(
        &out,
        &[
            "-: 202 lines of text",
            "    word 2: 2 values: INFO 196, ERROR 4",
            "    word 3: text \"/a/0\" .. \"/a/39\"; 40 different",
            "    word 4: number with \"ms\" after it, 1..199 (largest: line 145)",
            "  other lines: 2",
            "    x1 (line 102): Traceback (most recent call last):",
        ],
    );
}

#[test]
fn a_folder_says_its_names_and_what_is_in_it_once() {
    let p = Place::new("folder");
    p.put("TASK.md", "Do it.\n");
    p.put("in/a b.txt", "same");
    p.put("in/c.txt", "same");
    p.put("in/d.txt", "other");
    p.put(".env", "KEY=hidden-word");
    p.put("node_modules/x/y.js", "1");
    p.put("raw.bin", [0u8, 1, 2]);
    let (ok, out) = p.look(&["TASK.md", "."], "");
    assert!(ok, "{out}");
    has(
        &out,
        &[
            "TASK.md: all of its 7 bytes:",
            ".: 6 files (name and bytes)",
            "  in/: \"a b.txt\" 4, c.txt 4, d.txt 5",
            "    of one content: \"a b.txt\" = \"c.txt\"",
            ".env: may hold a secret, not shown",
            "raw.bin: 3 bytes, not text",
        ],
    );
    assert_eq!(out.matches("Do it.").count(), 1, "{out}");
    assert!(!out.contains("hidden-word"), "{out}");
    assert!(out.contains("node_modules/ (not looked into)"), "{out}");
    let (ok, out) = p.look(&["gone.csv"], "");
    assert!(!ok && out.contains("gone.csv: is not there"), "{out}");
}

#[test]
fn a_printed_report_is_told_by_its_columns() {
    let p = Place::new("report");
    let names = ["Bolt M8", "Lamp", "Steel plate 2 mm", "Cable, red long"];
    let mut t = String::new();
    for i in 0..60 {
        if i % 30 == 0 {
            t.push_str(&format!("{:>40} PAGE {}\n", "STOCK REPORT", i / 30 + 1));
            t.push_str(&format!(
                "{:<10}{:<20}{:>9}\n{}\n",
                "CODE",
                "NAME",
                "QTY",
                "-".repeat(39)
            ));
        }
        let qty = match i {
            7 => "12-".to_string(),
            i if i % 2 == 0 => format!("{},{:03}", i % 9 + 1, i),
            i => (i * 3).to_string(),
        };
        t.push_str(&format!("P{i:03}-7    {:<20}{qty:>9}\n", names[i % 4]));
    }
    p.put("stock.txt", t);
    let (ok, out) = p.look(&["stock.txt"], "");
    assert!(ok, "{out}");
    has(
        &out,
        &[
            "  the names of the columns stand in line 2 and again: line 35",
            "    CODE, characters 1-6: text \"P000-7\" .. \"P059-7\"; all different",
            "    NAME, characters 11-26: 4 values: Bolt M8 15, \"Cable, red long\" 15, Lamp 15, Steel plate 2 mm 15",
        ],
    );
    assert!(out.contains("text x1 \"12-\" (line 11)"), "{out}");
    assert!(
        out.contains("number with marks between thousands x30 1,000..9,"),
        "{out}"
    );
}

#[test]
fn json_among_the_lines_of_a_log_and_one_of_many_small_files() {
    let p = Place::new("mixed");
    let mut t = String::new();
    for i in 0..60 {
        t.push_str(&format!("10.0.0.{i} GET /a {}\n", 200 + i));
    }
    for i in 0..60 {
        let user = if i == 3 {
            "{\"anon\": 1}".to_string()
        } else {
            format!("\"u{i}\"")
        };
        t.push_str(&format!("{{\"ip\": \"10.0.0.{i}\", \"user\": {user}}}\n"));
    }
    p.put("a.log", t);
    for i in 0..5 {
        p.put(&format!("conf/h{i}.ini"), format!("[a]\nport = 80{i}\n"));
    }
    let (ok, out) = p.look(&["."], "");
    assert!(ok, "{out}");
    has(
        &out,
        &[
            "  60 lines of JSON, the first is line 61:",
            "    ip: text \"10.0.0.0\" .. \"10.0.0.59\"; all different",
            "    user: an object in 1 of 60; text \"u0\" .. \"u59\"; all different",
            "port = 800",
        ],
    );
    assert!(!out.contains("port = 801"), "{out}");
}
