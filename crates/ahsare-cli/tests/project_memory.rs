//! Every invocation is a new process. No session state in the test driver.
use serde_json::Value;
use std::path::PathBuf;
use std::process::{Command, Output};

struct Project(PathBuf);

impl Project {
    fn new(name: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("ahsare-memory-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        for project in ["a", "b"] {
            std::fs::create_dir_all(path.join(project).join(".git")).unwrap();
        }
        Self(path)
    }

    fn put(&self, file: &str, text: &str) {
        let path = self.0.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn run(&self, cwd: &str, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_ahsare"))
            .args(args)
            .current_dir(self.0.join(cwd))
            .env("AHSARE_MEMORY_DIR", self.0.join("state"))
            .env("AHSARE_UNDO_DIR", self.0.join("undo"))
            .output()
            .unwrap()
    }

    fn ok(&self, args: &[&str]) -> String {
        let out = self.run("a", args);
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stdout).unwrap()
    }

    fn diff(&self) -> Value {
        serde_json::from_str(&self.ok(&["memory", "--json"])).unwrap()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const SOURCE: &str = "fn free(amount: Int) -> Bool:\n    return amount >= 500\n\nfn fee(n: Int) -> Bool:\n    return free(n)\n\nfn order(n: Int) -> Bool:\n    return fee(n)\n\nfn other() -> Int:\n    return 3\n";

#[test]
fn diff_survives_sessions_and_reports_callers_without_advancing() {
    let p = Project::new("calls");
    p.put("a/src/shop.ahs", SOURCE);
    p.ok(&["memory", "save"]);
    assert_eq!(p.diff()["changed_files"], 0);
    assert!(!p.run("b", &["memory"]).status.success());
    p.put("a/src/shop.ahs", &SOURCE.replace("500", "300"));
    let first = p.diff();
    assert_eq!(first["changed_files"], 1);
    assert_eq!(first["files"][0]["changed"], serde_json::json!(["free"]));
    assert_eq!(
        first["files"][0]["review"],
        serde_json::json!(["fee", "order"])
    );
    assert_eq!(p.diff(), first);
    assert_eq!(
        p.run("a/src", &["memory", "--json"]).stdout,
        p.run("a", &["memory", "--json"]).stdout
    );
    assert!(p.ok(&["context", "@free"]).contains("amount>=300"));
    p.ok(&["memory", "save"]);
    assert_eq!(p.diff()["changed_files"], 0);
}

#[test]
fn find_tracks_moves_and_refuses_ambiguous_context() {
    let p = Project::new("moves");
    p.put("a/old.ahs", SOURCE);
    p.ok(&["memory", "save"]);
    std::fs::rename(p.0.join("a/old.ahs"), p.0.join("a/new.ahs")).unwrap();
    let changes = p.diff();
    assert_eq!(changes["changed_files"], 2);
    assert!(p.ok(&["memory", "find", "free"]).contains("new.ahs:1"));
    assert!(p.ok(&["context", "@free"]).contains("free(amount:Int)"));
    p.put("a/copy.ahs", SOURCE);
    let out = p.run("a", &["context", "@free"]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("E_AMBIGUOUS"));
    p.put("a/new.ahs", "fn broken(:\n");
    assert!(p.ok(&["memory"]).contains("unchecked"));
}

#[test]
fn private_files_and_bodies_stay_out_of_storage() {
    let p = Project::new("privacy");
    p.put("a/mod.py", "def prices():\n    return 'PRIVATE_LITERAL'\n");
    for path in [
        "a/.env.py",
        "a/credentials.py",
        "a/node_modules/x.js",
        "a/.git/x.py",
    ] {
        p.put(path, "def hidden():\n    pass\n");
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(p.0.join("a/credentials.py"), p.0.join("a/link.py")).unwrap();
    p.ok(&["memory", "save"]);
    assert_eq!(p.diff()["source_files"], 1);
    for f in std::fs::read_dir(p.0.join("state")).unwrap() {
        let text = std::fs::read_to_string(f.unwrap().path()).unwrap();
        assert!(!text.contains("PRIVATE_LITERAL") && !text.contains("hidden"));
    }
    p.put("a/mod.py", "def prices():\n    return 10\n");
    assert_eq!(
        p.diff()["files"][0]["changed"],
        serde_json::json!(["prices"])
    );
    assert!(p.ok(&["memory", "find", "prices"]).contains("mod.py:1"));
    assert!(!p.run("a", &["memory", "--bytes", "3"]).status.success());
    assert_eq!(p.diff()["changed_files"], 1);
}

#[test]
fn failed_save_preserves_the_previous_baseline() {
    let p = Project::new("fail");
    p.put("a/pay.ahs", SOURCE);
    p.ok(&["memory", "save"]);
    p.put("a/pay.ahs", &SOURCE.replace("500", "301"));
    assert!(!p
        .run("a", &["memory", "save", "--bytes", "1"])
        .status
        .success());
    assert_eq!(p.diff()["changed_files"], 1);
    std::fs::write(p.0.join("a/bad.py"), [255, 254, 253]).unwrap();
    assert!(!p.run("a", &["memory", "save"]).status.success());
    std::fs::remove_file(p.0.join("a/bad.py")).unwrap();
    assert_eq!(p.diff()["changed_files"], 1);
}

#[test]
fn moving_lines_does_not_change_definition_fingerprints() {
    let p = Project::new("spacing");
    p.put("a/t.ahs", SOURCE);
    p.ok(&["memory", "save"]);
    p.put("a/t.ahs", &format!("\n\n{SOURCE}"));
    let changes = p.diff();
    assert_eq!(changes["changed_files"], 1);
    assert_eq!(changes["files"][0]["changed"], serde_json::json!([]));
    assert!(p.ok(&["memory", "find", "free"]).contains("t.ahs:3"));
}

#[test]
fn edit_by_name_checks_uniqueness_and_revision_and_supports_undo() {
    let p = Project::new("edit");
    p.put("a/shop.ahs", SOURCE);
    p.ok(&["memory", "save"]);
    let context = p.ok(&["context", "@free"]);
    let rev = context.split_whitespace().next().unwrap();
    let edit = ["delta", "@free", "amount>=500", "300", "--apply", rev];
    p.put("a/copy.ahs", SOURCE);
    let out = p.run("a", &edit);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("E_AMBIGUOUS"));
    std::fs::remove_file(p.0.join("a/copy.ahs")).unwrap();
    p.put("a/shop.ahs", &format!("\n{SOURCE}"));
    let out = p.run("a", &edit);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("E_STALE"));
    p.put("a/shop.ahs", SOURCE);
    p.ok(&edit);
    assert!(p.ok(&["context", "@free"]).contains("amount>=300"));
    p.ok(&["undo"]);
    assert_eq!(p.diff()["changed_files"], 0);
}

#[test]
fn name_lookup_stays_in_project_and_only_reads_ahs_sources() {
    let p = Project::new("nested");
    p.put("a/nested/.git/HEAD", "ref: refs/heads/main");
    p.put("a/nested/shop.ahs", SOURCE);
    p.put("a/shop.ahs", &SOURCE.replace("500", "301"));
    p.ok(&["memory", "save", "--json"]);
    assert_eq!(p.diff()["source_files"], 1);
    std::fs::write(p.0.join("a/unrelated.py"), [255, 254, 253]).unwrap();
    assert!(p.ok(&["context", "@free"]).contains("amount>=301"));
}

#[test]
fn invalid_index_cannot_hide_changes_or_redirect_writes() {
    let p = Project::new("bad-index");
    p.put("a/shop.ahs", SOURCE);
    p.ok(&["memory", "save"]);
    let state = std::fs::read_dir(p.0.join("state"))
        .unwrap()
        .map(|f| f.unwrap().path())
        .find(|f| f.extension().is_some_and(|ext| ext == "json"))
        .unwrap();
    for invalid in [
        "{",
        r#"{"schema":"ahsare.memory.v1","project":"other","files":{}}"#,
    ] {
        std::fs::write(&state, invalid).unwrap();
        assert!(!p.run("a", &["memory"]).status.success());
        assert!(!p.run("a", &["context", "@free"]).status.success());
        assert!(!p.run("a", &["memory", "save"]).status.success());
        assert_eq!(std::fs::read_to_string(&state).unwrap(), invalid);
    }
}

#[test]
fn explicit_ids_survive_moves_and_renames_and_never_fall_back_to_names() {
    let p = Project::new("ids");
    p.put("a/shop.ahs", &format!("# @id F82\n{SOURCE}"));
    p.put("a/other.ahs", SOURCE);
    let initial = p.ok(&["context", "@id:F82"]);
    let old = initial.split_whitespace().next().unwrap();
    p.ok(&["memory", "save"]);
    std::fs::remove_file(p.0.join("a/shop.ahs")).unwrap();
    p.put(
        "a/lib/fee.ahs",
        &format!("# @id F82\n{}", SOURCE.replace("free", "waive")),
    );
    let found = p.ok(&["memory", "find", "@id:F82"]);
    assert!(found.contains("lib/fee.ahs:2 waive"), "{found}");
    let out = p.run(
        "a",
        &["delta", "@id:F82", "amount>=500", "300", "--apply", old],
    );
    assert!(String::from_utf8_lossy(&out.stderr).contains("E_STALE"));
    let reply = p.ok(&["context", "@id:F82"]);
    let rev = reply.split_whitespace().next().unwrap();
    p.ok(&["delta", "@id:F82", "amount>=500", "300", "--apply", rev]);
    assert!(p.ok(&["context", "@id:F82"]).contains("amount>=300"));
    assert!(p.ok(&["context", "@free"]).contains("amount>=500"));
    p.ok(&["undo"]);
    p.put("a/copy.ahs", &format!("# @id F82\n{SOURCE}"));
    let out = p.run(
        "a",
        &["delta", "@id:F82", "amount>=500", "300", "--apply", rev],
    );
    assert!(String::from_utf8_lossy(&out.stderr).contains("E_AMBIGUOUS"));
    p.put("a/copy.ahs", "");
    p.put("a/lib/fee.ahs", &format!("# @id F82\n\n{SOURCE}"));
    assert!(!p.run("a", &["context", "@id:F82"]).status.success());
    assert!(!p.run("a", &["context", "@id:free"]).status.success());
}

const RATE: &str = "# @id S1\nfn free(n: Int) -> Bool:\n    return n >= 500\n";
const CHECKOUT: &str = "import \"lib/shop\" as shop\nfn checkout(n: Int) -> Bool:\n    return shop.free(n) and n >= 100\n";
const ORDER: &str =
    "import \"cart\" (checkout)\nfn order(n: Int) -> Bool:\n    return checkout(n)\n";

#[test]
fn impact_is_transitive_across_imports_and_tracks_removed_edges() {
    let p = Project::new("impact");
    p.put("a/lib/shop.ahs", RATE);
    p.put("a/cart.ahs", CHECKOUT);
    p.put("a/orders.ahs", ORDER);
    p.put("a/unrelated.ahs", SOURCE);
    let impact = p.ok(&["memory", "impact", "@id:S1"]);
    assert!(
        impact.contains("review=cart.ahs:checkout,orders.ahs:order"),
        "{impact}"
    );
    assert!(!impact.contains("unrelated"));
    p.ok(&["memory", "save"]);
    p.put("a/lib/shop.ahs", &RATE.replace("500", "300"));
    let changes = p.diff();
    assert_eq!(changes["unchecked"], 0);
    assert_eq!(
        changes["files"][0]["review"],
        serde_json::json!(["cart.ahs:checkout", "orders.ahs:order"])
    );
    std::fs::remove_file(p.0.join("a/lib/shop.ahs")).unwrap();
    let changes = p.diff();
    assert_eq!(changes["unchecked"], 2);
    assert_eq!(changes["files"][0]["status"], "removed");
    assert_eq!(
        changes["files"][0]["review"],
        serde_json::json!(["cart.ahs:checkout", "orders.ahs:order"])
    );
    assert!(!p.run("a", &["context", "@checkout"]).status.success());
}

#[test]
fn imported_revisions_and_undo_cover_the_right_file() {
    let p = Project::new("revisions");
    p.put("a/lib/shop.ahs", RATE);
    p.put("a/cart.ahs", CHECKOUT);
    p.ok(&["memory", "save"]);
    let initial = p.ok(&["context", "@checkout"]);
    assert!(initial.contains("calls shop.free("), "{initial}");
    let old = initial.split_whitespace().next().unwrap();
    p.put("a/lib/shop.ahs", &RATE.replace("500", "300"));
    let out = p.run("a", &["delta", "@checkout", "n>=100", "80", "--apply", old]);
    assert!(String::from_utf8_lossy(&out.stderr).contains("E_STALE"));
    let fresh = p.ok(&["context", "@checkout"]);
    let new = fresh.split_whitespace().next().unwrap();
    p.ok(&["delta", "@checkout", "n>=100", "80", "--apply", new]);
    assert_eq!(
        std::fs::read_to_string(p.0.join("a/cart.ahs")).unwrap(),
        CHECKOUT.replace("100", "80")
    );
    assert_eq!(
        std::fs::read_to_string(p.0.join("a/lib/shop.ahs")).unwrap(),
        RATE.replace("500", "300")
    );
    p.ok(&["undo"]);
    assert_eq!(
        std::fs::read_to_string(p.0.join("a/cart.ahs")).unwrap(),
        CHECKOUT
    );
}

#[test]
fn imports_cannot_reach_outside_the_walk() {
    let p = Project::new("excluded");
    p.put("b/shop.ahs", RATE);
    p.put("a/cart.ahs", &CHECKOUT.replace("lib/shop", "../b/shop"));
    p.put("a/hidden/.private.ahs", RATE);
    p.put(
        "a/hidden/cart.ahs",
        &CHECKOUT.replace("lib/shop", ".private"),
    );
    p.ok(&["memory", "save"]);
    assert_eq!(p.diff()["unchecked"], 2);
    assert!(!p.run("a", &["context", "@id:S1"]).status.success());
    assert!(!p
        .run("a", &["memory", "impact", "@checkout"])
        .status
        .success());
}

#[test]
fn relocation_is_explicit_and_unambiguous() {
    let p = Project::new("relocation");
    p.put("a/lib/shop.ahs", RATE);
    assert!(p.ok(&["memory", "find", "free"]).contains("free @id:S1"));
    p.ok(&["memory", "save"]);
    let renamed = RATE.replace("free", "waive");
    p.put("a/ship.ahs", &renamed);
    assert!(p.diff().get("relocated").is_none());
    std::fs::remove_file(p.0.join("a/lib/shop.ahs")).unwrap();
    let moved = p.diff();
    assert_eq!(
        moved["relocated"],
        serde_json::json!([{"id":"S1","from":{"path":"lib/shop.ahs","name":"free"},
            "to":{"path":"ship.ahs","name":"waive"}}])
    );
    let text = p.ok(&["memory"]);
    assert!(text.contains("moved @id:S1 lib/shop.ahs:free -> ship.ahs:waive"));
    p.put("a/broken.ahs", "# @id S1\nfn bad(:\n");
    assert!(p.diff().get("relocated").is_none());
    assert!(!p.run("a", &["context", "@id:S1"]).status.success());
}

#[test]
fn import_changes_redirect_edges_even_with_identical_call_text() {
    let p = Project::new("redirect");
    p.put("a/lib/shop.ahs", RATE);
    p.put("a/lib/other.ahs", &RATE.replace("S1", "S2"));
    p.put("a/cart.ahs", CHECKOUT);
    p.put("a/orders.ahs", ORDER);
    p.ok(&["memory", "save"]);
    p.put("a/cart.ahs", &CHECKOUT.replace("lib/shop", "lib/other"));
    let changes = p.diff();
    assert_eq!(changes["files"][0]["changed"], serde_json::json!(["checkout"]));
    assert_eq!(changes["files"][0]["review"], serde_json::json!(["orders.ahs:order"]));
    assert!(!p.ok(&["memory", "impact", "@id:S1"]).contains("checkout"));
    assert!(p.ok(&["memory", "impact", "@id:S2"]).contains("cart.ahs:checkout"));
}

#[test]
fn plain_import_cycles_and_turkish_declarations() {
    let p = Project::new("cycle");
    p.put("a/lib.ahs", "al \"main\"\n# @id TR1\nişlev fiyat(n: Int) -> Int:\n    return n + 5\n");
    p.put("a/main.ahs", "import \"lib\"\nfn total(n: Int) -> Int:\n    return fiyat(n)\n");
    let impact = p.ok(&["memory", "impact", "@id:TR1"]);
    assert!(impact.contains("review=main.ahs:total"), "{impact}");
    p.ok(&["memory", "save"]);
    p.put("a/lib.ahs", "al \"main\"\n# @id TR1\nişlev fiyat(n: Int) -> Int:\n    return n + 6\n");
    assert_eq!(p.diff()["files"][0]["changed"], serde_json::json!(["fiyat"]));
}

#[test]
fn preserve_blocks_bad_edits_and_rechecks_at_apply_before_recording_undo() {
    let p = Project::new("preserve");
    let source = "# @id F82\nfn free(premium: Bool, amount: Int) -> Bool:\n    return premium and amount >= 500\n";
    p.put("a/shop.ahs", source);
    let summary = p.ok(&["context", "@id:F82"]);
    let rev = summary.split_whitespace().next().unwrap();
    let request = ["delta", "@id:F82", "amount>=500", "300", "--preserve"];
    let policy = "premium=true,amount=300..499=>true";
    let mut args = request.to_vec();
    args.push(policy);
    let preview = p.ok(&args);
    assert!(preview.contains("preserve=proved scope=return cells=6"));
    let path = p.0.join("a/shop.ahs");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), source);
    for (spec, error) in [
        ("premium=true,amount=300..498=>true", "amount=499 expected=same got=false->true"),
        ("premium=true,amount=300..500=>true", "amount=500 expected=false->true got=true->true"),
        ("same", "E_PRESERVE"),
        ("premium=true,missing=300..499=>true", "E_POLICY"),
    ] {
        let mut bad = request.to_vec();
        bad.extend([spec, "--apply", rev]);
        let out = p.run("a", &bad);
        assert!(!out.status.success());
        assert!(String::from_utf8_lossy(&out.stderr).contains(error), "{out:?}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), source);
    }
    assert!(!p.0.join("undo").exists());
    args.extend(["--apply", rev]);
    assert!(p.ok(&args).contains("preserve=proved"));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), source.replace("500", "300"));
    p.ok(&["undo"]);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), source);
    p.put("a/shop.ahs", &format!("{source}\n"));
    let stale = p.run("a", &args);
    assert!(String::from_utf8_lossy(&stale.stderr).contains("E_STALE"));
}

