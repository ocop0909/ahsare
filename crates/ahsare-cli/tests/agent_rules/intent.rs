use super::*;

fn output(s: &Shop, args: &[&str]) -> Value {
    serde_json::from_str(&s.ok(args)).unwrap()
}

#[test]
fn isolated_points_have_a_distinguishing_input() {
    let s = Shop::new();
    s.put("flags.ahs","# @id Build\nfn allow_build(x: Int) -> Bool:\n    return true\n# @id Test\nfn allow_test(x: Int) -> Bool:\n    return x >= 5\n");
    s.fail(&["intent", "find", "allow"], "E_AMBIGUOUS");
    assert_eq!(
        output(&s, &["intent", "find", "allow build"])["target"],
        "@id:Build"
    );
    let menu = output(
        &s,
        &["intent", "suggest", "allow build", "x", "3..7", "false"],
    );
    assert_eq!(menu["enum"].as_array().unwrap().len(), 5);
    let reply = output(&s, &["intent", "solve", "allow_build", "x=3,7=>false"]);
    assert_eq!(reply["choices"].as_array().unwrap().len(), 2);
    assert_eq!(reply["distinguish"]["input"], "x=4");
    s.fail(
        &["intent", "solve", "allow_build", "x=3,7=>false", "--save"],
        "E_AMBIGUOUS",
    );
    s.fail(&["change", "@id:Build", "x={3,3}=>false"], "E_POINTS");
    let choice = output(
        &s,
        &["intent", "solve", "allow_build", "x={7,3}=>false", "--save"],
    );
    s.ok(&["change", "--apply", choice["revision"].as_str().unwrap()]);
    for n in 2..=8 {
        assert_eq!(
            output(&s, &["intent", "run", "@id:Build", &format!("x={n}")]),
            n != 3 && n != 7
        );
    }
    let diff = output(&s, &["intent", "contrast", "@id:Build", "@id:Test"]);
    assert_eq!(diff["input"], "x=0");
    s.ok(&["undo"]);
}

#[test]
fn pure_gate_and_isolated_shadow_ignore_top_level_code() {
    let s = Shop::new();
    s.put("main.ahs",&(s.read("main.ahs")+"# @id V\nfn vip(n: Int) -> Bool:\n    return ship(true,n)\n# @id W\nfn noisy(n: Int) -> Bool:\n    print(n)\n    return n >= 3\nprint(123456)\n"));
    s.put("edit", "goal @id:S n>=300\npure @id:V required");
    let shadow = output(
        &s,
        &[
            "intent", "shadow", "edit", "@id:V", "n=299", "n=300", "n=500",
        ],
    );
    assert_eq!(
        shadow[1],
        json!({"input":"n=300","before":false,"after":true,"changed":true})
    );
    assert_eq!(shadow[0]["changed"], false);
    assert_eq!(shadow[2]["changed"], false);
    assert!(s.read("main.ahs").contains(">= 500"));
    let risk = output(&s, &["intent", "risk", "edit"]);
    assert_eq!(risk["changed_callers"], json!(["main.ahs:vip"]));
    assert_eq!(risk["score"], 25);
    s.fail(&["intent", "run", "@id:W", "n=4"], "E_EFFECT");
    s.put("edit", "goal @id:S n>=300\npure @id:W required");
    s.fail(&["change", "edit"], "E_EFFECT");
    let manual = output(&s, &["intent", "manual", "ship"]);
    assert_eq!(manual["functions"][0]["rule"], "p&n>=500");
    assert_eq!(manual["never"].as_array().unwrap().len(), 2);
}

#[test]
fn bounded_formula_and_failure_reduction() {
    let s = Shop::new();
    s.put(
        "fee.ahs",
        "# @id F\nfn fee(x: Int) -> Int:\n    return x * 2\n",
    );
    s.put("edit", "formula @id:F 3,2@-10..10\ngoal @id:S n>=300");
    let p = output(&s, &["change", "edit", "--json"]);
    assert_eq!(p["edits"][0]["kind"], "bounded_formula");
    assert_eq!(
        output(&s, &["intent", "risk", "edit"])["unverified"],
        json!(["fee.ahs:fee"])
    );
    s.put(
        "edit",
        "goal @id:S n>=300\nformula @id:F 3,2@0..9223372036854775807",
    );
    s.fail(&["change", "edit"], "E_OVERFLOW");
    assert_eq!(
        output(&s, &["intent", "shrink", "edit"])["request"],
        "formula @id:F 3,2@0..9223372036854775807"
    );
    s.put("edit", "formula @id:F 1,1@0..9223372036854775807");
    s.fail(&["change", "edit"], "E_OVERFLOW");
}

