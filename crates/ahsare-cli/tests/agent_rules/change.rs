use super::*;

const CMD: [&str; 3] = ["change", "@id:S", "p=true,n=300..499=>true"];
const REQUEST: &str = "change @id:S p=true,n=300..499=>true";
const SECOND: &str = "# @id T\nfn other(n: Int) -> Bool:\n    return n > 499\n";

fn rev(text: &str) -> &str {
    text.split_whitespace().next().unwrap()
}

#[test]
fn literal_preserves_crlf_comment_and_final_newline_state() {
    let s = Shop::new();
    let old = s.read("main.ahs").trim_end().replace('\n', "\r\n") + "  # 500";
    s.put("main.ahs", &old);
    let text = s.ok(&[&CMD[..], &["--diff"]].concat());
    assert!(
        text.contains("threshold") && text.contains("n >= 300  # 500"),
        "{text}"
    );
    assert_eq!(s.read("main.ahs"), old);
    s.apply(&CMD);
    assert_eq!(s.read("main.ahs"), old.replacen("500", "300", 1));
    s.ok(&["undo"]);
    assert_eq!(s.read("main.ahs"), old);
}

#[test]
fn strict_inequality_and_two_targets_in_one_file() {
    let s = Shop::new();
    s.put("main.ahs", &(s.read("main.ahs") + SECOND));
    s.put(
        "task.txt",
        &format!("{REQUEST}\nchange @id:T n=300..499=>true\n"),
    );
    let preview = s.ok(&["change", "task.txt", "--diff"]);
    assert!(
        preview.contains("files=1") && preview.contains("n > 299"),
        "{preview}"
    );
    s.apply(&["change", "task.txt"]);
    let text = s.read("main.ahs");
    assert!(text.contains("n >= 300") && text.contains("n > 299"));
}

#[test]
fn two_files_share_a_revision_and_undo() {
    let s = Shop::new();
    let old = s.read("main.ahs");
    s.put("other.ahs", SECOND);
    let input = format!("{REQUEST}\nchange @id:T n=300..499=>true\nbefore @id:S p=true,n=300=>false\nafter @id:T n=300=>true");
    let out = s.run(&["change", "-", "--save", "--strict"], &input);
    assert!(out.status.success(), "{out:?}");
    let out = String::from_utf8(out.stdout).unwrap();
    assert!(out.contains("files=2 proved=2 examples=2"));
    s.ok(&["change", "--apply", rev(&out)]);
    assert!(s.read("main.ahs").contains(">= 300") && s.read("other.ahs").contains("> 299"));
    s.ok(&["undo"]);
    assert_eq!(s.read("main.ahs"), old);
    assert_eq!(s.read("other.ahs"), SECOND);
}

#[test]
fn interior_island_and_negative_hole() {
    let s = Shop::new();
    s.put("other.ahs", SECOND);
    s.apply(&["change", "@id:T", "n=-7..-2=>true"]);
    let text = s.read("other.ahs");
    assert!(text.contains("or (n >= -7 and n <= -2)"), "{text}");
    s.apply(&["change", "@id:T", "n=-4=>false"]);
    assert!(s.read("other.ahs").contains("and not (n == -4)"));
}

#[test]
fn boolean_only_and_open_ranges() {
    let s = Shop::new();
    s.put(
        "other.ahs",
        "# @id T\nfn active(p: Bool) -> Bool:\n    return p\n",
    );
    s.apply(&["change", "@id:T", "p=false=>true"]);
    assert!(s.read("other.ahs").contains("or (not p)"));
    s.apply(&["change", "@id:S", "p=true,n=700..=>false"]);
    assert!(s.read("main.ahs").contains("and not (p and n >= 700)"));
}

#[test]
fn no_partial_transition_or_wider_change() {
    let s = Shop::new();
    for spec in [
        "p=true,n=300..500=>true",
        "n=500..600=>false",
        "p=true,n=500=>true",
    ] {
        s.fail(&["change", "@id:S", spec], "E_PRESERVE");
    }
    for spec in [
        "p=true,p=true=>true",
        "n=9..1=>false",
        "p=1=>true",
        "x=5=>false",
        "n=5)=>true",
        "*=>true",
    ] {
        s.fail(&["change", "@id:S", spec], "E_REGION");
    }
    s.fail(&["change", "@id:S", "p=false,n=300=>true"], "E_NEVER");
    s.fail(&["change", "@id:S", "p=true,n=299=>true"], "E_NEVER");
}

#[test]
fn unsupported_body_is_never_rewritten() {
    let s = Shop::new();
    let text = s
        .read("main.ahs")
        .replace("    return", "    print(n)\n    return");
    s.put("main.ahs", &text);
    s.fail(&CMD, "E_UNPROVEN");
    assert_eq!(s.read("main.ahs"), text);
}

