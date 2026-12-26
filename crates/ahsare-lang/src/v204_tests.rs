//! Tests for docs/DESIGN_V204.md: each loop of a script has its own tries at machine code,
//! and the padding and case helpers of texts work out their mode once.

use std::path::Path;

use crate::{source_for_path, AhsareInterpreter};

fn py(src: &str) -> Vec<String> {
    let src = source_for_path(Path::new("t.py"), src.to_string());
    match AhsareInterpreter::from_source(&src) {
        Ok(i) => i.logs,
        Err(e) => panic!("{e}\n{src}"),
    }
}

#[test]
fn a_report_in_three_loops_and_padded_texts() {
    let out = py(r#"rows = []
for i in range(3000):
    first = ("ada", "grace", "alan")[i % 3]
    last = ("lovelace", "hopper", "turing")[i * 7 % 3]
    rows.append((first + " " + last, i * 37 % 1000))
out = []
for name, code in rows:
    line = name.title().ljust(16) + str(code).zfill(5) + "|" + name.split()[1].capitalize().center(11, ".")
    out.append(line.swapcase() if code % 97 == 0 else line)
total = 0
for line in out:
    total += len(line.rstrip(".")) + line.count("|")
print(len(out), out[0], out[-1], total)
print("ünï".center(9, "ş"), "x".ljust(4, "é"), "-42".zfill(6), "ab".rjust(5, "0"))
"#);
    let want = [
        r#"3000 aDA lOVELACE    00000|..lOVELACE. Alan Turing     00963|...Turing.. 97000"#,
        r#"şşşünïşşş xééé -00042 000ab"#,
    ];
    assert_eq!(out, want);
}