#[test]
fn preserve_for_nested_decision_matches_interpreter_and_rejects_an_exception() {
    let p = Project::new("preserve-check");
    let policy = "premium=true,blocked=false,amount=300..499=>true";
    let mut source = String::from(
        "fn free(premium: Bool, blocked: Bool, amount: Int) -> Bool:\n    return premium and not blocked and amount >= 500\nfn main():\n",
    );
    let mut cases = Vec::new();
    for premium in [false, true] {
        for blocked in [false, true] {
            for amount in [0, 299, 300, 301, 401, 499, 500, 501] {
                cases.push((premium, blocked, amount));
                source.push_str(&format!("    print(free({premium}, {blocked}, {amount}))\n"));
            }
        }
    }
    p.put("a/shop.ahs", &source);
    let check = |threshold: i32| {
        let actual = p.ok(&["run", "--interp", "--no-return-value", "shop.ahs"]);
        let expected = cases.iter().map(|&(premium, blocked, amount)| {
            (premium && !blocked && amount >= threshold).to_string()
        }).collect::<Vec<_>>();
        assert_eq!(actual.to_lowercase().split_whitespace().collect::<Vec<_>>(), expected);
    };
    check(500);
    let summary = p.ok(&["context", "shop.ahs", "free"]);
    let rev = summary.split_whitespace().next().unwrap();
    let mut args = ["delta", "shop.ahs", "free", "amount>=500", "300", "--preserve", policy, "--apply", rev];
    assert!(p.ok(&args).contains("preserve=proved"));
    check(300);
    p.ok(&["undo"]);
    check(500);
    let exception = source.replace("amount >= 500", "amount >= 500 and amount != 401");
    p.put("a/shop.ahs", &exception);
    let summary = p.ok(&["context", "shop.ahs", "free"]);
    args[8] = summary.split_whitespace().next().unwrap();
    let out = p.run("a", &args);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("amount=401"), "{out:?}");
    assert_eq!(std::fs::read_to_string(p.0.join("a/shop.ahs")).unwrap(), exception);
}