#[test]
fn strict_checks_transitive_imports_and_named_caller_goals() {
    let s = Shop::new();
    s.put(
        "cart.ahs",
        "import \"main\" as r\n# @id C\nfn cart(n: Int) -> Bool:\n    return r.ship(true, n)\n",
    );
    s.put(
        "vip.ahs",
        "import \"cart\" (cart)\n# @id V\nfn vip(n: Int) -> Bool:\n    return cart(n)\n",
    );
    s.put(
        "reg.ahs",
        "import \"main\" as r\nfn reg(n: Int) -> Bool:\n    return r.ship(false, n)\n",
    );
    let args = ["change", "task.txt", "--strict"];
    let mut input = format!("{REQUEST}\nprove @id:C n=300..499=>true");
    s.put("task.txt", &input);
    s.fail(&args, "vip.ahs:vip");
    input.push_str("\nprove @id:V n=300..499=>true");
    s.put("task.txt", &input);
    assert!(s.ok(&args).contains("proved=4"));
    s.put("broken.ahs", "fn nope(");
    assert!(!s.run(&args, "").status.success());
    s.ok(&["change", "task.txt"]);
}

#[test]
fn joint_proof_catches_interference_between_edits() {
    let s = Shop::new();
    s.put(
        "other.ahs",
        "import \"main\" as r\n# @id T\nfn other(n: Int) -> Bool:\n    return r.ship(true, n)\n",
    );
    s.put("task.txt", &format!("{REQUEST}\nchange @id:T n=20=>true"));
    s.fail(&["change", "task.txt", "--save"], "E_PRESERVE");
    assert!(s.read("main.ahs").contains("500"));
}

#[test]
fn bad_assertions_overlaps_and_limits() {
    let s = Shop::new();
    for (line, code) in [
        (REQUEST, "E_OVERLAP"),
        ("before @id:S p=true,n=300=>true", "E_REGRESSION"),
        ("after @id:S p=true,n=300=>false", "E_REGRESSION"),
        ("after @id:S n=300=>false", "E_CASE"),
        ("prove @id:S same", "E_OVERLAP"),
        ("garbage", "E_CHANGE"),
    ] {
        s.put("task.txt", &format!("{REQUEST}\n{line}"));
        s.fail(&["change", "task.txt"], code);
    }
    s.put("task.txt", &"x".repeat(16385));
    s.fail(&["change", "task.txt"], "E_LIMIT");
    s.put("task.txt", &"after @id:S n=300,p=true=>true\n".repeat(65));
    s.fail(&["change", "task.txt"], "E_LIMIT");
}

#[test]
fn saved_request_isolated_across_projects_and_forgotten() {
    let s = Shop::new();
    let preview = s.ok(&[&CMD[..], &["--save"]].concat());
    let id = rev(&preview);
    assert!(s.ok(&["change", "--show", id]).contains(REQUEST));
    let other = Shop::new();
    let out = Command::new(env!("CARGO_BIN_EXE_ahsare"))
        .args(["change", "--apply", id])
        .current_dir(other.0.join("app"))
        .env("AHSARE_MEMORY_DIR", s.0.join("memory"))
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&out.stderr).contains("E_NO_CHANGE"));
    s.ok(&["change", "--forget", id]);
    s.fail(&["change", "--show", id], "E_NO_CHANGE");
    s.fail(&["change", "--apply", "../other"], "E_REV");
}

#[test]
fn stale_input_policy_request_or_options() {
    let s = Shop::new();
    let preview = s.ok(&[&CMD[..], &["--save"]].concat());
    let id = rev(&preview);
    s.fail(
        &[&CMD[..], &["--strict", "--apply", id]].concat(),
        "E_STALE",
    );
    s.fail(
        &["change", "@id:S", "p=true,n=400..499=>true", "--apply", id],
        "E_STALE",
    );
    s.put("ahsare.never", &format!("{RULE}# updated\n"));
    s.fail(&["change", "--apply", id], "E_STALE");
    s.put("ahsare.never", RULE);
    s.put("other.ahs", SECOND);
    s.fail(&["change", "--apply", id], "E_STALE");
}

#[test]
fn saved_case_added_after_preview_blocks_apply() {
    let s = Shop::new();
    let preview = s.ok(&[&CMD[..], &["--save"]].concat());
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
    s.fail(&["change", "--apply", rev(&preview)], "E_REGRESSION");
    assert!(s.read("main.ahs").contains("500"));
}

#[test]
fn bounded_reports_exclude_source_by_default() {
    let s = Shop::new();
    let text = s.ok(&[&CMD[..], &["--json"]].concat());
    let value: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(value["edits"][0]["kind"], "threshold");
    assert!(!text.contains("return"));
    let id = value["revision"].as_str().unwrap();
    s.fail(
        &[&CMD[..], &["--bytes", "1", "--save"]].concat(),
        "E_BUDGET",
    );
    s.fail(&["change", "--show", id], "E_NO_CHANGE");
    s.fail(
        &[&CMD[..], &["--bytes", "1", "--apply", id]].concat(),
        "E_BUDGET",
    );
    assert!(s.read("main.ahs").contains("500"));
}

