use super::*;

const CAP: &str = "# @id A\nfn cap(n: Int) -> Bool:\n    return n <= 80\n";
const OTHER: &str = "# @id B\nfn cap_b(n: Int) -> Bool:\n    return n < 101\n";
const SHIP: &str = "@id:S[p=true]";

fn project() -> Shop {
    let s = Shop::new();
    s.put("a.ahs", CAP);
    s.put("b.ahs", OTHER);
    s
}
fn query(s: &Shop, args: &[&str]) -> Value {
    let text = s.ok(&[&["local"][..], args].concat());
    let result: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(result["model_calls"], 0);
    result
}
fn apply(s: &Shop, args: &[&str]) -> Value {
    let plan = query(s, args);
    assert_eq!(plan["status"], "ready");
    let rev = plan["revision"].as_str().unwrap();
    let done = query(s, &[args, &["--apply", rev]].concat());
    assert_eq!(done["status"], "applied");
    assert_eq!(done["changes"], plan["changes"]);
    done
}

#[test]
fn integer_domain_and_counterexamples() {
    let s = project();
    let show = query(&s, &["show", "@id:S"]);
    assert_eq!(show["result"]["guard"], "p=true");
    assert_eq!(show["result"]["accepted"], json!([500, i64::MAX]));
    assert_eq!(
        query(&s, &["test", SHIP, "499", "500", "501"])["result"]["answers"],
        json!([false, true, true])
    );
    let all = "-9223372036854775808..9223372036854775807";
    let counts = query(&s, &["count", "@id:A", all]);
    assert_eq!(counts["result"]["accepted"], "9223372036854775889");
    assert_eq!(counts["result"]["rejected"], "9223372036854775727");
    assert_eq!(
        query(&s, &["edges", "@id:B"])["result"]["cases"],
        json!([[100, true], [101, false], [102, false]])
    );
    assert_eq!(
        query(&s, &["nearest", "@id:B", "200", "true"])["result"]["input"],
        100
    );
    assert_eq!(
        query(&s, &["gap", "@id:A", SHIP, "0..800"])["result"]["gap"],
        json!([81, 499])
    );
    assert_eq!(
        query(&s, &["overlap", "@id:A", "@id:B"])["result"]["overlap"],
        json!([i64::MIN, 80])
    );
    assert_eq!(
        query(&s, &["implies", "@id:A", "@id:B"])["result"]["implies"],
        true
    );
    assert_eq!(
        query(&s, &["implies", "@id:B", "@id:A"])["result"]["counterexample"],
        81
    );
    s.put("b.ahs", &OTHER.replace("< 101", "> 9223372036854775807"));
    assert!(query(&s, &["nearest", "@id:B", "200", "true"])["result"]["input"].is_null());
    assert_eq!(
        query(&s, &["count", "@id:B", all])["result"]["rejected"],
        "18446744073709551616"
    );
}

#[test]
fn exact_arithmetic_and_open_bounds() {
    let s = project();
    for (op, val, expected) in [
        ("scale", "3/4", "n<=60"),
        ("ceil", "30", "n<=90"),
        ("floor", "30", "n<=60"),
        ("tighten", "5", "n<=75"),
        ("relax", "5", "n<=85"),
        ("clamp", "81..85", "n<=81"),
        ("align", "@id:B", "n<=100"),
    ] {
        let plan = query(&s, &[op, "@id:A", val]);
        assert_eq!(plan["changes"][0]["to"], expected);
    }
    assert_eq!(
        query(&s, &["offset", "@id:B", "@id:A", "-10"])["changes"][0]["to"],
        "n<71"
    );
    assert_eq!(
        query(&s, &["tighten", SHIP, "5"])["changes"][0]["to"],
        "n>=505"
    );
    assert_eq!(
        query(&s, &["relax", SHIP, "5"])["changes"][0]["to"],
        "n>=495"
    );
    assert_eq!(query(&s, &["ceil", "@id:A", "10"])["status"], "unchanged");
    assert_eq!(
        query(&s, &["clamp", "@id:A", "80..90"])["status"],
        "unchanged"
    );
    s.fail(&["local", "scale", "@id:A", "1/3"], "E_ROUNDING");
    s.fail(&["local", "scale", "@id:A", "1/0"], "E_POSITIVE");
    s.fail(&["local", "ceil", "@id:A", "0"], "E_POSITIVE");
    s.fail(&["local", "clamp", "@id:A", "100..30"], "E_RANGE");
    s.fail(
        &["local", "relax", "@id:A", "9223372036854775807"],
        "E_RANGE",
    );
    s.fail(&["local", "align", "@id:A", SHIP], "E_DIRECTION");
    assert_eq!(s.read("a.ahs"), CAP);
}

#[test]
fn guard_and_exceptions_preserve_other_inputs() {
    let s = project();
    s.fail(&["local", "set", "@id:S", "300"], "E_SCOPE");
    s.fail(&["local", "set", "@id:S[p=false]", "300"], "E_SCOPE");
    s.fail(&["local", "set", SHIP, "299"], "E_NEVER");
    let original = s.read("main.ahs");
    apply(&s, &["allow", SHIP, "300..520"]);
    assert!(s.read("main.ahs").contains("p and n >= 300"));
    assert_eq!(
        query(&s, &["allow", SHIP, "300..520"])["status"],
        "unchanged"
    );
    s.ok(&["undo"]);
    assert_eq!(s.read("main.ahs"), original);
    apply(&s, &["deny", "@id:A", "3,7,3,200"]);
    for x in 2..=8 {
        assert_eq!(
            s.ok(&["intent", "run", "@id:A", &format!("n={x}")]),
            (x != 3 && x != 7).to_string()
        );
    }
    s.ok(&["undo"]);
    apply(&s, &["deny", "@id:A", "40..120"]);
    assert_eq!(s.ok(&["intent", "run", "@id:A", "n=40"]), "false");
    assert_eq!(s.ok(&["intent", "run", "@id:A", "n=39"]), "true");
    s.ok(&["undo"]);
    assert_eq!(s.read("a.ahs"), CAP);
}

