use super::*;

const FEES:&str="# @id F\nfn fee(n: Int) -> Int:\n    return 20 if n < 500 else 0\n# @id L\nfn label(n: Int) -> Str:\n    return \"small\" if n < 500 else \"large\"\n";

#[test]
fn scalar_regions_match_interpreter_and_restore() {
    let s = Shop::new();
    let mut source = String::from(FEES) + "fn main():\n";
    for n in [-4, -3, -1, 0, 1, 299, 300, 499, 500] {
        source.push_str(&format!("    print(fee({n}))\n    print(label({n}))\n"));
    }
    s.put("fees.ahs", &source);
    let args = ["run", "--interp", "--no-return-value", "fees.ahs"];
    let old = s.ok(&args);
    s.put(
        "plan.txt",
        "change @id:F n=-3..-1=>-7|n=300..499=>5\nchange @id:L n=0..300=>\"new\"",
    );
    // The test driver prints the changed answers. It cannot satisfy strict
    // preservation for unlisted callers. Check that refusal independently.
    s.fail(&["change", "plan.txt", "--strict"], "fees.ahs:main");
    assert_eq!(s.read("fees.ahs"), source);
    s.apply(&["change", "plan.txt"]);
    assert_eq!(
        s.ok(&args).split_whitespace().collect::<Vec<_>>().join(" "),
        "20 small -7 small -7 small 20 new 20 new 20 new 5 new 5 small 0 large"
    );
    s.ok(&["undo"]);
    assert_eq!(s.ok(&args), old);
    assert_eq!(s.read("fees.ahs"), source);
}

#[test]
fn scalar_overlaps_unsupported_terms_and_bad_types_fail_closed() {
    let s = Shop::new();
    s.put("fees.ahs", FEES);
    s.ok(&["change", "@id:F", "n=300..499=>5", "--strict"]);
    for (id, spec, code) in [
        ("F", "n=100..200=>5|n=200..300=>8", "E_OVERLAP"),
        ("F", "n=499..501=>0", "E_PRESERVE"),
        ("F", "n=0=>true", "E_REGION"),
        ("L", "n=0=>1", "E_REGION"),
        ("L", "n=0=>\"x#\"", "E_REGION"),
        ("L", "n=0=>\"small\"", "E_PRESERVE"),
    ] {
        s.fail(&["change", &format!("@id:{id}"), spec], code);
    }
    s.put(
        "fees.ahs",
        &FEES.replace("return 20 if n < 500 else 0", "return n + 1"),
    );
    s.fail(&["change", "@id:F", "n=2=>7"], "E_UNPROVEN");
}

#[test]
fn disjoint_goals_are_proved_together() {
    let s = Shop::new();
    let args = [
        "change",
        "@id:S",
        "p=true,n=310..320=>true|p=true,n=600..620=>false",
    ];
    s.apply(&args);
    for (n, result) in [
        (309, false),
        (310, true),
        (320, true),
        (321, false),
        (599, true),
        (600, false),
        (620, false),
        (621, true),
    ] {
        assert!(s
            .ok(&["never", "probe", "@id:S", &format!("p=true,n={n}")])
            .contains(&format!("result={result}")));
    }
    s.ok(&["undo"]);
    s.fail(
        &[
            "change",
            "@id:S",
            "p=true,n=310..320=>true|n=320..340=>true",
        ],
        "E_OVERLAP",
    );
}

#[test]
fn simplify_requires_a_shorter_equivalent_return() {
    let s = Shop::new();
    s.put(
        "main.ahs",
        &s.read("main.ahs")
            .replace("p and n >= 500", "p and (n >= 500 or n >= 600)"),
    );
    s.put("plan.txt", "simplify @id:S same");
    s.apply(&["change", "plan.txt"]);
    assert!(s.read("main.ahs").contains("return p and (n >= 500)"));
    s.fail(&["change", "plan.txt"], "E_UNCHANGED");
}

#[test]
fn dna_exposes_interfaces_and_edges_without_bodies() {
    let s = Shop::new();
    s.put("vip.ahs","import \"main\" as r\n# @id V\nfn vip(total: Int) -> Bool:\n    return r.ship(true, total)\n");
    let text = s.ok(&["memory", "dna"]);
    assert!(!text.contains("return ") && !text.contains("n >= 500"));
    let v: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(v["ids"]["S"], json!(["main.ahs", "ship"]));
    assert_eq!(v["nodes"][1]["calls"][0], json!(["main.ahs", "ship"]));
    assert!(v["nodes"][0]["signature"]
        .as_str()
        .unwrap()
        .contains("uses="));
    assert_eq!(v["rules"].as_array().unwrap().len(), 2);
}

#[test]
fn agent_session_delta_and_reference_invalidation() {
    let s = Shop::new();
    let ctx = ["agent", "context", "@id:S", "--encoding", "bytes"];
    let answer = s.ok(&ctx);
    let known = answer
        .split_whitespace()
        .next()
        .unwrap()
        .strip_prefix("ref=")
        .unwrap();
    let again = [&ctx[..], &["--known", known]].concat();
    assert_eq!(s.ok(&again), format!("same {known}"));
    s.ok(&[
        "agent",
        "handoff",
        "morning",
        "check premium",
        "--encoding",
        "bytes",
    ]);
    s.ok(&[
        "agent",
        "note",
        "@id:S",
        "retain policy",
        "--encoding",
        "bytes",
    ]);
    assert!(s.ok(&again).contains("retain policy"));
    s.put("main.ahs", &s.read("main.ahs").replace("500", "451"));
    let v: Value =
        serde_json::from_str(&s.ok(&["agent", "resume", "morning", "--encoding", "bytes"]))
            .unwrap();
    assert_eq!(v["next"], "check premium");
    assert_eq!(v["delta"]["module:main.ahs"], "changed");
    assert_eq!(v["notes"][0]["text"], "retain policy");
    let history = s.ok(&["agent", "history", "@id:S", "--encoding", "bytes"]);
    assert!(history.contains("retain policy"));
    s.ok(&["agent", "forget", "1", "--encoding", "bytes"]);
    assert!(!s.ok(&ctx).contains("retain policy"));
}