#[test]
fn preserve_refuses_to_guess_about_effects_and_accepts_an_inert_threshold() {
    let p = Project::new("preserve-inert");
    let source = "fn f(n: Int) -> Bool:\n    print(n)\n    return n >= 500 and n < 100\n";
    p.put("a/shop.ahs", source);
    let summary = p.ok(&["context", "@f"]);
    let rev = summary.split_whitespace().next().unwrap();
    let out = p.run("a", &["delta", "@f", "n>=500", "300", "--preserve", "same", "--apply", rev]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("E_UNPROVEN"));
    assert_eq!(std::fs::read_to_string(p.0.join("a/shop.ahs")).unwrap(), source);
    p.put("a/shop.ahs", &source.replace("    print(n)\n", ""));
    let change = p.ok(&["delta", "@f", "n>=500", "300", "--preserve", "same"]);
    assert!(change.contains("preserve=proved scope=return"));
}

const SHIPPING: &str = "# @id S1\nfn free(premium: Bool, amount: Int) -> Bool:\n    return premium and amount >= 500\n";
const QUOTE: &str = "import \"rules\" as rates\nfn quote(n: Int, member: Bool) -> Bool:\n    return rates.free(member, n)\n";
const CLIENTS: &str = "import \"cart\" (quote)\n# @id REG\nfn regular(total: Int) -> Bool:\n    return quote(total, false)\n# @id VIP\nfn special(total: Int) -> Bool:\n    return quote(total, true)\n";