#[test]
fn joint_verification_and_undo_across_files() {
    let s = project();
    let done = apply(&s, &["swap", "@id:A", "@id:B"]);
    assert_eq!(done["files"], 2);
    assert!(s.read("a.ahs").contains("n <= 100"));
    assert!(s.read("b.ahs").contains("n < 81"));
    s.ok(&["undo"]);
    assert_eq!(s.read("a.ahs"), CAP);
    assert_eq!(s.read("b.ahs"), OTHER);
    s.fail(
        &["local", "batch", "set @id:A 99", "scale @id:A 2/1"],
        "E_OVERLAP",
    );
    s.fail(
        &["local", "batch", "set @id:A 99", "require @id:A 99 false"],
        "E_REGRESSION",
    );
    s.fail(
        &["local", "batch", "set @id:A 80", "require @id:A 99 true"],
        "E_ASSERT",
    );
    s.fail(
        &["local", "batch", "set @id:A 99", "set @id:S[p=true] 20"],
        "E_NEVER",
    );
    assert_eq!(s.read("a.ahs"), CAP);
    let args = [
        "batch",
        "set @id:A 99",
        "align @id:B @id:A",
        "require @id:A 99 true",
        "require @id:B 81 false",
    ];
    let result = apply(&s, &args);
    assert_eq!(result["assertions"], 2);
    assert!(s.read("b.ahs").contains("n < 81"));
    s.ok(&["undo"]);
    assert_eq!(s.read("a.ahs"), CAP);
    assert_eq!(s.read("b.ahs"), OTHER);
}

#[test]
fn local_stale_and_owner_blocks() {
    let s = project();
    let plan = query(&s, &["set", "@id:A", "90"]);
    let rev = plan["revision"].as_str().unwrap();
    s.fail(&["local", "set", "@id:A", "91", "--apply", rev], "E_STALE");
    s.put("b.ahs", &OTHER.replace("101", "100"));
    s.fail(&["local", "set", "@id:A", "90", "--apply", rev], "E_STALE");
    s.put("b.ahs", OTHER);
    s.ok(&["team", "assign", "blue", "@id:A"]);
    s.fail(&["local", "set", "@id:A", "90", "--apply", rev], "E_OWNED");
    assert_eq!(s.read("a.ahs"), CAP);
}

#[test]
fn say_asks_or_applies_all_requests_together() {
    let s = project();
    let original = s.read("main.ahs");
    s.ok(&["agent", "term", "@id:S", "TRY", "kargo eşiği", "shipping"]);
    let tr = "kargo eşiği (sadece p) sınırını %40 azalt";
    let en = "increase cap by 10";
    let q = query(&s, &["say", en, "set shipping to 300"]);
    assert_eq!(q["status"], "ask");
    assert_eq!(q["question"]["row"], 2);
    assert!(q.get("revision").is_none());
    assert_eq!(s.read("a.ahs"), CAP);
    apply(&s, &["say", tr, en]);
    assert!(s.read("main.ahs").contains("p and n >= 300"));
    assert!(s.read("a.ahs").contains("n <= 90"));
    s.ok(&["undo"]);
    assert_eq!(s.read("main.ahs"), original);
    assert_eq!(s.read("a.ahs"), CAP);
}

#[test]
fn local_checks_guard_polarity_and_dependent_rules() {
    let s = project();
    s.put(
        "or.ahs",
        "# @id O\nfn skip(disabled: Bool, n: Int) -> Bool:\n    return disabled or n <= 20\n",
    );
    s.fail(&["local", "relax", "@id:O[disabled=true]", "5"], "E_SCOPE");
    apply(&s, &["relax", "@id:O[disabled=false]", "5"]);
    for (point, outcome) in [
        ("disabled=true,n=500", "true"),
        ("disabled=false,n=25", "true"),
        ("disabled=false,n=26", "false"),
    ] {
        assert_eq!(s.ok(&["intent", "run", "@id:O", point]), outcome);
    }
    s.ok(&["undo"]);
    s.put(
        "a.ahs",
        &format!("{CAP}# @id C\nfn client(n: Int) -> Bool:\n    return cap(n)\n"),
    );
    let out = s.run(&["local", "set", "@id:A", "90"], "");
    assert!(!out.status.success());
    assert!(s.read("a.ahs").contains("n <= 80"));
}

#[test]
fn local_say_rejects_changed_dictionary_and_policy() {
    let s = project();
    s.ok(&["agent", "term", "@id:A", "s", "delay"]);
    let query_text = "set delay to 2 minutes";
    let p = query(&s, &["say", query_text]);
    assert_eq!(p["changes"][0]["to"], "n<=120");
    let rev = p["revision"].as_str().unwrap();
    s.ok(&["agent", "unterm", "@id:A"]);
    s.ok(&["agent", "term", "@id:A", "ms", "delay"]);
    s.fail(&["local", "say", query_text, "--apply", rev], "E_STALE");
    let plan = query(&s, &["set", "@id:A", "125"]);
    s.put(
        "ahsare.never",
        &format!("{RULE}never @id:A n=100..=>true\n"),
    );
    s.fail(
        &[
            "local",
            "set",
            "@id:A",
            "125",
            "--apply",
            plan["revision"].as_str().unwrap(),
        ],
        "E_STALE",
    );
    s.fail(&["local", "set", "@id:A", "125"], "E_NEVER");
    assert_eq!(s.read("a.ahs"), CAP);
}
