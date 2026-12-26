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

const RUST: &str = r#"//! Prices.
/// The most a customer gets off, in percent.
const MOST_OFF: u32 = 30;

pub struct Cart {
    items: Vec<u32>,
}

impl Cart {
    /// What is to be paid after the discount.
    pub fn total(
        &self,
        off: u32,
    ) -> u32 {
        let all = self.items.iter();
        let sum: u32 = all.sum();
        sum - sum * off.min(MOST_OFF) / 100
    }
}

fn bill(cart: &Cart) -> String {
    // total: not a use
    format!("{}", cart.total(10))
}

trait Shown {
    fn shown(
        &self,
    ) -> String;
    fn other(&self);
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_total() {
        assert_eq!(Cart { items: vec![] }.total(1), 0);
    }
}
"#;
const PYTHON: &str = "RATES = {\n    'a': 1,\n}\n\nclass Store:\n    @property\n    def size(self):\n        return len(self.rows)\n\n    def load(self,\n             path):\n        self.rows = open(path).read()\n\ndef main():\n    print(Store().size, RATES)\n";
const SCRIPT: &str = "export class Shop {\n  async open(door) {\n    if (door) {\n      this.go(door);\n    }\n  }\n}\n\nexport const add = (a, b) => {\n  return a + b;\n};\n\nfunction run() {\n  add(1, 2);\n}\n";

#[test]
fn source_says_its_definitions() {
    let p = Place::new("outline");
    let long = "// nothing but a line to make it long\n".repeat(200);
    p.put("a.rs", format!("{RUST}{long}"));
    p.put("b.py", format!("{PYTHON}{}", long.replace("//", "#")));
    p.put("c.js", format!("{SCRIPT}{long}"));
    let (ok, out) = p.look(&["a.rs", "b.py", "c.js"], "");
    assert!(ok, "{out}");
    has(
        &out,
        &[
            "3-3 const MOST_OFF: u32 = 30;",
            "5-7 pub struct Cart",
            "9-19 impl Cart",
            "11-18   pub fn total(&self, off: u32) -> u32",
            "21-24 fn bill(cart: &Cart) -> String",
            "27-29   fn shown(&self) -> String;",
            "30-30   fn other(&self);",
            "and 1 tests",
            "1-3 RATES =",
            "5-12 class Store:",
            "7-8   def size(self):",
            "10-12   def load(self, path):",
            "14-15 def main():",
            "1-7 export class Shop",
            "9-11 export const add = (a, b) =>",
            "13-15 function run()",
        ],
    );
}

#[test]
fn a_name_says_its_definition_and_its_uses() {
    let p = Place::new("names");
    p.put("src/a.rs", RUST);
    p.put("src/b.py", PYTHON);
    p.put("c.js", SCRIPT);
    let (ok, out) = p.look(&["total"], "");
    assert!(ok, "{out}");
    has(
        &out,
        &[
            "== src/a.rs:10-18",
            "        sum - sum * off.min(MOST_OFF) / 100",
            "-- src/a.rs:3 const MOST_OFF: u32 = 30;",
            "== total is used in 1 lines",
            " 23 in bill: format!(\"{}\", cart.total(10))",
            "in tests: src/a.rs (1)",
        ],
    );
    let (ok, out) = p.look(&["src", "Store.size", "zzqq"], "");
    assert!(!ok, "{out}");
    has(
        &out,
        &[
            "== src/b.py:6-8",
            " 15 in main: print(Store().size, RATES)",
            "zzqq: is not there: no file, and no source file here says this name",
        ],
    );
    let (ok, out) = p.look(&["what is paid after a discount"], "");
    assert!(ok, "{out}");
    has(&out, &["== src/a.rs:10-18 in total", "-- src/a.rs:3 const MOST_OFF: u32 = 30;"]);
    // A word that can only be a name is one.
    p.put("src/d.py", "def parse_all(x):\n    return x\n");
    let (ok, out) = p.look(&["read a whole text with parse_all"], "");
    assert!(ok, "{out}");
    has(&out, &["== src/d.py:1-2", "== parse_all is used in 0 lines"]);
    let (ok, out) = p.look(&["the discount subtracted from a sum"], "");
    assert!(ok && out.contains("the functions nearest to these words"), "{out}");
    has(&out, &["== src/a.rs:10-18"]);
}