#[test]
fn agent_checked_repair_and_grammar() {
    let s = Shop::new();
    let good = "p=true,n=300..499=>true";
    let bad = "p=true,n=300..500=>true";
    let args = |mode, spec| vec!["agent", mode, "@id:S", spec, "--encoding", "bytes"];
    s.fail(&args("preview", bad), "n=500");
    let repair = s.ok(&args("repair", bad));
    assert!(repair.contains(good));
    s.ok(&args("failed", bad));
    s.fail(&args("preview", bad), "E_REPEATED");
    let grammar = s.ok(&[
        "agent",
        "grammar",
        "@id:S",
        bad,
        good,
        "--gbnf",
        "--encoding",
        "bytes",
    ]);
    assert_eq!(grammar, format!("root ::= \"change @id:S {good}\""));
    let ask = s.ok(&[
        "agent",
        "ask",
        "@id:S",
        good,
        "p=true,n=301..499=>true",
        "--encoding",
        "bytes",
    ]);
    let v: Value = serde_json::from_str(&ask).unwrap();
    assert_eq!(v["ask"], json!({"p":true,"n":300}));
    let cost: Value =
        serde_json::from_str(&s.ok(&["agent", "cost", "--encoding", "bytes"])).unwrap();
    assert!(cost
        .as_array()
        .unwrap()
        .iter()
        .any(|r| r["operation"] == "preview" && r["failed"] == 2));
}

#[test]
fn agent_merge_detects_conflicting_intentions_without_writing() {
    let s = Shop::new();
    let original = s.read("main.ahs");
    let args = ["agent", "merge", "a.txt", "b.txt", "--encoding", "bytes"];
    s.put("a.txt", "change @id:S p=true,n=320..340=>true");
    s.put("b.txt", "change @id:S p=true,n=340..360=>true");
    s.fail(&args, "E_CONFLICT E_OVERLAP");
    s.put("b.txt", "change @id:S p=true,n=341..360=>true");
    assert!(s.ok(&args).contains("=>true|p=true"));
    assert_eq!(s.read("main.ahs"), original);
}

#[test]
fn metered_queries_are_read_only_and_include_inherited_rules() {
    let s = Shop::new();
    s.put(
        "vip.ahs",
        "import \"main\" as r\n# @id V\nfn vip(n: Int) -> Bool:\n    return r.ship(true,n)\n",
    );
    s.put("ahsare.never", "never @id:V n=..299=>true\n");
    let text = s.ok(&["agent", "context", "ship", "--encoding", "bytes"]);
    assert!(
        text.contains("\"never\"") && text.contains("\"id\":\"V\""),
        "{text}"
    );
    let meter = ["agent", "meter", "--encoding", "bytes", "--"];
    let args = ["context", "@id:S"];
    assert_eq!(s.ok(&[&meter[..], &args].concat()), s.ok(&args));
    s.fail(
        &[&meter[..], &["change", "@id:S", "n=1=>true", "--save"]].concat(),
        "E_READ_ONLY",
    );
}

#[test]
fn short_keys_bind_the_reviewed_menu_to_current_sources() {
    let s = Shop::new();
    let a = "p=true,n=310..320=>true";
    let b = "p=true,n=330..340=>true";
    let out = s.ok(&[
        "agent",
        "grammar",
        "@id:S",
        a,
        b,
        "--keys",
        "--encoding",
        "bytes",
    ]);
    let menu: Value = serde_json::from_str(&out).unwrap();
    let id = menu["ref"].as_str().unwrap();
    assert_eq!(menu["options"]["A"], a);
    assert_eq!(menu["grammar"], "root ::= \"A\" | \"B\"");
    let args = ["agent", "select", id, "B", "--encoding", "bytes"];
    assert!(s.ok(&args).contains(b));
    s.fail(
        &["agent", "select", id, "C", "--encoding", "bytes"],
        "E_CHOICE",
    );
    s.put("main.ahs", &s.read("main.ahs").replace("500", "501"));
    s.fail(&args, "E_STALE");
}

#[test]
fn short_diagnostic_keeps_id_and_counterexample_or_expected_type() {
    let s = Shop::new();
    s.fail(
        &[
            "agent",
            "preview",
            "@id:S",
            "p=true,n=300..500=>true",
            "--encoding",
            "bytes",
        ],
        "E_PRESERVE @id:S p=true,n=500",
    );
    s.put("fees.ahs", FEES);
    s.fail(
        &[
            "agent",
            "preview",
            "@id:F",
            "n=4=>true",
            "--encoding",
            "bytes",
        ],
        "E_REGION @id:F want=Int",
    );
}

#[test]
fn region_grammar_keeps_the_goal_and_drops_the_shared_prefix() {
    let s = Shop::new();
    let good = "p=true,n=310..320=>true";
    let args = ["agent", "grammar", "@id:S", good, "n=600=>true", "--regions", "--encoding", "bytes"];
    let result:Value = serde_json::from_str(&s.ok(&args)).unwrap();
    assert_eq!(result["enum"],json!([good]));
    assert_eq!(s.ok(&[&args[..], &["--gbnf"]].concat()),format!("root ::= \"{good}\""));
}
