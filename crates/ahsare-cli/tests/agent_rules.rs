//! All inputs, policy files and undo journals live in isolated projects.
use serde_json::{json, Value};
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

const DRAFT: &str = "# @id S\nfn ship(p: Bool, n: Int) -> Bool:\n    return ?\n";
const RULE: &str = "never @id:S p=false=>true\nnever @id:S n=..299=>true\n";
const TABLE: &str = "p,n;true,299=>false;true,300=>true;false,300=>false";
const FILL: [&str; 5] = ["fill", "@id:S", "--infer", "--table", TABLE];

struct Shop(PathBuf);
impl Shop {
    fn new() -> Self {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "ahs-never-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(path.join("app/.git")).unwrap();
        let s = Self(path);
        s.put("main.ahs", &DRAFT.replace('?', "p and n >= 500"));
        s.put("ahsare.never", RULE);
        s
    }
    fn put(&self, file: &str, text: &str) {
        std::fs::write(self.0.join("app").join(file), text).unwrap();
    }
    fn read(&self, file: &str) -> String {
        std::fs::read_to_string(self.0.join("app").join(file)).unwrap()
    }
    fn run(&self, args: &[&str], input: &str) -> Output {
        let mut child = Command::new(env!("CARGO_BIN_EXE_ahsare"))
            .args(args)
            .current_dir(self.0.join("app"))
            .env("AHSARE_UNDO_DIR", self.0.join("undo"))
            .env("AHSARE_MEMORY_DIR", self.0.join("memory"))
            .env("AHSARE_MCP_ROOT", self.0.join("app"))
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
        child.wait_with_output().unwrap()
    }
    fn ok(&self, args: &[&str]) -> String {
        let out = self.run(args, "");
        assert!(out.status.success(), "{args:?} {out:?}");
        String::from_utf8(out.stdout).unwrap().trim_end().to_owned()
    }
    fn fail(&self, args: &[&str], code: &str) {
        let out = self.run(args, "");
        assert!(
            !out.status.success() && String::from_utf8_lossy(&out.stderr).contains(code),
            "{args:?} {out:?}"
        );
    }
    fn apply(&self, args: &[&str]) -> String {
        let preview = self.ok(args);
        let rev = preview.split_whitespace().next().unwrap();
        self.ok(&[args, &["--apply", rev]].concat())
    }
    fn mcp(&self, arguments: Value, err: bool) -> String {
        let req = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"ahsare_context","arguments":arguments}});
        let out = self.run(&["mcp"], &format!("{req}\n"));
        let reply: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(
            reply["result"]["isError"].as_bool().unwrap_or(false),
            err,
            "{reply}"
        );
        reply["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .into()
    }
}
impl Drop for Shop {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn check_and_list_by_stable_id() {
    let s = Shop::new();
    s.put("main.ahs", &s.read("main.ahs").replace("ship(", "renamed("));
    assert_eq!(
        s.ok(&["never", "check"]),
        "proved=2 functions=1 covered=4/6"
    );
    assert_eq!(
        s.ok(&["never", "list", "@id:S"]),
        "L1 never @id:S p=false=>true\nL2 never @id:S n=..299=>true"
    );
    s.fail(&["never", "check", "@id:MISSING"], "E_NO_RULE");
}

#[test]
fn json_and_exact_budget() {
    let s = Shop::new();
    let output = s.ok(&["never", "check", "--json"]);
    let record: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(record["covered"], 4);
    s.fail(
        &[
            "never",
            "check",
            "--json",
            "--bytes",
            &output.len().to_string(),
        ],
        "E_BUDGET",
    );
    assert_eq!(
        s.ok(&[
            "never",
            "check",
            "--json",
            "--bytes",
            &(output.len() + 1).to_string()
        ]),
        output
    );
}

#[test]
fn policy_overlap_detects_contradictions() {
    let s = Shop::new();
    s.put("ahsare.never", &format!("{RULE}never @id:S n=-4..4=>false"));
    s.fail(&["never", "check"], "E_NEVER_CONFLICT");
}

#[test]
fn coverage_reports_witnesses_and_strict_gate() {
    let s = Shop::new();
    assert_eq!(
        s.ok(&["never", "gaps", "@id:S"]),
        "p=true,n=300=>false\np=true,n=500=>true"
    );
    s.fail(&["never", "require", "@id:S"], "E_GAP");
    let extra = s.ok(&["never", "suggest", "@id:S"]);
    s.put("ahsare.never", &format!("{RULE}{extra}"));
    assert!(s.ok(&["never", "require", "@id:S"]).contains("covered=6/6"));
}

#[test]
fn learns_compact_exclusions_without_writing() {
    let s = Shop::new();
    std::fs::remove_file(s.0.join("app/ahsare.never")).unwrap();
    let rules = s.ok(&["never", "suggest", "@id:S"]);
    assert_eq!(rules.lines().count(), 3, "{rules}");
    assert!(!s.0.join("app/ahsare.never").exists());
    s.put("ahsare.never", &rules);
    s.ok(&["never", "require", "@id:S"]);
    s.fail(&["delta", "@id:S", "n>=500", "499"], "E_NEVER");
}

#[test]
fn find_redundant_exclusions() {
    let s = Shop::new();
    s.put("ahsare.never", &format!("{RULE}never @id:S n=5..10=>true"));
    assert_eq!(
        s.ok(&["never", "redundant"]),
        "L3 never @id:S n=5..10=>true"
    );
}

#[test]
fn explain_a_single_decision() {
    let s = Shop::new();
    assert_eq!(
        s.ok(&["never", "probe", "@id:S", "n=-2,p=false"]),
        "@id:S result=false covered lines=1,2"
    );
    assert!(s
        .ok(&["never", "probe", "@id:S", "p=true,n=499"])
        .contains("gap"));
    s.put("ahsare.never", "never @id:S n=500=>true");
    assert!(s
        .ok(&["never", "probe", "@id:S", "p=true,n=500"])
        .contains("violation"));
    s.fail(&["never", "probe", "@id:S", "n=500"], "E_CASE");
}

#[test]
fn boundary_table_transfers_to_a_new_function() {
    let s = Shop::new();
    let table = s.ok(&["never", "table", "@id:S"]);
    assert!(table.contains("true,499=>false") && table.contains("true,500=>true"));
    s.put(
        "draft.ahs",
        &DRAFT
            .replace("@id S", "@id D")
            .replace("ship(", "copy_rule("),
    );
    assert_eq!(
        s.ok(&["choices", "@id:D", "--infer", "--table", &table]),
        "p and n >= 500"
    );
    assert_eq!(s.ok(&["never", "examples", "@id:S"]).lines().count(), 6);
}

#[test]
fn transitive_rule_guards_a_dependency() {
    let s = Shop::new();
    s.put("main.ahs","import \"cart\" as c\n# @id S\nfn ship(p: Bool, n: Int) -> Bool:\n    return c.price(n,p)\n");
    s.put("cart.ahs","import \"fees\" (free)\nfn price(n: Int, member: Bool) -> Bool:\n    return free(member,n)\n");
    s.put(
        "fees.ahs",
        "# @id F\nfn free(vip: Bool, amount: Int) -> Bool:\n    return vip and amount >= 500\n",
    );
    s.fail(&["delta", "@id:F", "amount>=500", "299"], "p=true,n=299");
    s.apply(&["delta", "@id:F", "amount>=500", "300"]);
    s.ok(&["never", "check"]);
}

#[test]
fn preview_binds_manifest_and_rechecks_writes() {
    let s = Shop::new();
    let args = ["delta", "@id:S", "n>=500", "300"];
    let preview = s.ok(&args);
    let write = [
        &args[..],
        &["--apply", preview.split_whitespace().next().unwrap()],
    ]
    .concat();
    s.put("ahsare.never", &format!("# review\n{RULE}"));
    s.fail(&write, "E_STALE");
    s.put("ahsare.never", "never @id:S n=300=>true");
    s.fail(&write, "E_NEVER");
    s.fail(&["delta", "main.ahs", "ship", "n>=500", "300"], "E_NEVER");
    assert!(s.read("main.ahs").contains("500"));
}

#[test]
fn policy_cannot_be_edited_by_short_edit() {
    let s = Shop::new();
    let out = s.run(&["edit", "ahsare.never"], "s/299/199/\n");
    assert!(
        !out.status.success()
            && String::from_utf8_lossy(&out.stderr).contains("protected manifest"),
        "{out:?}"
    );
    assert_eq!(s.read("ahsare.never"), RULE);
}

#[test]
fn multi_file_edit_is_checked_before_first_write() {
    let s = Shop::new();
    s.put("other.ahs", "fn fee() -> Int:\n    return 40\n");
    let out = s.run(&["edit"], "@ other.ahs\ns/40/41/\n@ main.ahs\ns/500/299/\n");
    assert!(
        !out.status.success() && String::from_utf8_lossy(&out.stderr).contains("E_NEVER"),
        "{out:?}"
    );
    assert!(s.read("other.ahs").contains("40"));
    assert!(s.read("main.ahs").contains("500"));
    let ok = s.run(&["edit", "main.ahs"], "s/500/300/\n");
    assert!(ok.status.success(), "{ok:?}");
    assert!(s.read("main.ahs").contains("300"));
}

#[test]
fn fill_checked_rule_preserves_bytes_and_undo() {
    let s = Shop::new();
    let src = format!("# ?\r\n{}", DRAFT.replace('\n', "\r\n"));
    s.put("main.ahs", &src);
    let preview = s.ok(&FILL);
    assert!(preview.ends_with("p and n >= 300 never=2"), "{preview}");
    assert_eq!(s.read("main.ahs"), src);
    s.apply(&FILL);
    assert_eq!(
        s.read("main.ahs"),
        src.replace("return ?", "return p and n >= 300")
    );
    s.ok(&["undo"]);
    assert_eq!(s.read("main.ahs"), src);
}

#[test]
fn fill_requires_unambiguous_decision_and_current_revision() {
    let s = Shop::new();
    s.put("main.ahs", DRAFT);
    s.fail(
        &[
            "fill",
            "@id:S",
            "--infer",
            "--table",
            "p,n;true,299=>false;true,301=>true",
        ],
        "E_AMBIGUOUS",
    );
    let preview = s.ok(&FILL);
    let rev = preview.split_whitespace().next().unwrap();
    let write = [&FILL[..], &["--apply", rev]].concat();
    s.fail(&[&write[..], &["--bytes", "3"]].concat(), "E_BUDGET");
    s.put("other.ahs", "fn new_fn() -> Int:\n    return 7\n");
    s.fail(&write, "E_STALE");
    assert_eq!(s.read("main.ahs"), DRAFT);
}

#[test]
fn fill_fails_on_saved_regression_even_without_manifest() {
    let s = Shop::new();
    std::fs::remove_file(s.0.join("app/ahsare.never")).unwrap();
    s.fail(
        &[
            "delta",
            "@id:S",
            "n>=500",
            "300",
            "--preserve",
            "same",
            "--remember",
        ],
        "saved=",
    );
    s.put("main.ahs", DRAFT);
    s.fail(&FILL, "E_REGRESSION");
    assert_eq!(s.read("main.ahs"), DRAFT);
}

#[test]
fn fill_helpers_only_if_unique() {
    let s = Shop::new();
    s.put(
        "main.ahs",
        &format!("fn ready(p: Bool,n: Int) -> Bool:\n    return p and n >= 300\n{DRAFT}"),
    );
    s.fail(&["fill", "@id:S"], "E_AMBIGUOUS");
    s.apply(&["fill", "@id:S", "--table", TABLE]);
    assert!(s.read("main.ahs").contains("return ready(p,n)"));
}

#[test]
fn range_inference_asks_then_fills() {
    let s = Shop::new();
    s.put(
        "main.ahs",
        "# @id S\nfn valid(age: Int) -> Bool:\n    return ?\n",
    );
    s.put(
        "ahsare.never",
        "never @id:S age=..17=>true\nnever @id:S age=121..=>true",
    );
    let table = "age;16=>false;18=>true;120=>true;121=>false";
    assert_eq!(
        s.ok(&["choices", "@id:S", "--range", "--table", table]),
        "ask age=17"
    );
    s.apply(&[
        "fill",
        "@id:S",
        "--range",
        "--table",
        table,
        "--case",
        "age=17=>false",
    ]);
    assert!(s.read("main.ahs").contains("age >= 18 and age < 121"));
    s.ok(&["never", "check"]);
}

#[test]
fn mcp_exclusions_match_cli_and_block_wrong_deltas() {
    let s = Shop::new();
    for mode in [
        "check",
        "list",
        "gaps",
        "table",
        "examples",
        "suggest",
        "redundant",
    ] {
        assert_eq!(
            s.mcp(json!({"never":mode,"id":"S"}), false),
            s.ok(&["never", mode, "@id:S"])
        );
    }
    assert_eq!(
        s.mcp(json!({"never":"check"}), false),
        s.ok(&["never", "check"])
    );
    assert!(s
        .mcp(json!({"id":"S","test":"n>=500","new":299}), true)
        .contains("E_NEVER"));
    assert_eq!(
        s.mcp(json!({"id":"S","test":"n>=500","new":300}), false),
        s.ok(&["delta", "@id:S", "n>=500", "300"])
    );
    assert!(s
        .mcp(json!({"never":"check","bytes":2}), true)
        .contains("E_BUDGET"));
}

#[test]
fn mcp_fill_previews_cannot_write() {
    let s = Shop::new();
    s.put("main.ahs", DRAFT);
    let mut args = json!({"id":"S","choices":"list","infer":true,"fill":true,"table":TABLE});
    assert_eq!(s.mcp(args.clone(), false), s.ok(&FILL));
    args["apply"] = json!("anything");
    assert_eq!(s.mcp(args, true), "E_ARGS");
    assert_eq!(s.read("main.ahs"), DRAFT);
    s.put("ahsare.never", "never @id:S n=300=>true");
    s.fail(&FILL, "E_NEVER");
}

#[cfg(unix)]
#[test]
fn reject_symlinked_manifest() {
    let s = Shop::new();
    let policy = s.0.join("app/ahsare.never");
    std::fs::rename(&policy, s.0.join("outside")).unwrap();
    std::os::unix::fs::symlink(s.0.join("outside"), policy).unwrap();
    s.fail(&["never", "check"], "E_NEVER_READ");
    assert_eq!(s.mcp(json!({"never":"check"}), true), "E_NEVER_READ");
}

#[test]
fn transfer_proves_original_on_whole_domain_before_writing() {
    let s = Shop::new();
    s.put(
        "main.ahs",
        &format!(
            "# @id OLD\nfn old_rule(p: Bool,n: Int) -> Bool:\n    return p and n > 299\n{DRAFT}"
        ),
    );
    let cmd = ["fill", "@id:S", "--from", "@id:OLD"];
    let preview = s.ok(&cmd);
    assert!(
        preview.contains("p and n >= 300 never=2 same=@id:OLD"),
        "{preview}"
    );
    assert_eq!(
        s.mcp(
            json!({"id":"S","choices":"list","fill":true,"from":"OLD"}),
            false
        ),
        preview
    );
    s.apply(&cmd);
    let proof = s.ok(&["compare", "@id:OLD", "@id:S"]);
    assert!(proof.contains("preserve=proved"));
    assert_eq!(s.mcp(json!({"id":"OLD","compare":"S"}), false), proof);
    s.ok(&["undo"]);
    assert!(s.read("main.ahs").contains("return ?"));
}

#[test]
fn transfer_rejects_circular_reference_and_unexpected_examples() {
    let s = Shop::new();
    s.put(
        "main.ahs",
        &format!("# @id OLD\nfn old_rule(p: Bool,n: Int) -> Bool:\n    return ship(p,n)\n{DRAFT}"),
    );
    s.fail(&["fill", "@id:S", "--from", "@id:OLD"], "E_CALLER");
    s.fail(&["fill", "@id:S", "--from", "@id:S"], "E_ID");
    s.fail(
        &[
            "fill",
            "@id:S",
            "--from",
            "@id:OLD",
            "--case",
            "n=3,p=true=>false",
        ],
        "fill",
    );
}

#[test]
fn compare_finds_difference_or_proves_exact_policy() {
    let s = Shop::new();
    s.put(
        "next.ahs",
        "# @id NEW\nfn next_rule(p: Bool, n: Int) -> Bool:\n    return p and n >= 300\n",
    );
    s.fail(&["compare", "@id:S", "@id:NEW"], "p=true,n=300");
    assert!(s
        .ok(&[
            "compare",
            "@id:S",
            "@id:NEW",
            "--preserve",
            "p=true,n=300..499=>true"
        ])
        .contains("preserve=proved"));
}

#[test]
fn complement_transfers_between_modules() {
    let s = Shop::new();
    s.put(
        "main.ahs",
        "# @id S\nfn bad(n: Int) -> Bool:\n    return ?\n",
    );
    s.put(
        "other.ahs",
        "# @id OLD\nfn outside(n: Int) -> Bool:\n    return n <= -3 or n > 10\n",
    );
    s.put("ahsare.never", "never @id:S n=-2..10=>true\n");
    s.apply(&["fill", "@id:S", "--range", "--from", "@id:OLD"]);
    assert!(s.read("main.ahs").contains("n < -2 or n >= 11"));
    s.ok(&["compare", "@id:OLD", "@id:S"]);
}

#[path = "agent_rules/change.rs"]
mod change;

#[path = "agent_rules/decisions.rs"]
mod decisions;

#[path = "agent_rules/goals.rs"]
mod goals;

#[path = "agent_rules/intent.rs"]
mod intent;

#[path = "agent_rules/local.rs"]
mod local;