#[test]
fn overlapping_agent_edits_merge_or_expose_a_conflict() {
    let s = Shop::new();
    s.put("fee.ahs", "# @id F\nfn fee(x: Int) -> Int:\n    return 0\n");
    s.put("blue", "change @id:F x=2..5=>1");
    s.put("red", "change @id:F x=4..7=>1");
    let merge = output(&s, &["intent", "join", "red", "blue", "--save"]);
    assert_eq!(merge["request"], "change @id:F x=2..7=>1");
    s.put("red", "change @id:F x=4..7=>2");
    s.fail(&["intent", "join", "blue", "red"], "E_CONFLICT @id:F x=4");
    s.ok(&["change", "--apply", merge["revision"].as_str().unwrap()]);
    assert_eq!(output(&s, &["intent", "run", "fee", "x=5"]), 1);
}

#[test]
fn complete_two_drafts_as_one_checked_transaction() {
    let s = Shop::new();
    s.ok(&["intent", "library", "ship", "shipping"]);
    s.fail(&["intent", "library", "ship", "shipping"], "E_EXISTS");
    let drafts="# @id A\nfn discount(p: Bool, n: Int) -> Bool:\n    return ?\n# @id B\nfn allowed(n: Int) -> Bool:\n    return ?\n";
    s.put("new.ahs", drafts);
    s.put(
        "requests",
        "@id:A use shipping\n@id:B infer n;9=>false;11=>true",
    );
    s.fail(&["intent", "complete", "requests"], "E_AMBIGUOUS");
    assert_eq!(s.read("new.ahs"), drafts);
    s.put(
        "requests",
        "@id:A use shipping\n@id:B infer n;9=>false;10=>true",
    );
    let p = output(&s, &["intent", "complete", "requests"]);
    assert_eq!(p["equivalent"], 1);
    let rev = p["revision"].as_str().unwrap();
    s.put(
        "requests",
        "@id:A use shipping\n@id:B infer n;7=>false;8=>true",
    );
    s.fail(
        &["intent", "complete", "requests", "--apply", rev],
        "E_STALE",
    );
    s.put(
        "requests",
        "@id:A use shipping\n@id:B infer n;9=>false;10=>true",
    );
    s.ok(&["intent", "complete", "requests", "--apply", rev]);
    assert!(!s.read("new.ahs").contains('?'));
    assert_eq!(
        output(&s, &["intent", "contrast", "@id:A", "@id:S"]),
        Value::Null
    );
    s.ok(&["undo"]);
    assert_eq!(s.read("new.ahs"), drafts);
}

#[test]
fn rust_counts_ordinary_text_with_embedded_vocabularies() {
    let s = Shop::new();
    for (encoding, n) in [("cl100k_base", 11), ("o200k_base", 9)] {
        let p = s.run(&["tokens", encoding], "Merhaba Ahsare! 🌍\n");
        assert!(p.status.success(), "{p:?}");
        assert_eq!(String::from_utf8(p.stdout).unwrap().trim(), n.to_string());
    }
    s.fail(&["tokens", "unknown"], "E_TOKENIZER");
}

#[test]
fn sync_expires_unrelated_records_and_preserves_exclusions() {
    let s = Shop::new();
    s.put(
        "other.ahs",
        "# @id A\nfn enabled(x: Int) -> Bool:\n    return x >= 5\n",
    );
    let start = output(
        &s,
        &["agent", "sync", "job", "@id:S", "--encoding", "bytes"],
    );
    let key = start["ref"].as_str().unwrap();
    assert!(start["reset"].to_string().contains("never"));
    let patch = output(
        &s,
        &[
            "agent",
            "sync",
            "job",
            "@id:A",
            "--encoding",
            "bytes",
            "--known",
            key,
        ],
    );
    assert_eq!(
        patch["remove"].as_array().unwrap().len(),
        start["reset"].as_array().unwrap().len()
    );
    assert!(patch["insert"].to_string().contains("enabled"));
    s.fail(
        &[
            "agent",
            "sync",
            "job",
            "@id:S",
            "--encoding",
            "bytes",
            "--known",
            key,
        ],
        "E_STALE",
    );
}