fn shipping(name: &str) -> Project {
    let p = Project::new(name);
    p.put("a/rules.ahs", SHIPPING);
    p.put("a/cart.ahs", QUOTE);
    p.put("a/app.ahs", CLIENTS);
    p
}

#[test]
fn caller_write_requires_current_proof_and_matches_real_program_results() {
    let p = shipping("linked");
    let args = [
        "delta",
        "@id:S1",
        "amount>=500",
        "300",
        "--preserve",
        "premium=true,amount=300..499=>true",
        "--caller",
        "@id:REG",
        "same",
        "--caller",
        "@id:VIP",
        "total=300..499=>true",
    ];
    let preview = p.ok(&args);
    assert!(preview.contains("callers=proved:2"));
    let mut write = args.to_vec();
    write.extend(["--apply", preview.split_whitespace().next().unwrap()]);
    p.put("a/cart.ahs", &format!("{QUOTE}# new revision\n"));
    let stale = p.run("a", &write);
    assert!(!stale.status.success());
    assert!(String::from_utf8_lossy(&stale.stderr).contains("E_STALE"));
    assert_eq!(
        std::fs::read_to_string(p.0.join("a/rules.ahs")).unwrap(),
        SHIPPING
    );
    p.put("a/cart.ahs", QUOTE);
    let mut app = format!("{CLIENTS}fn main():\n");
    for n in [299, 300, 499, 500] {
        app.push_str(&format!(
            "    print(regular({n}))\n    print(special({n}))\n"
        ));
    }
    p.put("a/app.ahs", &app);
    let run = || {
        p.ok(&["run", "--interp", "--no-return-value", "app.ahs"])
            .to_lowercase()
    };
    let before = run();
    assert_eq!(
        before.trim(),
        "false\nfalse\nfalse\nfalse\nfalse\nfalse\nfalse\ntrue"
    );
    let preview = p.ok(&args);
    *write.last_mut().unwrap() = preview.split_whitespace().next().unwrap();
    let revision = preview.split_whitespace().next().unwrap();
    assert_eq!(
        p.ok(&write),
        format!("applied {revision} callers=proved:2 cases=0\n")
    );
    assert_eq!(
        run().trim(),
        "false\nfalse\nfalse\ntrue\nfalse\ntrue\nfalse\ntrue"
    );
    p.ok(&["undo"]);
    assert_eq!(run(), before);
}