#[test]
fn mcp_checked_preview_without_writes_or_private_state() {
    let s = Shop::new();
    let text = s.mcp(json!({"change":REQUEST,"diff":true}), false);
    assert_eq!(rev(&text), rev(&s.ok(&CMD)));
    assert!(text.contains(">= 300") && !text.contains("cases="));
    for args in [
        json!({"change":REQUEST,"apply":true}),
        json!({"change":REQUEST,"strict":1}),
        json!({"change":REQUEST,"id":"S"}),
        json!({"never":"check","diff":true}),
    ] {
        assert_eq!(s.mcp(args, true), "E_ARGS");
    }
    assert!(s
        .mcp(json!({"change":REQUEST,"bytes":1}), true)
        .contains("E_BUDGET"));
    assert!(s
        .mcp(json!({"change":"change @id:S n=100,p=true=>true"}), true)
        .contains("E_NEVER"));
    assert!(s.read("main.ahs").contains("500"));
}

#[test]
fn interpreter_agrees_on_nested_guard_and_threshold_after_undo() {
    let s = Shop::new();
    let mut source = s.read("main.ahs") + "# @id B\nfn extra(p: Bool, blocked: Bool, n: Int) -> Bool:\n    return p and not blocked and n >= 500\nfn main():\n";
    let mut cases = Vec::new();
    for p in [false, true] {
        for blocked in [false, true] {
            for n in [-1, 299, 300, 301, 498, 499, 500, 501] {
                source.push_str(&format!("    print(ship({p}, {n}))\n    print(extra({p}, {blocked}, {n}))\n"));
                cases.push((p, blocked, n));
            }
        }
    }
    s.put("main.ahs",&source);
    s.put("task.txt",&format!("{REQUEST}\nchange @id:B p=true,blocked=false,n=300..499=>true"));
    let check = |threshold: i32| {
        let output = s.ok(&["run","--interp","--no-return-value","main.ahs"]);
        let expected = cases.iter().flat_map(|&(p, blocked, n)| {
            [(p && n >= threshold).to_string(), (p && !blocked && n >= threshold).to_string()]
        }).collect::<Vec<_>>();
        assert_eq!(output.to_lowercase().split_whitespace().collect::<Vec<_>>(), expected);
    };
    check(500);
    s.apply(&["change","task.txt"]);
    check(300);
    s.ok(&["undo"]);
    check(500);
}

#[test]
fn cache_tampering_and_disabled_undo_are_blocked() {
    let s = Shop::new();
    let preview = s.ok(&[&CMD[..], &["--save"]].concat());
    let id = rev(&preview);
    let args = ["change","--apply",id];
    let out = Command::new(env!("CARGO_BIN_EXE_ahsare")).args(args)
        .current_dir(s.0.join("app")).env("AHSARE_MEMORY_DIR",s.0.join("memory"))
        .env("AHSARE_UNDO","0").output().unwrap();
    assert!(String::from_utf8_lossy(&out.stderr).contains("E_UNDO"),"{out:?}");
    let dir = std::fs::read_dir(s.0.join("memory")).unwrap().next().unwrap().unwrap().path();
    let path = dir.join(format!("{id}.change"));
    let data = std::fs::read_to_string(&path).unwrap();
    assert!(!data.contains("return"));
    std::fs::write(&path,data.replace("300","400")).unwrap();
    s.fail(&args,"E_STALE");
    assert!(s.read("main.ahs").contains("500"));
}

#[cfg(unix)]
#[test]
fn linked_second_file_stops_batch_before_first_write() {
    let s = Shop::new();
    s.put("z.ahs",SECOND);
    s.put("task.txt",&format!("{REQUEST}\nchange @id:T n=300..499=>true"));
    let preview = s.ok(&["change","task.txt","--save"]);
    std::fs::hard_link(s.0.join("app/z.ahs"),s.0.join("external")).unwrap();
    s.fail(&["change","--apply",rev(&preview)],"E_WRITE");
    assert!(s.read("main.ahs").contains("500"));
    assert_eq!(s.read("z.ahs"),SECOND);
}

#[test]
fn nested_manifest_is_never_bypassed() {
    let s = Shop::new();
    std::fs::create_dir(s.0.join("app/child")).unwrap();
    s.put("child/other.ahs",SECOND);
    s.put("child/ahsare.never","never @id:T n=300=>true\n");
    s.fail(&["change","@id:T","n=300..499=>true"],"E_NEVER");
    assert_eq!(s.mcp(json!({"change":"change @id:T n=300..499=>true"}), true), "E_NEVER nested policy");
    assert_eq!(s.read("child/other.ahs"),SECOND);
}

#[test]
fn json_failure_includes_a_concrete_counterexample() {
    let s = Shop::new();
    let out = s.run(&["change", "@id:S", "p=true,n=300..500=>true", "--json"], "");
    assert!(!out.status.success() && out.stdout.is_empty());
    let json: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(json["error"], "E_PRESERVE");
    assert!(json["message"].as_str().unwrap().contains("p=true,n=500"));
}