#[test]
fn mask_limits_names_and_pick_rechecks_policy() {
    let s = Shop::new();
    let menu = output(&s, &["intent", "mask"]);
    assert_eq!(menu["grammar"], r#"root ::= ("ship") "=" [0-9]{1,9}"#);
    s.fail(&["intent", "pick", "integer=300"], "E_CHOICE");
    s.fail(&["intent", "pick", "ship=3\n00"], "E_CHOICE");
    s.fail(&["intent", "pick", "ship=100"], "E_NEVER");
    let edit = output(&s, &["intent", "pick", "ship=300", "--save"]);
    assert_eq!(edit["request"], "goal @id:S n>=300");
    s.ok(&["change", "--apply", edit["revision"].as_str().unwrap()]);
    assert!(s.read("main.ahs").contains("p and n >= 300"));
}

#[test]
fn postcondition_and_examples_can_complete_together() {
    let s = Shop::new();
    let source = "# @id C\nfn open_day(n: Int) -> Bool:\n    ensures result == (n >= 60)\n    return ?\n# @id B\nfn valid(n: Int) -> Bool:\n    return ?\n";
    s.put("days.ahs", source);
    s.put("req", "@id:C contract\n@id:B infer n;0=>false;1=>true");
    let draft = output(&s, &["intent", "complete", "req"]);
    let rev = draft["revision"].as_str().unwrap();
    s.ok(&["intent", "complete", "req", "--apply", rev]);
    let updated = s.read("days.ahs");
    assert!(updated.contains("ensures result == (n >= 60)\n    return n >= 60"));
    assert!(!updated.contains('?'));
    s.ok(&["undo"]);
    assert_eq!(s.read("days.ahs"), source);
    s.put("days.ahs", &source.replace("== (n >= 60)", "or (n >= 60)"));
    s.fail(&["intent", "complete", "req"], "E_CONTRACT");
}

#[test]
fn adjust_resolves_words_and_checks_arithmetic() {
    let s = Shop::new();
    s.put("limits.ahs", "# @id Batch\nfn team_batch(n: Int) -> Bool:\n    return n <= 64\n# @id Total\nfn assignment_count(n: Int) -> Bool:\n    return n <= 256\n");
    let query = "total team assignments";
    let plan = output(&s, &["intent", "adjust", query, "+11", "--save"]);
    assert_eq!(plan["request"], "goal @id:Total n<=267");
    for amount in ["11", "++1", "+", "-257", "+9223372036854775807"] {
        s.fail(&["intent", "adjust", query, amount], "E_AMOUNT");
    }
    s.ok(&["change", "--apply", plan["revision"].as_str().unwrap()]);
    assert!(s.read("limits.ahs").contains("n <= 267"));
    for amount in ["-11", "=256"] {
        let plan = output(&s, &["intent", "adjust", "@id:Total", amount]);
        assert_eq!(plan["request"], "goal @id:Total n<=256");
    }
    s.ok(&["undo"]);
}

#[test]
fn bilingual_scope_limits_and_revision_checked_handoff() {
    let s = Shop::new();
    s.ok(&[
        "agent",
        "term",
        "@id:S",
        "TRY",
        "free shipping",
        "kargo eşiği",
    ]);
    let tr = output(
        &s,
        &[
            "agent",
            "understand",
            "kargo eşiği (sadece p) sınırını %40 azalt",
        ],
    );
    let en = output(
        &s,
        &[
            "agent",
            "understand",
            "set free shipping (only p) to 30000 kuruş",
        ],
    );
    assert_eq!(tr["goal"], "n>=300");
    assert_eq!(tr["scope"], "p=true");
    assert_eq!(tr["revision"], en["revision"]);
    let query = "set free shipping to 300";
    assert_eq!(
        output(&s, &["agent", "understand", query])["reason"],
        "scope"
    );
    for q in [
        "set ship (only p) to 3 hours",
        "set ship (only p) to 300.5",
        "do not set ship (only p) to 300",
        "set ship (only p) to 300 or 400",
    ] {
        assert_eq!(output(&s, &["agent", "understand", q])["hint"], "ask");
    }
    s.fail(
        &["agent", "understand", "set ship (only p) to 1"],
        "E_NEVER",
    );
    let ticket = tr["ref"].as_str().unwrap();
    assert_eq!(
        output(&s, &["agent", "relay", ticket])["revision"],
        tr["revision"]
    );
    let preview = output(
        &s,
        &["goal", "@id:S", "n>=300", "--strict", "--json", "--save"],
    );
    assert_eq!(preview["revision"], tr["revision"]);
    let before = s.read("main.ahs");
    assert!(before.contains("500"));
    s.ok(&["change", "--apply", preview["revision"].as_str().unwrap()]);
    s.fail(&["agent", "relay", ticket], "E_STALE");
    s.ok(&["undo"]);
    assert_eq!(s.read("main.ahs"), before);
    s.ok(&["agent", "unterm", "@id:S"]);
    s.fail(&["agent", "relay", ticket], "E_STALE");
}

#[test]
fn example_search_and_one_counterexample_retry() {
    let s = Shop::new();
    s.put(
        "jobs.ahs",
        "# @id J\nfn jobs(n: Int) -> Bool:\n    return n <= 80\n",
    );
    s.ok(&["agent", "term", "@id:J", "count", "tasks"]);
    s.fail(&["agent", "term", "@id:S", "count", "tasks"], "E_COLLISION");
    let rank = output(&s, &["agent", "rank", "n=81=>false"]);
    assert_eq!(rank["top"][0]["id"], "@id:J");
    let plan = output(&s, &["agent", "understand", "reject 101 or more for tasks"]);
    assert_eq!(plan["new"], 100);
    let id = plan["ref"].as_str().unwrap();
    s.ok(&["agent", "brief", id, "mini", "--encoding", "bytes"]);
    let bad = output(
        &s,
        &["agent", "retry", id, "jobs=101", "--encoding", "bytes"],
    );
    assert_eq!(bad["input"]["n"], 101);
    assert_eq!(bad["expected"], false);
    assert_eq!(bad["actual"], true);
    s.ok(&["agent", "brief", id, "mini", "--encoding", "bytes"]);
    s.fail(
        &["agent", "retry", id, "jobs=101", "--encoding", "bytes"],
        "E_REPEAT",
    );
    let ok = output(
        &s,
        &["agent", "retry", id, "jobs=100", "--encoding", "bytes"],
    );
    assert_eq!(ok["matched"], true);
    s.fail(
        &["agent", "brief", id, "mini", "--encoding", "bytes"],
        "E_CLOSED",
    );
    assert_eq!(
        output(&s, &["agent", "relay", id])["failed"],
        serde_json::json!(["jobs=101"])
    );
}

#[test]
fn explicit_starting_value_and_guard_are_preconditions() {
    let s = Shop::new();
    s.put("main.ahs", "# @id S\nfn shipping(premium: Bool, total: Int) -> Bool:\n    return premium and total >= 500\n");
    s.put("ahsare.never", "never @id:S premium=false=>true\n");
    s.ok(&[
        "agent",
        "term",
        "@id:S",
        "TRY",
        "ücretsiz kargo",
        "free shipping",
    ]);
    let query = "Premium müşterilerin ücretsiz kargo sınırını 500 TL’den 300 TL’ye indir. Diğer hiçbir şeyi değiştirme.";
    let plan = output(&s, &["agent", "understand", query]);
    assert_eq!(plan["goal"], "total>=300");
    assert_eq!(plan["scope"], "premium=true");
    let other = "only for premium customers, reduce free shipping from 500 TL to 300 TL";
    let eng = output(&s, &["agent", "understand", other]);
    assert_eq!(eng["revision"], plan["revision"]);
    for (q, why) in [
        (query.replace("500", "450"), "stale"),
        (query.replace("300", "600"), "verb"),
        (query.replace("Premium", "Normal"), "scope"),
    ] {
        assert_eq!(output(&s, &["agent", "understand", &q])["reason"], why);
    }
    let small = output(&s, &["agent", "understand", query, "--tokens", "96"]);
    assert_eq!(small["scope"], plan["scope"]);
    assert_eq!(small["ref"], plan["ref"]);
    assert!(small.get("witness").is_none());
    s.fail(&["agent", "understand", query, "--tokens", "5"], "E_BUDGET");
}