#[test]
fn remembered_caller_is_replayed_after_rename_and_across_processes() {
    let p = shipping("cases");
    let reject = [
        "delta",
        "@id:S1",
        "amount>=500",
        "300",
        "--caller",
        "@id:VIP",
        "same",
    ];
    assert!(!p.run("a", &reject).status.success());
    assert_eq!(p.ok(&["memory", "cases"]), "cases=0\n");
    let mut save = reject.to_vec();
    save.push("--remember");
    for _ in 0..2 {
        let out = p.run("a", &save);
        assert!(!out.status.success());
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("caller=@id:VIP saved="),
            "{out:?}"
        );
    }
    p.ok(&["memory", "save"]);
    let list: Value = serde_json::from_str(&p.ok(&["memory", "cases", "--json"])).unwrap();
    assert_eq!(list.as_object().unwrap().len(), 1);
    let token = list.as_object().unwrap().keys().next().unwrap();
    assert_eq!(list[token]["id"], "VIP");
    assert_eq!(list[token]["check"]["inputs"]["total"], 300);
    assert_eq!(list[token]["check"]["expected"], false);
    assert_eq!(p.run("b", &["memory", "test"]).stdout, b"passed=0\n");
    p.put("a/app.ahs", &CLIENTS.replace("special", "discount"));
    assert_eq!(p.ok(&["memory", "test"]), "passed=1\n");
    let summary = p.ok(&["context", "@id:S1"]);
    let apply = [
        "delta",
        "@id:S1",
        "amount>=500",
        "300",
        "--apply",
        summary.split_whitespace().next().unwrap(),
    ];
    let rejected = p.run("a", &apply);
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("E_REGRESSION"));
    assert_eq!(
        std::fs::read_to_string(p.0.join("a/rules.ahs")).unwrap(),
        SHIPPING
    );
    assert!(!p
        .run("a", &["memory", "forget", token, "--bytes", "1"])
        .status
        .success());
    assert_eq!(p.ok(&["memory", "test"]), "passed=1\n");
    p.ok(&["memory", "forget", token]);
    p.ok(&apply);
    p.ok(&["undo"]);
    assert_eq!(p.ok(&["memory", "test"]), "passed=0\n");
}