#[test]
fn what_models_ask_of_other_peoples_javascript() {
    let p = Place::new("js");
    p.put(
        "src/map.js",
        "function Map(a) {\n  this.a = a;\n}\n\n/** Sets it. */\nMap.prototype.setIt =\n  function Map_setIt(k) {\n    this.k = k;\n  };\n\nMap.prototype.toJSON = function Map_toJSON() {\n  return this.setIt(1024 * 64);\n};\n",
    );
    let mut long = String::from("const parse = (input) => {\n");
    for i in 0..60 {
        long.push_str(&format!("  step({i});\n"));
    }
    long.push_str("  throw new Error(`Input length: ${n}, exceeds the maximum: ${max}`);\n};\n");
    p.put("src/parse.js", long);
    let (ok, out) = p.look(&["src", "setIt", "Map_toJSON"], "");
    assert!(ok, "{out}");
    has(
        &out,
        &[
            "== src/map.js:5-9",
            "    this.k = k;",
            " 12 in toJSON: return this.setIt(1024 * 64);",
            "== src/map.js:11-13",
        ],
    );
    // Words that stand there just so are found before those that are only near.
    let (ok, out) = p.look(&["src", "exceeds the maximum", "1024 * 64", "length exceeds input"], "");
    assert!(ok, "{out}");
    has(
        &out,
        &[
            "1 lines say: exceeds the maximum",
            "== src/parse.js:54-63 in parse",
            "1 lines say: 1024 * 64",
            "== src/map.js:11-13 in toJSON",
            "1 lines say: length exceeds input",
        ],
    );
    let (ok, out) = p.look(&["src", "setIt|zzqq"], "");
    assert!(!ok && out.contains("== src/map.js:5-9") && out.contains("zzqq: is not there"), "{out}");
    // Many files are told by their names alone.
    for i in 0..12 {
        p.put(&format!("src/f{i}.js"), "exports.one = 1;\n");
    }
    let (ok, out) = p.look(&["src"], "");
    assert!(ok && out.contains("  ./: f0.js, f1.js, f10.js"), "{out}");
    assert!(!out.contains("exports.one") && !out.contains("Map(a)"), "{out}");
}

#[test]
fn byte_pages_keep_utf8_lines_and_resume_without_overlap() {
    let p = Place::new("bytes");
    let source = (1..=16)
        .map(|i| format!("item_{i} = 'şğü'\n"))
        .collect::<Vec<_>>()
        .join("");
    p.put("page.py", source);
    let (ok, all) = p.look(&["page.py"], "");
    assert!(ok && all.len() > 80);
    let mut joined = String::new();
    let mut start = 1;
    for _ in 0..=all.lines().count() {
        let (ok, text) = p.look(
            &["--bytes", "80", "--from", &start.to_string(), "page.py"],
            "",
        );
        assert!(ok && text.len() <= 80, "{text}");
        if let Some((part, next)) = text.rsplit_once("--from ") {
            let n = next.trim().parse::<usize>().unwrap();
            assert!(n > start);
            start = n;
            joined.push_str(part);
        } else {
            joined.push_str(&text);
            break;
        }
    }
    assert_eq!(joined, all);
    for args in [
        vec!["--bytes", "3", "page.py"],
        vec!["--bytes", "80", "--from", "0", "page.py"],
        vec!["--bytes", "80", "--from", "200", "page.py"],
        vec!["--bytes", "bad", "page.py"],
    ] {
        assert!(!p.look(&args, "").0);
    }
}

#[test]
fn issue_context_is_bounded_and_only_reads_the_named_source() {
    let p = Place::new("issue");
    p.put("other.py", "private_code = 44");
    let text = format!(
        "{}def amount_due():\n    return 'ödeme'\n",
        "pass\n".repeat(90)
    );
    p.put("billing.py", &text);
    let report = "Wrong amount_due on checkout\nSee ../other.py and other.py";
    let args = ["--bytes", "102", "--issue", "billing.py"];
    let (ok, out) = p.look(&args, report);
    assert!(ok && out.len() <= 102, "{out}");
    has(&out, &["def amount_due():", "    return 'ödeme'"]);
    assert!(!out.contains("private_code"));
    assert_eq!(p.look(&args, report).1, out);
    assert!(!p.look(&["--bytes", "3", "--issue", "billing.py"], report).0);
    assert!(!p.look(&args, "unrelatedidentifier").0);
    assert!(!p.look(&args, "").0);
    assert!(!p.look(&["--issue", "."], report).0);
    assert!(
        !p.look(
            &["--bytes", "100", "--from", "2", "--issue", "billing.py"],
            report
        )
        .0
    );
}

#[test]
fn issue_traceback_keeps_the_reported_line() {
    let p = Place::new("traceback");
    p.put("sample.py", "first = 1\nsecond = 2\nthird = 3\n");
    let (ok, out) = p.look(
        &["--bytes", "28", "--issue", "sample.py"],
        "  File \"folder/sample.py\", line 2, in run",
    );
    assert!(ok && out.contains("second = 2") && out.len() <= 28, "{out}");
}