#[test]
fn missing_required_change_records_the_desired_value_and_blocks_unproved_replay() {
    let p = shipping("required");
    let args = [
        "delta",
        "@id:S1",
        "amount>=500",
        "301",
        "--preserve",
        "premium=true,amount=300..499=>true",
        "--remember",
    ];
    let out = p.run("a", &args);
    assert!(String::from_utf8_lossy(&out.stderr).contains("saved="));
    let out = p.run("a", &["memory", "test"]);
    assert!(String::from_utf8_lossy(&out.stderr).contains("expected=true got=false"));
    let ctx = p.ok(&["context", "@id:S1"]);
    let good = p.ok(&[
        "delta",
        "@id:S1",
        "amount>=500",
        "300",
        "--apply",
        ctx.split_whitespace().next().unwrap(),
    ]);
    assert!(good.contains("cases=1"));
    assert_eq!(p.ok(&["memory", "test"]), "passed=1\n");
    p.put(
        "a/rules.ahs",
        &SHIPPING.replace("return", "print(amount)\n    return"),
    );
    let test = p.run("a", &["memory", "test"]);
    assert!(!test.status.success());
    assert!(String::from_utf8_lossy(&test.stderr).contains("E_UNPROVEN"));
}

#[test]
fn no_case_for_unproven_previews_and_bad_case_data_stops_project_edits() {
    let p = shipping("case-data");
    p.put("a/rules.ahs", &SHIPPING.replace("return", "print(amount)\n    return"));
    let request = ["delta", "@id:S1", "amount>=500", "300", "--preserve", "same", "--remember"];
    let result = p.run("a", &request);
    assert!(String::from_utf8_lossy(&result.stderr).contains("E_UNPROVEN"));
    assert_eq!(p.ok(&["memory", "cases"]), "cases=0\n");
    p.put("a/rules.ahs", SHIPPING);
    assert!(!p.run("a", &request).status.success());
    let state = std::fs::read_dir(p.0.join("state"))
        .unwrap()
        .map(|f| f.unwrap().path())
        .find(|f| f.to_string_lossy().ends_with(".cases.json"))
        .unwrap();
    let data = std::fs::read_to_string(&state).unwrap();
    assert!(!data.contains("return premium"));
    std::fs::write(&state, "{").unwrap();
    assert!(!p.run("a", &["memory", "test"]).status.success());
    let ctx = p.ok(&["context", "@id:S1"]);
    let rev = ctx.split_whitespace().next().unwrap();
    let result = p.run("a", &["delta", "@id:S1", "amount>=500", "400", "--apply", rev]);
    assert!(String::from_utf8_lossy(&result.stderr).contains("invalid cases"));
    assert_eq!(std::fs::read_to_string(p.0.join("a/rules.ahs")).unwrap(), SHIPPING);
    assert_eq!(std::fs::read_to_string(&state).unwrap(), "{");
}

#[test]
fn choices_are_bounded_by_bytes_and_reflect_current_imports_without_writes() {
    let p = Project::new("choices");
    let draft = "import \"rules\" as r\n# @id SHIP\nfn ship(total: Int) -> Bool:\n    return ?\n";
    let rules = "fn high(n: Int) -> Bool:\n    return n >= 500\nfn low(n: Int) -> Bool:\n    return n >= 300\n";
    p.put("a/main.ahs", draft);
    p.put("a/rules.ahs", rules);
    let list = p.ok(&["choices", "@id:SHIP"]);
    assert_eq!(
        list,
        "r.high(total)\nr.low(total)\nask total=300 1=false 2=true\n"
    );
    let n = list.len();
    let out = p.run(
        "a",
        &["choices", "@id:SHIP", "--bytes", &(n - 1).to_string()],
    );
    assert!(!out.status.success() && out.stdout.is_empty());
    assert!(String::from_utf8_lossy(&out.stderr).contains(&format!("E_BUDGET need={n}")));
    assert_eq!(
        p.ok(&["choices", "@id:SHIP", "--bytes", &n.to_string()]),
        list
    );
    let pick = [
        "choices",
        "@id:SHIP",
        "--case",
        "total=300=>true",
        "--schema",
    ];
    let result: Value = serde_json::from_str(&p.ok(&pick)).unwrap();
    assert_eq!(
        result,
        serde_json::json!({"type":"string","enum":["r.low(total)"]})
    );
    p.put("a/rules.ahs", &rules.replace("300", "301"));
    let out = p.run("a", &pick);
    assert!(!out.status.success() && String::from_utf8_lossy(&out.stderr).contains("E_NO_CHOICE"));
    assert_eq!(
        std::fs::read_to_string(p.0.join("a/main.ahs")).unwrap(),
        draft
    );
    p.put("a/duplicate.ahs", draft);
    assert!(!p.run("a", &pick).status.success());
}

#[test]
fn infer_replays_named_and_compact_examples_without_editing_the_draft() {
    let p = Project::new("infer");
    let draft = "import \"rules\" as r\n# @id SHIP\nfn ship(premium: Bool, total: Int) -> Bool:\n    return ?\n";
    p.put("a/rules.ahs", "fn value() -> Int:\n    return 7\n");
    p.put("a/app.ahs", draft);
    let inputs = "total,premium;299,true=>false;301,true=>true;300,false=>false";
    let args = ["choices", "@id:SHIP", "--infer", "--table", inputs];
    assert_eq!(p.ok(&args), "ask premium=true,total=300\n");
    let extra = ["--case", "premium=true,total=300=>true"];
    let command = [&args[..], &extra].concat();
    let result = p.ok(&command);
    assert_eq!(result, "premium and total >= 300\n");
    let schema = p.ok(&[&command[..], &["--schema"]].concat());
    assert_eq!(
        serde_json::from_str::<Value>(&schema).unwrap(),
        serde_json::json!({"type":"string","enum":["premium and total >= 300"]})
    );
    for (more, expected) in [
        (vec!["--schema"], "E_AMBIGUOUS"),
        (vec!["--case", "total=301,premium=true=>false"], "E_CASE"),
        (vec!["--bytes", "3"], "E_BUDGET"),
    ] {
        let out = p.run("a", &[&args[..], &more].concat());
        assert!(!out.status.success() && out.stdout.is_empty());
        assert!(
            String::from_utf8_lossy(&out.stderr).contains(expected),
            "{out:?}"
        );
    }
    for bad in [
        "total,total;1,2=>true",
        "total;1,2=>false",
        "total",
        "total;1=>yes",
        "total;1=>true;",
    ] {
        let out = p.run("a", &["choices", "@id:SHIP", "--infer", "--table", bad]);
        assert!(!out.status.success() && String::from_utf8_lossy(&out.stderr).contains("E_CASE"));
    }
    assert_eq!(
        std::fs::read_to_string(p.0.join("a/app.ahs")).unwrap(),
        draft
    );
    p.put("a/app.ahs", &draft.replace('?', result.trim()));
    assert!(p.ok(&["context", "@id:SHIP"]).contains("ship("));
}

#[test]
fn inferred_rules_execute_correctly_on_unseen_inputs() {
    let p = Project::new("infer-run");
    let draft = "fn ship(premium: Bool, total: Int) -> Bool:\n    return ?\n";
    for (table, guard) in [
        ("premium,total;true,299=>false;true,300=>true;false,300=>false", true),
        ("premium,total;true,-4=>true;true,-3=>false;false,-3=>true", false),
    ] {
        p.put("a/shop.ahs", draft);
        let expr = p.ok(&["choices", "shop.ahs", "--infer", "--table", table]);
        let mut program = draft.replace('?', expr.trim());
        program.push_str("fn main():\n");
        let mut expected = Vec::new();
        for flag in [true, false] {
            for x in [-999, -4, -3, 0, 299, 300, 301, 1000] {
                program.push_str(&format!("    print(ship({flag}, {x}))\n"));
                let answer = if guard { flag && x >= 300 } else { !flag || x < -3 };
                expected.push(answer.to_string());
            }
        }
        p.put("a/shop.ahs", &program);
        let actual = p.ok(&["run", "--interp", "--no-return-value", "shop.ahs"]);
        assert_eq!(actual.to_lowercase().split_whitespace().collect::<Vec<_>>(), expected);
    }
}
